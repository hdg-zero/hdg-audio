//! Pont de la fenêtre : une ligne JSON par demande sur l'entrée, une par nouvelle sur la sortie.

use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet, VecDeque},
    io::{BufRead as _, Write as _},
    rc::Rc,
    time::{Duration, Instant},
};

use anyhow::Context as _;
use serde::{Deserialize, Serialize};

use crate::{
    model::Snapshot,
    pw::{self, Mixer, Volume},
};

/// Intervalle entre deux états : au-delà de l'affichage, le détail d'une hausse est perdu.
const FRAME: Duration = Duration::from_millis(30);

/// Attente d'un état complet. Une carte qui change de profil le modifie par morceaux.
const PATIENCE: Duration = Duration::from_millis(150);

/// Baisse d'un niveau affiché entre deux mesures : une seconde pour revenir de 100 % à zéro.
const FALL: f32 = 0.04;

const IDLE: Duration = Duration::from_secs(60);

#[derive(Debug, Deserialize)]
#[serde(tag = "method", rename_all = "lowercase", deny_unknown_fields)]
enum Request {
    Volume {
        serial: u64,
        to: u32,
    },
    Step {
        serial: u64,
        by: i32,
    },
    Balance {
        serial: u64,
        to: i32,
    },
    Channel {
        serial: u64,
        name: String,
        to: u32,
    },
    Mute {
        serial: u64,
        on: bool,
    },
    Default {
        serial: u64,
    },
    Move {
        serial: u64,
        to: Option<u64>,
    },
    Profile {
        serial: u64,
        name: String,
    },
    Port {
        serial: u64,
        name: String,
    },
    /// Objets dont le niveau est affiché en ce moment.
    Watch {
        serials: BTreeSet<u64>,
    },
}

