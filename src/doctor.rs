//! Diagnostic : ce qui empêche le son de fonctionner, et la commande qui corrige.
//!
//! Les commandes proposées désignent les objets par leur identifiant : un nom vient d'un appareil ou
//! d'une application, et n'a rien à faire dans une ligne à copier dans un terminal.

use std::{
    collections::BTreeSet,
    fs, io,
    path::PathBuf,
    time::{Duration, Instant},
};

use serde::Serialize;

use crate::{
    label,
    model::{Card, Endpoint, Snapshot},
    pw::Mixer,
    volume,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Verdict {
    Ok,
    Warning,
    Error,
}

#[derive(Debug, Serialize)]
pub struct Check {
    pub name: &'static str,
    pub verdict: Verdict,
    pub detail: String,
    /// Commande qui corrige.
    pub fix: Option<String>,
}

impl Check {
    fn ok(name: &'static str, detail: impl Into<String>) -> Self {
        Self { name, verdict: Verdict::Ok, detail: detail.into(), fix: None }
    }

    fn warning(name: &'static str, detail: impl Into<String>, fix: impl Into<String>) -> Self {
        Self { name, verdict: Verdict::Warning, detail: detail.into(), fix: Some(fix.into()) }
    }

    fn error(name: &'static str, detail: impl Into<String>, fix: impl Into<String>) -> Self {
        Self { name, verdict: Verdict::Error, detail: detail.into(), fix: Some(fix.into()) }
    }
}

const PIPEWIRE: &str = "PipeWire";
const WIREPLUMBER: &str = "WirePlumber";
const PULSE: &str = "PulseAudio";
const CARDS: &str = "Cartes";
const OUTPUT: &str = "Sortie";
const INPUT: &str = "Micro";
const APPS: &str = "Applications";
const SIGNAL: &str = "Signal";

/// Ce que le système dit du son, en dehors de PipeWire.
#[derive(Debug, Default)]
struct System {
    /// Cartes vues par le noyau.
    cards: Vec<String>,
    /// Vrai si la session n'a pas le droit d'ouvrir les cartes.
    denied: bool,
    /// Vrai si le socket de PulseAudio existe.
    pulse_socket: bool,
    /// Vrai si le vrai serveur PulseAudio tourne.
    pulse_server: bool,
}

impl System {
    fn read() -> Self {
        let runtime = std::env::var_os("XDG_RUNTIME_DIR").map(PathBuf::from).unwrap_or_default();
        let folders = |path: &str| fs::read_dir(path).into_iter().flatten().flatten();
        let refused = |path: PathBuf| {
            fs::File::open(path).is_err_and(|error| error.kind() == io::ErrorKind::PermissionDenied)
        };
        let mut controls = folders("/dev/snd")
            .filter(|entry| entry.file_name().to_string_lossy().starts_with("controlC"))
            .map(|entry| entry.path());
        let running = |name: &str| {
            folders("/proc")
                .filter_map(|entry| fs::read_to_string(entry.path().join("comm")).ok())
                .any(|comm| comm.trim() == name)
        };
        Self {
            cards: parse_cards(&fs::read_to_string("/proc/asound/cards").unwrap_or_default()),
            denied: controls.any(refused),
            pulse_socket: runtime.join("pulse/native").exists(),
            pulse_server: running("pulseaudio"),
        }
    }
}

/// Lignes « 0 [PCH ]: HDA-Intel - HDA Intel PCH », suivies d'une ligne de précisions.
fn parse_cards(text: &str) -> Vec<String> {
    let names = text.lines().filter_map(|line| line.split_once("]: ")).map(|(_, name)| name);
    names.map(|name| label::clean(name.split_once(" - ").map_or(name, |(_, name)| name))).collect()
}

/// Mesure ce qui sort de la sortie par défaut, si une application y joue.
fn signal(mixer: &mut Mixer, state: &Snapshot) -> Option<f32> {
    let output = state.default_output()?;
    let playing = |app: &crate::model::App| !app.capture && app.running && app.device == Some(output.serial);
    if !state.apps.iter().any(playing) {
        return None;
    }
    mixer.watch(BTreeSet::from([output.serial]));
    let end = Instant::now() + Duration::from_millis(600);
    let mut most: f32 = 0.0;
    while Instant::now() < end {
        mixer.turn(end.saturating_duration_since(Instant::now()));
        most = mixer.levels().values().flatten().copied().fold(most, f32::max);
    }
    mixer.watch(BTreeSet::new());
    Some(most)
}

pub fn run() -> Vec<Check> {
    let system = System::read();
    let mixer = Mixer::new().and_then(|mut mixer| {
        mixer.settle(Duration::from_secs(3))?;
        Ok(mixer)
    });
    match mixer {
        Ok(mut mixer) => {
            let state = mixer.snapshot();
            let signal = signal(&mut mixer, &state);
            diagnose(&system, Some(&state), signal)
        }
        Err(_) => diagnose(&system, None, None),
    }
}

fn diagnose(system: &System, state: Option<&Snapshot>, signal: Option<f32>) -> Vec<Check> {
    let mut checks = Vec::new();
    match state {
        None => checks.push(Check::error(
            PIPEWIRE,
            "ne répond pas : aucun son n'est possible",
            "systemctl --user enable --now pipewire.socket && systemctl --user restart pipewire",
        )),
        Some(state) => checks.push(Check::ok(PIPEWIRE, state.pipewire.clone())),
    }
    let manager = state.is_some_and(|state| state.wireplumber);
    if state.is_some() {
        checks.push(if manager {
            Check::ok(WIREPLUMBER, "en marche")
        } else {
            Check::error(
                WIREPLUMBER,
                "arrêté : rien ne relie les applications aux cartes, et aucun réglage n'est mémorisé",
                "systemctl --user enable --now wireplumber",
            )
        });
    }
    checks.push(pulse(system));
    checks.push(cards(system, state, manager));
    // Sans WirePlumber, il n'y a ni carte ni sortie : le reste n'en serait que la conséquence.
    if let Some(state) = state.filter(|_| manager) {
        checks.push(output(state));
        checks.push(input(state));
        checks.extend(apps(state));
        checks.extend(signal.map(|level| arrival(state, level)));
    }
    checks
}

fn pulse(system: &System) -> Check {
    if system.pulse_server {
        return Check::error(
            PULSE,
            "le serveur pulseaudio tourne et retient les cartes à la place de PipeWire",
            "systemctl --user disable --now pulseaudio.socket pulseaudio.service && sudo pacman -S pipewire-pulse",
        );
    }
    if !system.pulse_socket {
        return Check::error(
            PULSE,
            "pas de socket : Firefox, Steam et la plupart des applications restent muettes",
            "sudo pacman -S --needed pipewire-pulse && systemctl --user enable --now pipewire-pulse.socket",
        );
    }
    Check::ok(PULSE, "les applications PulseAudio passent par PipeWire")
}

fn cards(system: &System, state: Option<&Snapshot>, manager: bool) -> Check {
    let seen = system.cards.join(", ");
    if system.denied {
        // Le groupe audio contournerait logind, et donnerait le son à une session en arrière-plan.
        return Check::error(
            CARDS,
            "cette session n'a pas le droit d'ouvrir les cartes : elle n'est pas la session active",
            "loginctl session-status",
        );
    }
    let known = state.map_or(0, |state| state.cards.iter().filter(|card| !card.bluetooth).count());
    match (system.cards.is_empty(), known) {
        (true, 0) if state.is_some_and(|s| !s.outputs.is_empty()) => {
            Check::ok(CARDS, "aucune carte dans la machine, une autre sortie est disponible")
        }
        (true, 0) => Check::warning(
            CARDS,
            "le noyau ne voit aucune carte son",
            "sudo pacman -S --needed sof-firmware alsa-ucm-conf && sudo dmesg | grep -iE 'snd|sof|audio'",
        ),
        (false, 0) if manager => Check::error(
            CARDS,
            format!("{seen} : vue par le noyau, mais pas par PipeWire"),
            "systemctl --user restart wireplumber && sudo fuser -v /dev/snd/*",
        ),
        _ if seen.is_empty() => Check::ok(CARDS, format!("{known} connue(s) de PipeWire")),
        _ => Check::ok(CARDS, seen),
    }
}

/// Premier profil disponible qui apporte une sortie ou un micro.
fn useful_profile(card: &Card, output: bool) -> Option<&str> {
    let gives = |name: &str| match (card.bluetooth, output) {
        (true, true) => name.starts_with("a2dp-sink"),
        (true, false) => name.starts_with("headset"),
        (false, true) => name.contains("output:"),
        (false, false) => name.contains("input:"),
    };
    card.profiles.iter().find(|p| p.available && !p.active && gives(&p.name)).map(|p| p.name.as_str())
}

fn profile_fix(state: &Snapshot, output: bool) -> Option<String> {
    // Une vraie carte d'abord : elle est toujours là.
    let mut cards: Vec<_> = state.cards.iter().collect();
    cards.sort_by_key(|card| card.bluetooth);
    cards.iter().find_map(|card| {
        useful_profile(card, output).map(|profile| format!("hdg-audio profile {} {profile}", card.id))
    })
}

/// Ce qui rend muet un périphérique : silence, volume nul ou port sans rien de branché.
fn silence(name: &'static str, endpoint: &Endpoint) -> Option<Check> {
    let (id, label) = (endpoint.id, &endpoint.label);
    if endpoint.sound.muted {
        return Some(Check::error(name, format!("{label} : son coupé"), format!("hdg-audio mute {id} off")));
    }
    if endpoint.sound.volume == Some(0) {
        return Some(Check::error(
            name,
            format!("{label} : volume à 0"),
            format!("hdg-audio volume {id} 40"),
        ));
    }
    if let Some(check) = unplugged(name, endpoint) {
        return Some(check);
    }
    if endpoint.sound.volume.is_some_and(|v| v < 10) {
        return Some(Check::warning(
            name,
            format!("{label} : volume très bas ({} %)", endpoint.sound.volume.unwrap_or(0)),
            format!("hdg-audio volume {id} 40"),
        ));
    }
    None
}

/// Port actif sur lequel rien n'est branché.
fn unplugged(name: &'static str, endpoint: &Endpoint) -> Option<Check> {
    let port = endpoint.ports.iter().find(|p| p.active && !p.available)?;
    let other = endpoint.ports.iter().find(|p| p.available);
    let fix = other.map_or_else(
        || "hdg-audio list".to_owned(),
        |other| format!("hdg-audio port {} {}", endpoint.id, other.name),
    );
    let detail = format!("{} : rien n'est branché sur « {} »", endpoint.label, port.label);
    Some(Check::error(name, detail, fix))
}

fn described(endpoint: &Endpoint) -> String {
    let volume = endpoint.sound.volume.map(|v| format!("{v} %"));
    let port = endpoint.ports.iter().find(|p| p.active).map(|p| p.label.clone());
    [Some(endpoint.label.clone()), port, volume].into_iter().flatten().collect::<Vec<_>>().join(", ")
}

fn output(state: &Snapshot) -> Check {
    // WirePlumber ne choisit pas une sortie dont le port est débranché : c'est lui qu'il faut changer.
    let blocked = || state.outputs.iter().find_map(|endpoint| unplugged(OUTPUT, endpoint));
    match state.default_output() {
        Some(endpoint) => silence(OUTPUT, endpoint).unwrap_or_else(|| Check::ok(OUTPUT, described(endpoint))),
        None => match (state.outputs.first(), profile_fix(state, true)) {
            (Some(first), _) => blocked().unwrap_or_else(|| {
                Check::error(OUTPUT, "aucune n'est choisie", format!("hdg-audio default {}", first.id))
            }),
            (None, Some(fix)) => Check::error(OUTPUT, "aucune : le profil de la carte n'en fournit pas", fix),
            (None, None) => Check::error(
                OUTPUT,
                "aucune : brancher un casque, un écran ou des enceintes",
                "systemctl --user restart wireplumber",
            ),
        },
    }
}

/// L'absence de micro n'empêche pas d'entendre : elle n'est jamais une erreur.
fn input(state: &Snapshot) -> Check {
    let mut check = match state.default_input() {
        Some(endpoint) => silence(INPUT, endpoint).unwrap_or_else(|| Check::ok(INPUT, described(endpoint))),
        None => match profile_fix(state, false) {
            Some(fix) => {
                let headset = state.cards.iter().any(|c| c.bluetooth);
                let why = if headset { "le profil actuel du casque n'en a pas" } else { "profil sans micro" };
                Check::warning(INPUT, format!("aucun : {why}"), fix)
            }
            None => Check::ok(INPUT, "aucun micro branché"),
        },
    };
    if check.verdict == Verdict::Error {
        check.verdict = Verdict::Warning;
    }
    check
}

fn apps(state: &Snapshot) -> Vec<Check> {
    let mut checks = Vec::new();
    for app in &state.apps {
        let (id, label) = (app.id, &app.label);
        let device = app.device.and_then(|serial| state.endpoint(serial));
        if app.sound.muted {
            checks.push(Check::warning(
                APPS,
                format!("{label} : son coupé"),
                format!("hdg-audio mute {id} off"),
            ));
        } else if app.sound.volume == Some(0) {
            checks.push(Check::warning(
                APPS,
                format!("{label} : volume à 0"),
                format!("hdg-audio volume {id} 100"),
            ));
        } else if app.running && device.is_none() {
            checks.push(Check::warning(
                APPS,
                format!("{label} : reliée à rien"),
                format!("hdg-audio move {id} default"),
            ));
        } else if let Some(device) = device.filter(|d| !d.default)
            && silence(APPS, device).is_some_and(|check| check.verdict == Verdict::Error)
        {
            checks.push(Check::warning(
                APPS,
                format!("{label} : placée sur {}, qui est muet", device.label),
                format!("hdg-audio move {id} default"),
            ));
        }
    }
    if checks.is_empty() {
        let detail = match state.apps.len() {
            0 => "aucune n'utilise le son".to_owned(),
            1 => "1, rien ne la bloque".to_owned(),
            count => format!("{count}, rien ne les bloque"),
        };
        checks.push(Check::ok(APPS, detail));
    }
    checks
}

fn arrival(state: &Snapshot, level: f32) -> Check {
    let percent = volume::percent(level);
    if percent > 0 {
        let detail =
            format!("le son atteint la sortie (niveau {percent} %) : au-delà, voir câble et amplificateur");
        return Check::ok(SIGNAL, detail);
    }
    let id = state.default_output().map(|output| output.id).unwrap_or_default();
    Check::warning(
        SIGNAL,
        "une application joue, mais la sortie ne reçoit que du silence",
        format!("hdg-audio level {id}"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{
        Kind, Port, Profile,
        tests::{app, endpoint},
    };

    fn healthy_system() -> System {
        System { cards: vec!["HDA Intel PCH".into()], pulse_socket: true, ..System::default() }
    }

    fn card() -> Card {
        let profile =
            |name: &str, active| Profile { name: name.into(), label: name.into(), active, available: true };
        Card {
            id: 50,
            serial: 1050,
            name: "alsa_card.x".into(),
            label: "Audio interne".into(),
            kind: Kind::Card,
            bluetooth: false,
            profiles: vec![profile("off", false), profile("output:analog-stereo", true)],
        }
    }

    fn healthy() -> Snapshot {
        let mut output = endpoint(40, "Haut-parleurs");
        output.default = true;
        output.sound.volume = Some(40);
        Snapshot { wireplumber: true, outputs: vec![output], cards: vec![card()], ..Snapshot::default() }
    }

    fn problems(system: &System, state: Option<&Snapshot>) -> Vec<(&'static str, String)> {
        let checks = diagnose(system, state, None);
        checks.into_iter().filter_map(|check| Some((check.name, check.fix?))).collect()
    }

    #[test]
    fn a_healthy_system_has_nothing_to_fix() {
        assert_eq!(problems(&healthy_system(), Some(&healthy())), []);
    }

    #[test]
    fn a_stopped_service_is_the_only_cause_reported() {
        let found = problems(&healthy_system(), None);
        assert_eq!(found.len(), 1);
        assert!(found[0].1.contains("pipewire.socket"));
        let orphan = Snapshot::default();
        let found = problems(&healthy_system(), Some(&orphan));
        assert_eq!((found.len(), found[0].0), (1, WIREPLUMBER));
    }

    #[test]
    fn a_silent_output_is_explained() {
        let mut state = healthy();
        state.outputs[0].sound.muted = true;
        assert_eq!(problems(&healthy_system(), Some(&state)), [(OUTPUT, "hdg-audio mute 40 off".into())]);
        state.outputs[0].sound.muted = false;
        state.outputs[0].sound.volume = Some(0);
        assert_eq!(problems(&healthy_system(), Some(&state)), [(OUTPUT, "hdg-audio volume 40 40".into())]);
    }

    #[test]
    fn an_unplugged_port_points_to_a_plugged_one() {
        let mut state = healthy();
        let port =
            |name: &str, active, available| Port { name: name.into(), label: name.into(), active, available };
        state.outputs[0].ports = vec![port("headphones", true, false), port("speaker", false, true)];
        assert_eq!(problems(&healthy_system(), Some(&state)), [(OUTPUT, "hdg-audio port 40 speaker".into())]);
    }

    #[test]
    fn a_card_switched_off_gets_a_profile_back() {
        let mut state = healthy();
        state.outputs.clear();
        state.cards[0].profiles[0].active = true;
        state.cards[0].profiles[1].active = false;
        let fix = "hdg-audio profile 50 output:analog-stereo".to_owned();
        assert_eq!(problems(&healthy_system(), Some(&state)), [(OUTPUT, fix)]);
    }

    #[test]
    fn other_servers_and_rights_are_checked() {
        let system = System { pulse_server: true, denied: true, ..healthy_system() };
        let names: Vec<_> = problems(&system, Some(&healthy())).into_iter().map(|(name, _)| name).collect();
        assert_eq!(names, [PULSE, CARDS]);
    }

    #[test]
    fn a_silent_app_never_hides_behind_a_healthy_output() {
        let mut state = healthy();
        let mut player = app(60, "mpv", "");
        player.device = Some(1040);
        player.sound.muted = true;
        state.apps = vec![player];
        assert_eq!(problems(&healthy_system(), Some(&state)), [(APPS, "hdg-audio mute 60 off".into())]);
    }

    #[test]
    fn commands_never_contain_a_foreign_name() {
        let mut state = healthy();
        state.outputs[0].label = "$(reboot)".into();
        state.outputs[0].sound.muted = true;
        assert!(problems(&healthy_system(), Some(&state)).iter().all(|(_, fix)| !fix.contains("reboot")));
    }

    #[test]
    fn kernel_cards_are_read() {
        let text =
            " 0 [PCH            ]: HDA-Intel - HDA Intel PCH\n                      HDA Intel PCH at 0x1\n";
        assert_eq!(parse_cards(text), ["HDA Intel PCH"]);
        assert_eq!(parse_cards("--- no soundcards ---\n"), Vec::<String>::new());
    }
}
