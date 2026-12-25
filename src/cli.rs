//! Commandes.

use std::{
    collections::BTreeSet,
    io::{IsTerminal, Write as _},
    process::ExitCode,
    time::{Duration, Instant},
};

use anyhow::{Context as _, bail};
use clap::{Parser, Subcommand, ValueEnum};
use serde::Serialize;

use crate::{
    doctor::{self, Verdict},
    gui,
    model::{App, Endpoint, Item, Port, Profile, Scope, Snapshot, Sound},
    pw::{self, Mixer, Volume},
};

/// Attente du premier état complet, qui arrive d'ordinaire en quelques millisecondes.
const READY: Duration = Duration::from_secs(3);

/// Attente d'un choix que WirePlumber applique. Un casque Bluetooth met plusieurs secondes à changer
/// de codec.
const APPLIED: Duration = Duration::from_secs(8);

/// Attente d'une sortie par défaut, quand il y a des sorties et qu'aucune n'est encore choisie.
const HESITATION: Duration = Duration::from_millis(400);

/// Un volume change en une seconde et demie au plus.
const VOLUME: Duration = Duration::from_secs(4);

#[derive(Parser)]
#[command(name = "hdg-audio", version, about = "Mélangeur pour PipeWire et WirePlumber")]
#[command(
    after_help = "Une CIBLE est « sortie » ou « micro » (ceux par défaut), un identifiant, un nom, ou \
                        une partie d'un nom. Les identifiants viennent de « hdg-audio list »."
)]
pub struct Cli {
    /// Sortie JSON, pour les scripts
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Résumé : sortie, micro et applications (par défaut)
    Status,
    /// Tout ce que PipeWire connaît, avec les identifiants
    List,
    /// Détails d'un objet : canaux, ports, profils
    Show { cible: String },
    /// Montre ou change le volume : 50, +5 ou -5. Une hausse est progressive
    Volume {
        cible: String,
        #[arg(allow_hyphen_values = true, value_parser = parse_volume)]
        volume: Option<Volume>,
    },
    /// Coupe ou rétablit le son
    Mute {
        cible: String,
        #[arg(default_value = "toggle")]
        etat: Switch,
    },
    /// Montre ou change la balance, de -100 (gauche) à 100 (droite)
    Balance {
        cible: String,
        #[arg(allow_hyphen_values = true, value_parser = clap::value_parser!(i32).range(-100..=100))]
        balance: Option<i32>,
    },
    /// Montre ou change le volume de chaque canal : FL=40 FR=60
    Channels {
        cible: String,
        #[arg(value_name = "CANAL=VOLUME", value_parser = parse_channel)]
        canaux: Vec<(String, u32)>,
    },
    /// Choisit la sortie ou le micro par défaut
    Default { cible: String },
    /// Place une application sur une sortie ou un micro. « default » lui fait suivre le choix par défaut
    Move { application: String, destination: String },
    /// Montre ou choisit le profil d'une carte, ou le profil et le codec d'un casque Bluetooth
    Profile { carte: String, profil: Option<String> },
    /// Montre ou choisit le port d'une sortie ou d'un micro : casque, haut-parleurs, HDMI
    Port { cible: String, port: Option<String> },
    /// Affiche le niveau sonore en direct
    Level {
        #[arg(default_value = "sortie")]
        cible: String,
        /// S'arrête après ce nombre de secondes
        #[arg(short, long)]
        seconds: Option<u64>,
    },
    /// Cherche ce qui empêche le son de fonctionner
    Doctor,
    /// Ouvre l'interface graphique
    Ui {
        /// Ferme la fenêtre si elle est ouverte
        #[arg(long)]
        toggle: bool,
    },
    /// Relie la fenêtre à PipeWire, par l'entrée et la sortie standard
    #[command(hide = true)]
    Bridge,
}

#[derive(Clone, Copy, Debug, ValueEnum)]
enum Switch {
    On,
    Off,
    Toggle,
}

impl Switch {
    fn apply(self, current: bool) -> bool {
        match self {
            Self::On => true,
            Self::Off => false,
            Self::Toggle => !current,
        }
    }
}

