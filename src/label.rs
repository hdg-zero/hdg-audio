//! Noms affichés et catégories, à partir des propriétés de PipeWire.

use std::collections::HashMap;

use crate::{model::Kind, volume::Side};

pub type Props = HashMap<String, String>;

/// Un nom vient d'une application ou d'un appareil : sans caractère de contrôle, ni marque de sens de
/// lecture qui permettrait d'en imiter un autre.
pub fn clean(text: &str) -> String {
    let hidden = |c: char| {
        c.is_control()
            || matches!(c, '\u{200e}' | '\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    };
    text.chars().map(|c| if hidden(c) { ' ' } else { c }).collect::<String>().trim().to_owned()
}

fn first(props: &Props, keys: &[&str]) -> Option<String> {
    keys.iter().filter_map(|key| props.get(*key)).map(|text| clean(text)).find(|text| !text.is_empty())
}

/// Même ordre que le shell : le surnom est plus court que la description.
pub fn endpoint(props: &Props) -> String {
    first(props, &["node.nick", "node.description", "node.name"]).unwrap_or_else(|| "Périphérique".to_owned())
}

pub fn card(props: &Props) -> String {
    let keys = ["device.description", "device.nick", "device.alias", "device.name"];
    first(props, &keys).unwrap_or_else(|| "Carte".to_owned())
}

pub fn app(props: &Props) -> String {
    let keys = ["application.name", "node.description", "application.process.binary", "node.name"];
    first(props, &keys).unwrap_or_else(|| "Application".to_owned())
}

/// Ce que joue l'application, s'il ne répète pas son nom.
pub fn title(props: &Props, app: &str) -> String {
    first(props, &["media.title", "media.name"]).filter(|title| title != app).unwrap_or_default()
}

pub fn bluetooth(props: &Props) -> bool {
    props.get("device.api").is_some_and(|api| api == "bluez5")
        || props.get("device.bus").is_some_and(|bus| bus == "bluetooth")
        || props.contains_key("api.bluez5.address")
}

/// Catégorie d'un périphérique. Le port actif est plus précis que la carte : la même sortie sert
/// souvent au casque et aux haut-parleurs.
pub fn kind(props: &Props, port_type: Option<&str>, capture: bool) -> Kind {
    let form = props.get("device.form-factor").or_else(|| props.get("device.form_factor"));
    let form = port_type.or(form.map(String::as_str)).unwrap_or_default();
    let name = props.get("node.name").map(String::as_str).unwrap_or_default();
    match form {
        "headphones" | "headphone" if !capture => Kind::Headphones,
        "headset" | "hands-free" | "handset" => Kind::Headset,
        "hdmi" => Kind::Hdmi,
        "spdif" | "aes" => Kind::Digital,
        "webcam" => Kind::Webcam,
        _ if capture && (props.contains_key("device.id") || bluetooth(props)) => Kind::Microphone,
        _ if name.contains("hdmi") => Kind::Hdmi,
        _ if name.contains("iec958") => Kind::Digital,
        _ if props.contains_key("device.id") || bluetooth(props) => Kind::Speaker,
        _ if props.get("node.virtual").is_some_and(|v| v == "false") => {
            if capture {
                Kind::Microphone
            } else {
                Kind::Speaker
            }
        }
        _ => Kind::Virtual,
    }
}

pub fn card_kind(props: &Props) -> Kind {
    match props.get("device.form-factor").map(String::as_str) {
        Some("headphone") => Kind::Headphones,
        Some("headset" | "hands-free") => Kind::Headset,
        Some("webcam") => Kind::Webcam,
        Some("speaker" | "portable") => Kind::Speaker,
        _ if bluetooth(props) => Kind::Headphones,
        _ => Kind::Card,
    }
}

/// Nom d'un profil. Ceux du Bluetooth s'écrivent comme dans hdg-bluetooth ; ceux d'une carte sont déjà
/// décrits, et souvent traduits, par PipeWire.
pub fn profile(name: &str, description: &str) -> String {
    let base = match name {
        "off" => return "Désactivé".to_owned(),
        "pro-audio" => return "Pro Audio (canaux bruts)".to_owned(),
        _ if name.starts_with("a2dp") => "Haute fidélité",
        _ if name.starts_with("headset") => "Appel avec micro",
        _ if description.is_empty() => return clean(name),
        _ => return clean(description),
    };
    match description.split("codec ").nth(1) {
        Some(codec) => format!("{base} · {}", clean(codec.trim_end_matches(')'))),
        None => base.to_owned(),
    }
}

/// Nom et côté d'un canal.
pub fn channel(name: &str) -> (String, Side) {
    use Side::{Center, Left, Right};
    let (label, side) = match name {
        "MONO" => ("Mono", Center),
        "FL" => ("Avant gauche", Left),
        "FR" => ("Avant droit", Right),
        "FC" => ("Centre", Center),
        "LFE" => ("Caisson de basses", Center),
        "SL" => ("Côté gauche", Left),
        "SR" => ("Côté droit", Right),
        "RL" => ("Arrière gauche", Left),
        "RR" => ("Arrière droit", Right),
        "RC" => ("Arrière centre", Center),
        "FLC" => ("Avant centre gauche", Left),
        "FRC" => ("Avant centre droit", Right),
        "TFL" => ("Haut avant gauche", Left),
        "TFR" => ("Haut avant droit", Right),
        "TRL" => ("Haut arrière gauche", Left),
        "TRR" => ("Haut arrière droit", Right),
        _ => match name.strip_prefix("AUX") {
            Some(rank) => return (format!("Canal {rank}"), Center),
            None => return (name.to_owned(), Center),
        },
    };
    (label.to_owned(), side)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(pairs: &[(&str, &str)]) -> Props {
        pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
    }

    #[test]
    fn bluetooth_profiles_are_named_like_hdg_bluetooth() {
        let codec = "High Fidelity Playback (A2DP Sink, codec LDAC)";
        assert_eq!(profile("a2dp-sink-ldac", codec), "Haute fidélité · LDAC");
        assert_eq!(
            profile("headset-head-unit", "Headset Head Unit (HSP/HFP, codec mSBC)"),
            "Appel avec micro · mSBC"
        );
        assert_eq!(profile("off", "Off"), "Désactivé");
        assert_eq!(profile("output:hdmi-stereo", "Stéréo numérique (HDMI)"), "Stéréo numérique (HDMI)");
    }

    #[test]
    fn names_cannot_disguise_themselves() {
        assert_eq!(clean("mpv\u{202e}\n"), "mpv");
        assert_eq!(app(&props(&[("application.name", "\u{200f}"), ("node.name", "x")])), "x");
    }

    #[test]
    fn the_active_port_tells_what_is_used() {
        let card = props(&[("device.id", "40"), ("node.name", "alsa_output.pci")]);
        assert_eq!(kind(&card, Some("headphones"), false), Kind::Headphones);
        assert_eq!(kind(&card, Some("speaker"), false), Kind::Speaker);
        assert_eq!(kind(&card, Some("mic"), true), Kind::Microphone);
        assert_eq!(kind(&props(&[("node.name", "effets")]), None, false), Kind::Virtual);
    }

    #[test]
    fn channels_have_a_side() {
        assert_eq!(channel("RL"), ("Arrière gauche".to_owned(), Side::Left));
        assert_eq!(channel("AUX3"), ("Canal 3".to_owned(), Side::Center));
    }
}