#[derive(Serialize)]
#[serde(rename_all = "lowercase")]
enum News<'a> {
    State {
        program: &'static str,
        /// Absent quand PipeWire ne répond pas.
        sound: Option<&'a Snapshot>,
    },
    Levels(&'a BTreeMap<u64, Vec<f32>>),
    Notice(&'a str),
}

/// Faux si la fenêtre n'est plus là pour lire.
fn send(news: &News<'_>) -> bool {
    let Ok(mut line) = serde_json::to_string(news) else { return true };
    line.push('\n');
    let mut out = std::io::stdout().lock();
    out.write_all(line.as_bytes()).and_then(|()| out.flush()).is_ok()
}

fn obey(mixer: &mut Mixer, line: &str) -> anyhow::Result<()> {
    match serde_json::from_str(line).context("demande invalide")? {
        Request::Volume { serial, to } => mixer.set_volume(serial, &Volume::To(to)),
        Request::Step { serial, by } => mixer.set_volume(serial, &Volume::By(by)),
        Request::Balance { serial, to } => mixer.set_volume(serial, &Volume::Balance(to)),
        Request::Channel { serial, name, to } => {
            mixer.set_volume(serial, &Volume::Channels(vec![(name, to)]))
        }
        Request::Mute { serial, on } => mixer.set_mute(serial, on),
        Request::Default { serial } => mixer.set_default(serial),
        Request::Move { serial, to } => mixer.move_app(serial, to),
        Request::Profile { serial, name } => mixer.set_profile(serial, &name),
        Request::Port { serial, name } => mixer.set_port(serial, &name),
        Request::Watch { serials } => {
            mixer.watch(serials);
            Ok(())
        }
    }
}

/// Niveaux affichés : ils montent aussitôt et redescendent doucement.
#[derive(Default)]
struct Needles(BTreeMap<u64, Vec<f32>>);

impl Needles {
    /// Vrai si l'affichage change.
    fn update(&mut self, peaks: BTreeMap<u64, Vec<f32>>) -> bool {
        let previous = std::mem::take(&mut self.0);
        for (serial, peaks) in peaks {
            let before = previous.get(&serial).filter(|old| old.len() == peaks.len());
            let fallen = |rank: usize| before.map_or(0.0, |old| (old[rank] - FALL).max(0.0));
            // Au millième près : l'écran n'en montre pas plus.
            let rounded = |value: f32| (value.min(1.0) * 1000.0).round() / 1000.0;
            let shown = peaks.iter().enumerate().map(|(rank, p)| rounded(p.max(fallen(rank)))).collect();
            self.0.insert(serial, shown);
        }
        self.0 != previous
    }

    fn moving(&self) -> bool {
        self.0.values().flatten().any(|level| *level > 0.0)
    }
}

/// Relie la fenêtre à PipeWire, jusqu'à la fermeture de l'entrée.
pub fn serve() -> anyhow::Result<()> {
    let (lines, receiver) = pipewire::channel::channel::<Option<String>>();
    // La lecture bloque : elle a son propre fil, que la fin du processus interrompt.
    std::thread::spawn(move || {
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            if lines.send(Some(line)).is_err() {
                return;
            }
        }
        let _ = lines.send(None);
    });

    let mut mixer = Mixer::new()?;
    let main_loop = mixer.main_loop();
    let requests = Rc::new(RefCell::new(VecDeque::new()));
    let queue = requests.clone();
    let _attached = receiver.attach(main_loop.loop_(), move |line| queue.borrow_mut().push_back(line));

    let mut needles = Needles::default();
    let mut shown: Option<Option<Snapshot>> = None;
    let mut stale: Option<Instant> = Some(Instant::now());
    let mut drawn = Instant::now();
    let mut measured = Instant::now();
    loop {
        let now = Instant::now();
        let state = stale.map(|_| (drawn + FRAME).saturating_duration_since(now).max(FRAME / 10));
        let levels = needles.moving().then(|| (measured + pw::METER_EVERY).saturating_duration_since(now));
        mixer.turn([state, levels].into_iter().flatten().min().unwrap_or(IDLE));

        loop {
            let request = requests.borrow_mut().pop_front();
            match request {
                None => break,
                Some(Some(line)) => {
                    if let Err(error) = obey(&mut mixer, &line)
                        && !send(&News::Notice(&format!("{error:#}")))
                    {
                        return Ok(());
                    }
                }
                // Fenêtre fermée : le volume demandé va au bout de sa hausse.
                Some(None) => {
                    let _ = mixer.finish(Duration::from_secs(4));
                    return Ok(());
                }
            }
        }
        for error in mixer.take_errors() {
            if !send(&News::Notice(&error)) {
                return Ok(());
            }
        }

        let now = Instant::now();
        if mixer.take_change() {
            stale.get_or_insert(now);
        }
        let ready = !mixer.connected() || mixer.settled();
        if let Some(since) = stale
            && now >= drawn + FRAME
            && (ready || now >= since + PATIENCE)
        {
            stale = None;
            drawn = now;
            let sound = mixer.connected().then(|| mixer.snapshot());
            // Un état incomplet au tout début ferait croire à une machine sans son.
            if shown.as_ref() != Some(&sound) {
                if !send(&News::State { program: env!("CARGO_PKG_VERSION"), sound: sound.as_ref() }) {
                    return Ok(());
                }
                shown = Some(sound);
            }
        }
        if now >= measured + pw::METER_EVERY && (mixer.watching() || needles.moving()) {
            measured = now;
            if needles.update(mixer.levels()) && !send(&News::Levels(&needles.0)) {
                return Ok(());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn needles_rise_at_once_and_fall_slowly() {
        let mut needles = Needles::default();
        let peak = |value| BTreeMap::from([(1, vec![value])]);
        assert!(needles.update(peak(0.8)));
        assert!(needles.update(peak(0.0)));
        assert!((needles.0[&1][0] - 0.76).abs() < 1e-3);
        for _ in 0..30 {
            needles.update(peak(0.0));
        }
        assert!(!needles.moving() && !needles.update(peak(0.0)));
        assert!(needles.update(BTreeMap::new()), "un niveau qui n'est plus lu s'efface");
    }

    #[test]
    fn requests_are_strict() {
        let read = |line: &str| serde_json::from_str::<Request>(line);
        assert!(matches!(
            read(r#"{"method":"move","serial":4,"to":null}"#),
            Ok(Request::Move { to: None, .. })
        ));
        assert!(read(r#"{"method":"volume","serial":4,"to":50,"force":true}"#).is_err());
        assert!(read(r#"{"method":"volume","serial":4,"to":-1}"#).is_err());
    }
}