fn parse_percent(text: &str) -> Result<u32, String> {
    let text = text.strip_suffix('%').unwrap_or(text);
    match text.parse() {
        Ok(value) if value <= 150 => Ok(value),
        _ => Err("un volume va de 0 à 150".to_owned()),
    }
}

fn parse_volume(text: &str) -> Result<Volume, String> {
    let step = |text: &str| parse_percent(text)?.try_into().map_err(|_| "écart trop grand".to_owned());
    match text.split_at_checked(1) {
        Some(("+", rest)) => step(rest).map(Volume::By),
        Some(("-", rest)) => step(rest).map(|points: i32| Volume::By(-points)),
        _ => parse_percent(text).map(Volume::To),
    }
}

fn parse_channel(text: &str) -> Result<(String, u32), String> {
    let (name, volume) = text.split_once('=').ok_or("un canal s'écrit NOM=VOLUME, par exemple FL=40")?;
    Ok((name.to_owned(), parse_percent(volume)?))
}

/// Styles de terminal, absents quand la sortie est redirigée.
struct Style(bool);

impl Style {
    fn new() -> Self {
        Self(std::io::stdout().is_terminal() && std::env::var_os("NO_COLOR").is_none())
    }

    fn paint(&self, code: &str, text: &str) -> String {
        if self.0 { format!("\x1b[{code}m{text}\x1b[0m") } else { text.to_owned() }
    }

    fn dim(&self, text: &str) -> String {
        self.paint("2", text)
    }

    fn bold(&self, text: &str) -> String {
        self.paint("1", text)
    }
}

/// Écrit sans échouer si le lecteur est parti (`hdg-audio list | head`). Rend faux dans ce cas.
fn write(text: &str) -> bool {
    let mut out = std::io::stdout().lock();
    out.write_all(text.as_bytes()).and_then(|()| out.flush()).is_ok()
}

fn json(value: &impl Serialize) -> anyhow::Result<()> {
    write(&(serde_json::to_string_pretty(value)? + "\n"));
    Ok(())
}

impl Cli {
    pub fn run(self) -> anyhow::Result<ExitCode> {
        let output = Output { json: self.json, style: Style::new() };
        match self.command.unwrap_or(Command::Status) {
            Command::Status => output.status(&ready()?.snapshot())?,
            Command::List => output.list(&ready()?.snapshot())?,
            Command::Show { cible } => {
                let state = ready()?.snapshot();
                output.show(&state, &state.find(&cible, Scope::ALL)?)?;
            }
            Command::Volume { cible, volume } => {
                let mut mixer = ready()?;
                let serials = select(&mixer, &cible, Scope::SOUND)?;
                if let Some(volume) = &volume {
                    set_volumes(&mut mixer, &serials, volume)?;
                }
                output.sound(&mixer, &serials, volume.is_none(), |sound| match sound.volume {
                    Some(volume) if sound.muted => format!("{volume} % (coupé)"),
                    Some(volume) => format!("{volume} %"),
                    None => "inconnu".to_owned(),
                })?;
            }
            Command::Mute { cible, etat } => {
                let mut mixer = ready()?;
                let serials = select(&mixer, &cible, Scope::SOUND)?;
                // Tous les flux d'une application prennent le même état.
                let audible = |s: &u64| sound(&mixer.snapshot(), *s).is_some_and(|s| !s.muted);
                let mute = etat.apply(!serials.iter().any(audible));
                for serial in &serials {
                    mixer.set_mute(*serial, mute)?;
                }
                applied(&mut mixer, |state| {
                    serials.iter().all(|s| sound(state, *s).is_none_or(|sound| sound.muted == mute))
                })?;
                output.sound(&mixer, &serials, false, |_| String::new())?;
            }
            Command::Balance { cible, balance } => {
                let mut mixer = ready()?;
                let serials = select(&mixer, &cible, Scope::SOUND)?;
                if let Some(balance) = balance {
                    let state = mixer.snapshot();
                    if serials.iter().all(|s| sound(&state, *s).is_none_or(|s| s.balance.is_none())) {
                        bail!("cet objet n'a pas de canal gauche et droit");
                    }
                    set_volumes(&mut mixer, &serials, &Volume::Balance(balance))?;
                }
                output.sound(&mixer, &serials, balance.is_none(), |sound| {
                    sound.balance.map_or_else(|| "aucune".to_owned(), balance_text)
                })?;
            }
            Command::Channels { cible, canaux } => {
                let mut mixer = ready()?;
                let serials = select(&mixer, &cible, Scope::SOUND)?;
                if !canaux.is_empty() {
                    set_volumes(&mut mixer, &serials, &Volume::Channels(canaux.clone()))?;
                }
                output.sound(&mixer, &serials, canaux.is_empty(), |sound| {
                    let text = |c: &crate::model::Channel| format!("{}={}", c.name, c.volume);
                    sound.channels.iter().map(text).collect::<Vec<_>>().join(" ")
                })?;
            }
            Command::Default { cible } => {
                let mut mixer = ready()?;
                let serial = only(&mixer, &cible, Scope::ENDPOINTS)?;
                mixer.set_default(serial)?;
                applied(&mut mixer, |state| state.endpoint(serial).is_some_and(|e| e.default))?;
                output.objects(&mixer, &[serial])?;
            }
            Command::Move { application, destination } => {
                let mut mixer = ready()?;
                let serials = select(&mixer, &application, Scope::APPS)?;
                let follow = ["default", "défaut", "defaut"].contains(&destination.to_lowercase().as_str());
                let to = if follow { None } else { Some(only(&mixer, &destination, Scope::ENDPOINTS)?) };
                // Un flux en pause n'est parfois relié à rien : seul son choix est alors vérifié.
                let before = mixer.snapshot();
                let linked = |serial: u64| before.app(serial).is_some_and(|app| app.device.is_some());
                for serial in &serials {
                    mixer.move_app(*serial, to)?;
                }
                applied(&mut mixer, |state| {
                    let placed = |app: &App| match to {
                        _ if app.device.is_none() && linked(app.serial) => false,
                        None => app.follows_default,
                        Some(_) => app.device == to || (!app.follows_default && app.device.is_none()),
                    };
                    serials.iter().all(|s| state.app(*s).is_none_or(placed))
                })?;
                output.objects(&mixer, &serials)?;
            }
            Command::Profile { carte, profil } => {
                let mut mixer = ready()?;
                let serial = only(&mixer, &carte, Scope::CARDS)?;
                if let Some(wanted) = &profil {
                    mixer.set_profile(serial, wanted)?;
                    applied(&mut mixer, |state| {
                        let active = |p: &Profile| {
                            p.active && (p.name == *wanted || p.label.eq_ignore_ascii_case(wanted))
                        };
                        state.card(serial).is_none_or(|card| card.profiles.iter().any(active))
                    })?;
                }
                let state = mixer.snapshot();
                let card = state.card(serial).context("cette carte a disparu")?;
                if output.json {
                    json(&[card])?;
                } else if profil.is_none() {
                    write(&output.profiles(&card.profiles));
                }
            }
            Command::Port { cible, port } => {
                let mut mixer = ready()?;
                let serial = only(&mixer, &cible, Scope::ENDPOINTS)?;
                if let Some(wanted) = &port {
                    mixer.set_port(serial, wanted)?;
                    applied(&mut mixer, |state| {
                        let active = |p: &Port| {
                            p.active && (p.name == *wanted || p.label.eq_ignore_ascii_case(wanted))
                        };
                        state.endpoint(serial).is_none_or(|e| e.ports.iter().any(active))
                    })?;
                }
                if output.json {
                    output.objects(&mixer, &[serial])?;
                } else if port.is_none() {
                    let state = mixer.snapshot();
                    let endpoint = state.endpoint(serial).context("ce périphérique a disparu")?;
                    if endpoint.ports.is_empty() {
                        write("aucun port à choisir\n");
                    }
                    write(&output.ports(&endpoint.ports));
                }
            }
            Command::Level { cible, seconds } => output.level(&cible, seconds)?,
            Command::Doctor => return output.doctor(),
            Command::Ui { toggle } => gui::open(toggle)?,
            Command::Bridge => gui::serve()?,
        }
        Ok(ExitCode::SUCCESS)
    }
}

/// Mélangeur dont l'état est complet.
fn ready() -> anyhow::Result<Mixer> {
    let mut mixer = Mixer::new()?;
    mixer.settle(READY)?;
    // Quand une carte change, WirePlumber retire puis remet la sortie par défaut dans l'instant.
    let end = Instant::now() + HESITATION;
    let undecided = |s: &Snapshot| s.wireplumber && !s.outputs.is_empty() && s.default_output().is_none();
    while mixer.connected() && Instant::now() < end && undecided(&mixer.snapshot()) {
        mixer.turn(end.saturating_duration_since(Instant::now()));
    }
    Ok(mixer)
}

fn select(mixer: &Mixer, wanted: &str, scope: Scope) -> anyhow::Result<Vec<u64>> {
    Ok(mixer.snapshot().find(wanted, scope)?.iter().map(Item::serial).collect())
}

fn only(mixer: &Mixer, wanted: &str, scope: Scope) -> anyhow::Result<u64> {
    let serials = select(mixer, wanted, scope)?;
    match serials[..] {
        [serial] => Ok(serial),
        _ => bail!("« {wanted} » désigne plusieurs objets"),
    }
}

fn sound(state: &Snapshot, serial: u64) -> Option<&Sound> {
    let endpoint = state.endpoint(serial).map(|e| &e.sound);
    endpoint.or_else(|| state.app(serial).map(|a| &a.sound))
}

fn set_volumes(mixer: &mut Mixer, serials: &[u64], volume: &Volume) -> anyhow::Result<()> {
    for serial in serials {
        mixer.set_volume(*serial, volume)?;
    }
    mixer.finish(VOLUME)
}

/// Attend que PipeWire confirme un choix : une commande qui rend la main a produit son effet.
fn applied(mixer: &mut Mixer, done: impl Fn(&Snapshot) -> bool) -> anyhow::Result<()> {
    let end = Instant::now() + APPLIED;
    loop {
        if let Some(error) = mixer.take_errors().into_iter().next() {
            bail!(error);
        }
        if mixer.settled() && done(&mixer.snapshot()) {
            return Ok(());
        }
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() {
            bail!("WirePlumber n'a pas appliqué ce choix (voir hdg-audio doctor)");
        }
        if !mixer.connected() {
            bail!("PipeWire s'est arrêté pendant la demande");
        }
        mixer.turn(left);
    }
}

fn balance_text(balance: i32) -> String {
    match balance {
        0 => "au centre".to_owned(),
        1.. => format!("{balance} % à droite"),
        _ => format!("{} % à gauche", -balance),
    }
}

/// Barre de dix cases.
fn bar(volume: u32) -> String {
    let full = (volume.min(100) as usize).div_ceil(10);
    format!("{}{}", "━".repeat(full), "─".repeat(10 - full))
}

struct Output {
    json: bool,
    style: Style,
}

/// Ligne d'un tableau : colonnes, puis complément discret.
struct Row {
    mark: &'static str,
    id: Option<u32>,
    label: String,
    sound: Option<String>,
    note: String,
}

impl Output {
    fn table(&self, rows: &[Row]) -> String {
        let width = |text: &str| text.chars().count();
        let most = rows.iter().map(|r| width(&r.label)).max().unwrap_or(0).min(40);
        let mut text = String::new();
        for row in rows {
            let id = row.id.map(|id| self.style.dim(&format!("{id:>4}  "))).unwrap_or_default();
            let label: String = row.label.chars().take(40).collect();
            let gap = " ".repeat(most - width(&label));
            let sound = row.sound.as_ref().map(|s| format!("  {s}")).unwrap_or_default();
            let note = if row.note.is_empty() { String::new() } else { self.style.dim(&row.note) };
            let line = format!("{} {id}{label}{gap}{sound}  {note}", row.mark);
            text += line.trim_end();
            text.push('\n');
        }
        text
    }

    fn volume(&self, sound: &Sound) -> String {
        match sound.volume {
            None => " ".repeat(16),
            Some(volume) if sound.muted => self.style.dim(&format!("{} {volume:>3} %", "·".repeat(10))),
            Some(volume) => format!("{} {volume:>3} %", self.style.paint("36", &bar(volume))),
        }
    }

    fn endpoint(&self, endpoint: &Endpoint, id: bool) -> Row {
        let port = endpoint.ports.iter().find(|p| p.active).map(|p| p.label.clone());
        let muted = endpoint.sound.muted.then(|| "coupé".to_owned());
        Row {
            mark: if endpoint.default && id { "*" } else { " " },
            id: id.then_some(endpoint.id),
            label: endpoint.label.clone(),
            sound: Some(self.volume(&endpoint.sound)),
            note: [muted, port].into_iter().flatten().collect::<Vec<_>>().join(" · "),
        }
    }

    fn app(&self, state: &Snapshot, app: &App, id: bool) -> Row {
        let device = app.device.and_then(|serial| state.endpoint(serial)).map(|e| {
            let arrow = if app.capture { "←" } else { "→" };
            format!("{arrow} {}", e.label)
        });
        let muted = app.sound.muted.then(|| "coupé".to_owned());
        let title = (!app.title.is_empty()).then(|| app.title.clone());
        Row {
            mark: " ",
            id: id.then_some(app.id),
            label: app.label.clone(),
            sound: Some(self.volume(&app.sound)),
            note: [muted, device, title].into_iter().flatten().collect::<Vec<_>>().join(" · "),
        }
    }

    fn section(&self, title: &str, rows: &[Row], empty: &str) -> String {
        let body = if rows.is_empty() { format!("  {}\n", self.style.dim(empty)) } else { self.table(rows) };
        format!("{}\n{body}", self.style.bold(title))
    }

    fn warn(&self, state: &Snapshot) -> String {
        if state.wireplumber {
            return String::new();
        }
        self.style.paint("33", "! WirePlumber est arrêté : voir hdg-audio doctor\n\n")
    }

    fn status(&self, state: &Snapshot) -> anyhow::Result<()> {
        let (output, input) = (state.default_output(), state.default_input());
        if self.json {
            return json(&serde_json::json!({
                "wireplumber": state.wireplumber,
                "output": output,
                "input": input,
                "apps": state.apps,
            }));
        }
        let one = |e: Option<&Endpoint>| e.map(|e| self.endpoint(e, false)).into_iter().collect::<Vec<_>>();
        let apps: Vec<_> = state.apps.iter().map(|app| self.app(state, app, false)).collect();
        let text = [
            self.section("Sortie", &one(output), "aucune"),
            self.section("Micro", &one(input), "aucun"),
            self.section("Applications", &apps, "aucune n'utilise le son"),
        ];
        write(&(self.warn(state) + &text.join("\n")));
        Ok(())
    }

    fn list(&self, state: &Snapshot) -> anyhow::Result<()> {
        if self.json {
            return json(state);
        }
        let endpoints = |list: &[Endpoint]| list.iter().map(|e| self.endpoint(e, true)).collect::<Vec<_>>();
        let apps: Vec<_> = state.apps.iter().map(|app| self.app(state, app, true)).collect();
        let cards: Vec<_> = state
            .cards
            .iter()
            .map(|card| Row {
                mark: " ",
                id: Some(card.id),
                label: card.label.clone(),
                sound: None,
                note: card.profiles.iter().find(|p| p.active).map(|p| p.label.clone()).unwrap_or_default(),
            })
            .collect();
        let text = [
            self.section("Sorties", &endpoints(&state.outputs), "aucune"),
            self.section("Micros", &endpoints(&state.inputs), "aucun"),
            self.section("Applications", &apps, "aucune n'utilise le son"),
            self.section("Cartes", &cards, "aucune"),
        ];
        write(&(self.warn(state) + &text.join("\n")));
        Ok(())
    }

    fn choices<'a>(&self, choices: impl Iterator<Item = (&'a str, &'a str, bool, bool)>) -> String {
        let rows: Vec<_> = choices
            .map(|(name, label, active, available)| Row {
                mark: if active { "*" } else { " " },
                id: None,
                label: label.to_owned(),
                sound: None,
                note: if available { name.to_owned() } else { format!("{name} · rien de branché") },
            })
            .collect();
        self.table(&rows)
    }

    fn profiles(&self, profiles: &[Profile]) -> String {
        self.choices(profiles.iter().map(|p| (p.name.as_str(), p.label.as_str(), p.active, p.available)))
    }

    fn ports(&self, ports: &[Port]) -> String {
        self.choices(ports.iter().map(|p| (p.name.as_str(), p.label.as_str(), p.active, p.available)))
    }

    fn show(&self, state: &Snapshot, items: &[Item<'_>]) -> anyhow::Result<()> {
        if self.json {
            return json(&items.iter().map(value).collect::<Result<Vec<_>, _>>()?);
        }
        let mut blocks = Vec::new();
        for item in items {
            let mut text = format!("{}\n", self.style.bold(item.label()));
            let mut fact = |name: &str, value: &str| {
                if !value.is_empty() {
                    text += &format!("  {} {value}\n", self.style.dim(&format!("{name:<12}")));
                }
            };
            fact("Identifiant", &item.id().to_string());
            let device =
                |serial: Option<u64>| serial.and_then(|s| state.endpoint(s)).map(|e| e.label.as_str());
            match item {
                Item::Endpoint(e) => fact("Nom", &e.name),
                Item::Card(c) => fact("Nom", &c.name),
                Item::App(a) => {
                    fact("Contenu", &a.title);
                    fact(if a.capture { "Source" } else { "Sortie" }, device(a.device).unwrap_or("aucune"));
                    let follows = if a.follows_default { "suit le choix par défaut" } else { "fixée" };
                    fact("Destination", follows);
                }
            }
            if let Some(sound) = item.sound() {
                fact("Son", if sound.muted { "coupé" } else { "actif" });
                fact("Volume", &sound.volume.map(|v| format!("{v} %")).unwrap_or_default());
                fact("Balance", &sound.balance.map(balance_text).unwrap_or_default());
                for channel in &sound.channels {
                    fact(&channel.name, &format!("{:>3} %  {}", channel.volume, channel.label));
                }
            }
            match item {
                Item::Endpoint(e) if !e.ports.is_empty() => {
                    text += &format!("\n{}\n{}", self.style.bold("Ports"), self.ports(&e.ports));
                }
                Item::Card(c) => {
                    text += &format!("\n{}\n{}", self.style.bold("Profils"), self.profiles(&c.profiles));
                }
                _ => {}
            }
            blocks.push(text);
        }
        write(&blocks.join("\n"));
        Ok(())
    }

    /// Objets touchés par une commande, en JSON seulement.
    fn objects(&self, mixer: &Mixer, serials: &[u64]) -> anyhow::Result<()> {
        self.sound(mixer, serials, false, |_| String::new())
    }

    /// Objets en JSON ; sinon, une valeur par objet si elle est demandée.
    fn sound(
        &self,
        mixer: &Mixer,
        serials: &[u64],
        ask: bool,
        text: impl Fn(&Sound) -> String,
    ) -> anyhow::Result<()> {
        let state = mixer.snapshot();
        if self.json {
            let endpoints = serials.iter().filter_map(|s| state.endpoint(*s)).map(Item::Endpoint);
            let apps = serials.iter().filter_map(|s| state.app(*s)).map(Item::App);
            let items: Vec<_> = endpoints.chain(apps).collect();
            return json(&items.iter().map(value).collect::<Result<Vec<_>, _>>()?);
        }
        if ask {
            for found in serials.iter().filter_map(|serial| sound(&state, *serial)) {
                write(&(text(found) + "\n"));
            }
        }
        Ok(())
    }

    /// Niveau d'un objet, jusqu'à l'interruption ou sa disparition.
    fn level(&self, wanted: &str, seconds: Option<u64>) -> anyhow::Result<()> {
        let mut mixer = ready()?;
        let serial = select(&mixer, wanted, Scope::SOUND)?[0];
        mixer.watch(BTreeSet::from([serial]));
        let end = seconds.map(|s| Instant::now() + Duration::from_secs(s));
        let live = !self.json && std::io::stdout().is_terminal();
        let mut next = Instant::now() + pw::METER_EVERY;
        while end.is_none_or(|end| Instant::now() < end) {
            mixer.turn(next.saturating_duration_since(Instant::now()));
            if sound(&mixer.snapshot(), serial).is_none() {
                bail!("« {wanted} » a disparu");
            }
            if Instant::now() < next {
                continue;
            }
            next = Instant::now() + pw::METER_EVERY;
            let levels = mixer.levels().remove(&serial).unwrap_or_default();
            let levels: Vec<_> = levels.into_iter().map(crate::volume::percent).collect();
            let line = if self.json {
                serde_json::to_string(&serde_json::json!({ "levels": levels }))? + "\n"
            } else {
                let bars: Vec<_> = levels.iter().map(|l| format!("{} {l:>3} %", bar(*l))).collect();
                let text = bars.join("   ");
                if live { format!("\r\x1b[K{text}") } else { text + "\n" }
            };
            if !write(&line) {
                return Ok(());
            }
        }
        if live {
            write("\n");
        }
        Ok(())
    }

    fn doctor(&self) -> anyhow::Result<ExitCode> {
        let checks = doctor::run();
        if self.json {
            json(&checks)?;
        } else {
            let mut text = String::new();
            for check in &checks {
                let mark = match check.verdict {
                    Verdict::Ok => self.style.paint("32", "✓"),
                    Verdict::Warning => self.style.paint("33", "!"),
                    Verdict::Error => self.style.paint("31", "✗"),
                };
                text += &format!("{mark} {:<14} {}\n", check.name, check.detail);
                if let Some(fix) = &check.fix {
                    text += &format!("  {:<14} {}\n", "", self.style.paint("36", fix));
                }
            }
            write(&text);
        }
        let failed = checks.iter().any(|check| check.verdict == Verdict::Error);
        Ok(if failed { ExitCode::FAILURE } else { ExitCode::SUCCESS })
    }
}

/// Objet en JSON, avec sa catégorie.
fn value(item: &Item<'_>) -> serde_json::Result<serde_json::Value> {
    match item {
        Item::Endpoint(e) => serde_json::to_value(e),
        Item::App(a) => serde_json::to_value(a),
        Item::Card(c) => serde_json::to_value(c),
    }
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory as _;

    use super::*;

    #[test]
    fn the_command_line_is_consistent() {
        Cli::command().debug_assert();
    }

    #[test]
    fn volumes_are_absolute_or_relative() {
        assert_eq!(parse_volume("50"), Ok(Volume::To(50)));
        assert_eq!(parse_volume("50%"), Ok(Volume::To(50)));
        assert_eq!(parse_volume("+5"), Ok(Volume::By(5)));
        assert_eq!(parse_volume("-5%"), Ok(Volume::By(-5)));
        for wrong in ["", "+", "-", "151", "--5", "+-5", "x", "é", "1e3"] {
            assert!(parse_volume(wrong).is_err(), "{wrong}");
        }
    }

    #[test]
    fn negative_values_are_not_options() {
        for command in [["volume", "sortie", "-5"], ["balance", "sortie", "-40"]] {
            assert!(Cli::try_parse_from(["hdg-audio"].into_iter().chain(command)).is_ok());
        }
        assert!(Cli::try_parse_from(["hdg-audio", "balance", "sortie", "-101"]).is_err());
    }

    #[test]
    fn channels_are_named() {
        assert_eq!(parse_channel("FL=40"), Ok(("FL".to_owned(), 40)));
        assert!(parse_channel("FL").is_err() && parse_channel("FL=x").is_err());
    }
}
