//! Objets connus de PipeWire, et leur traduction en [`Snapshot`]. Aucune entrée-sortie ici.

use std::collections::{BTreeMap, HashMap};

use super::pod::{Levels, Profile, Route, channel_name};
use crate::{
    label::{self, Props},
    model::{self, App, Card, Channel, Endpoint, Port, Snapshot, Sound},
    volume::{self, Side},
};

#[derive(Debug, Default)]
pub(super) struct Node {
    pub(super) serial: u64,
    pub(super) props: Props,
    pub(super) running: bool,
    pub(super) levels: Option<Levels>,
}

#[derive(Debug, Default)]
pub(super) struct Device {
    pub(super) serial: u64,
    pub(super) props: Props,
    pub(super) profiles: Vec<Profile>,
    pub(super) active: Option<i32>,
    pub(super) routes: Vec<Route>,
    pub(super) active_routes: Vec<Route>,
}

#[derive(Debug, Default)]
pub(super) struct World {
    pub(super) version: String,
    pub(super) nodes: BTreeMap<u32, Node>,
    pub(super) devices: BTreeMap<u32, Device>,
    /// Liens : nœud qui émet, nœud qui reçoit.
    pub(super) links: HashMap<u32, (u32, u32)>,
    /// Clients de WirePlumber.
    pub(super) managers: Vec<u32>,
    /// Métadonnées « default », par sujet et par clé.
    pub(super) metadata: HashMap<(u32, String), String>,
}

/// Rôle d'un nœud dans le mélangeur.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Role {
    Output,
    Input,
    Playback,
    Capture,
}

/// Réglage de volume d'un nœud : par sa carte si elle a une route active, sinon sur le nœud.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Control {
    Route { device: u32, index: i32, port: i32 },
    Node,
}

impl Node {
    fn prop(&self, key: &str) -> Option<&str> {
        self.props.get(key).map(String::as_str)
    }

    fn flag(&self, key: &str) -> bool {
        self.prop(key).is_some_and(|value| value == "true" || value == "1")
    }

    pub(super) fn role(&self) -> Option<Role> {
        let role = match self.prop("media.class")? {
            "Audio/Sink" | "Audio/Duplex" => Role::Output,
            "Audio/Source" | "Audio/Source/Virtual" => Role::Input,
            "Stream/Output/Audio" => Role::Playback,
            "Stream/Input/Audio" => Role::Capture,
            _ => return None,
        };
        let hidden = match role {
            // Sortie factice que WirePlumber crée quand il n'y en a aucune vraie.
            Role::Output | Role::Input => self.prop("node.name") == Some("auto_null"),
            // Lecture des niveaux, la nôtre ou celle d'un autre mélangeur, et rouages du Bluetooth.
            Role::Playback | Role::Capture => self.flag("stream.monitor") || self.flag("bluez5.loopback"),
        };
        (!hidden).then_some(role)
    }

    fn card(&self) -> Option<u32> {
        self.prop("device.id")?.parse().ok()
    }

    fn port(&self) -> Option<i32> {
        self.prop("card.profile.device")?.parse().ok()
    }
}

impl World {
    pub(super) fn node(&self, serial: u64) -> Option<(u32, &Node)> {
        self.nodes.iter().find(|(_, node)| node.serial == serial).map(|(id, node)| (*id, node))
    }

    pub(super) fn device(&self, serial: u64) -> Option<(u32, &Device)> {
        self.devices.iter().find(|(_, device)| device.serial == serial).map(|(id, device)| (*id, device))
    }

    /// Route active qui sert un nœud, avec sa carte.
    pub(super) fn route(&self, node: &Node) -> Option<(u32, &Route)> {
        let (card, port) = (node.card()?, node.port()?);
        let output = node.role()? == Role::Output;
        let routes = &self.devices.get(&card)?.active_routes;
        routes.iter().find(|r| r.device == Some(port) && r.output == output).map(|route| (card, route))
    }

    pub(super) fn control(&self, node: &Node) -> Control {
        match self.route(node) {
            Some((device, Route { index, device: Some(port), levels: Some(levels), .. }))
                if !levels.volumes.is_empty() =>
            {
                Control::Route { device, index: *index, port: *port }
            }
            _ => Control::Node,
        }
    }

    /// Volumes d'un nœud, là où ils se règlent.
    pub(super) fn levels<'a>(&'a self, node: &'a Node) -> Option<&'a Levels> {
        match self.control(node) {
            Control::Route { .. } => self.route(node)?.1.levels.as_ref(),
            Control::Node => node.levels.as_ref(),
        }
    }

    /// Volumes sur l'échelle perçue, et côté de chaque canal.
    pub(super) fn channels(&self, node: &Node) -> Option<(Vec<f32>, Vec<Side>)> {
        let levels = self.levels(node)?;
        let volumes = levels.volumes.iter().map(|v| volume::from_linear(*v)).collect();
        let side = |rank| label::channel(&name_of(levels, rank)).1;
        Some((volumes, (0..levels.volumes.len()).map(side).collect()))
    }

    /// Noms courts des canaux d'un nœud.
    pub(super) fn channel_names(&self, node: &Node) -> Vec<String> {
        let names = |levels: &Levels| (0..levels.volumes.len()).map(|rank| name_of(levels, rank)).collect();
        self.levels(node).map(names).unwrap_or_default()
    }

    /// Ports qui peuvent servir ce nœud avec le profil actif de sa carte.
    pub(super) fn ports(&self, node: &Node) -> Vec<&Route> {
        let (Some(card), Some(port)) = (node.card().and_then(|id| self.devices.get(&id)), node.port()) else {
            return Vec::new();
        };
        let output = node.role() == Some(Role::Output);
        let fits = |route: &&Route| {
            route.output == output
                && route.devices.contains(&port)
                && (route.profiles.is_empty() || card.active.is_none_or(|p| route.profiles.contains(&p)))
        };
        card.routes.iter().filter(fits).collect()
    }

    fn sound(&self, node: &Node) -> Sound {
        let Some(levels) = self.levels(node) else { return Sound::default() };
        let (volumes, sides) = self.channels(node).unwrap_or_default();
        let channel = |(rank, volume): (usize, &f32)| {
            let name = name_of(levels, rank);
            Channel { label: label::channel(&name).0, name, volume: volume::percent(*volume) }
        };
        Sound {
            muted: levels.mute,
            volume: (!volumes.is_empty()).then(|| volume::percent(volume::overall(&volumes))),
            balance: volume::balance(&volumes, &sides),
            channels: volumes.iter().enumerate().map(channel).collect(),
        }
    }

    fn default_name(&self, output: bool) -> Option<String> {
        let key = if output { "default.audio.sink" } else { "default.audio.source" };
        let value = self.metadata.get(&(0, key.to_owned()))?;
        let value: serde_json::Value = serde_json::from_str(value).ok()?;
        Some(value.get("name")?.as_str()?.to_owned())
    }

    fn endpoint(&self, id: u32, node: &Node, output: bool) -> Endpoint {
        let route = self.route(node).map(|(_, route)| route);
        let name = node.prop("node.name").unwrap_or_default();
        let card = node.card().and_then(|id| self.devices.get(&id));
        // Un nœud ne répète pas toujours la nature de sa carte.
        let mut props = node.props.clone();
        for key in ["device.form-factor", "device.api", "device.bus"] {
            if let (false, Some(value)) = (props.contains_key(key), card.and_then(|c| c.props.get(key))) {
                props.insert(key.to_owned(), value.clone());
            }
        }
        let port = |r: &Route| Port {
            name: r.name.clone(),
            label: label::clean(if r.description.is_empty() { &r.name } else { &r.description }),
            active: route.is_some_and(|active| active.index == r.index),
            available: !r.unavailable,
        };
        Endpoint {
            id,
            serial: node.serial,
            name: name.to_owned(),
            label: label::endpoint(&node.props),
            kind: label::kind(&props, route.and_then(|r| r.port_type.as_deref()), !output),
            bluetooth: label::bluetooth(&props),
            default: self.default_name(output).is_some_and(|default| default == name),
            running: node.running,
            sound: self.sound(node),
            card: card.map(|card| card.serial),
            ports: self.ports(node).into_iter().map(port).collect(),
        }
    }

    /// Nœud relié à un flux, hors lecture des niveaux.
    pub(super) fn linked(&self, stream: u32, capture: bool) -> Option<&Node> {
        self.links
            .values()
            .filter_map(|(from, to)| match capture {
                true if *to == stream => Some(from),
                false if *from == stream => Some(to),
                _ => None,
            })
            .filter_map(|id| self.nodes.get(id))
            .find(|node| matches!(node.role(), Some(Role::Output | Role::Input)))
    }

    /// Périphérique imposé à un flux, par l'utilisateur ou par l'application.
    fn pinned(&self, id: u32, node: &Node) -> bool {
        let set = |key: &str| self.metadata.get(&(id, key.to_owned())).map(String::as_str);
        let wanted = set("target.object").or_else(|| set("target.node")).or(node.prop("target.object"));
        match wanted {
            None | Some("" | "-1") => false,
            // Une cible disparue ne retient plus rien : le flux suit alors le choix par défaut.
            Some(target) => self.nodes.iter().any(|(id, n)| {
                target == n.serial.to_string()
                    || target == id.to_string()
                    || n.prop("node.name") == Some(target)
            }),
        }
    }

    fn app(&self, id: u32, node: &Node, capture: bool) -> App {
        let label = label::app(&node.props);
        App {
            id,
            serial: node.serial,
            title: label::title(&node.props, &label),
            label,
            capture,
            running: node.running,
            sound: self.sound(node),
            device: self.linked(id, capture).map(|node| node.serial),
            follows_default: !self.pinned(id, node),
            movable: !node.flag("node.dont-move") && !node.flag("node.dont-reconnect"),
        }
    }

    fn describe(id: u32, device: &Device) -> Card {
        let active = device.active;
        let profiles = &device.profiles;
        // « a2dp-sink » double la variante au codec préféré, listée à côté (comme dans hdg-bluetooth).
        let doubled = |p: &Profile| {
            label::bluetooth(&device.props)
                && Some(p.index) != active
                && profiles.iter().any(|o| o.index != p.index && o.description == p.description)
        };
        let shown = profiles.iter().filter(|p| !doubled(p));
        Card {
            id,
            serial: device.serial,
            name: device.props.get("device.name").cloned().unwrap_or_default(),
            label: label::card(&device.props),
            kind: label::card_kind(&device.props),
            bluetooth: label::bluetooth(&device.props),
            profiles: shown
                .map(|p| model::Profile {
                    name: p.name.clone(),
                    label: label::profile(&p.name, &p.description),
                    active: Some(p.index) == active,
                    available: !p.unavailable,
                })
                .collect(),
        }
    }

    pub(super) fn snapshot(&self) -> Snapshot {
        let mut snapshot = Snapshot {
            wireplumber: !self.managers.is_empty(),
            pipewire: self.version.clone(),
            ..Snapshot::default()
        };
        for (id, node) in &self.nodes {
            match node.role() {
                Some(Role::Output) => snapshot.outputs.push(self.endpoint(*id, node, true)),
                Some(Role::Input) => snapshot.inputs.push(self.endpoint(*id, node, false)),
                Some(Role::Playback) => snapshot.apps.push(self.app(*id, node, false)),
                Some(Role::Capture) => snapshot.apps.push(self.app(*id, node, true)),
                None => {}
            }
        }
        for list in [&mut snapshot.outputs, &mut snapshot.inputs] {
            self.tell_apart(list);
            list.sort_by_cached_key(|e| (e.label.to_lowercase(), e.serial));
        }
        snapshot.apps.sort_by_cached_key(|a| (a.capture, a.label.to_lowercase(), a.serial));
        snapshot.cards = self.devices.iter().map(|(id, device)| Self::describe(*id, device)).collect();
        snapshot.cards.sort_by_cached_key(|c| (c.label.to_lowercase(), c.serial));
        snapshot
    }

    /// Le surnom de deux sorties d'une même carte est parfois le même : leur description les distingue.
    fn tell_apart(&self, list: &mut [Endpoint]) {
        let labels: Vec<_> = list.iter().map(|e| e.label.clone()).collect();
        for endpoint in list {
            if labels.iter().filter(|label| **label == endpoint.label).count() > 1
                && let Some(text) = self.nodes.get(&endpoint.id).and_then(|n| n.prop("node.description"))
            {
                endpoint.label = label::clean(text);
            }
        }
    }
}

fn name_of(levels: &Levels, rank: usize) -> String {
    match (levels.map.get(rank), levels.volumes.len()) {
        (Some(id), _) => channel_name(*id),
        // Sans plan de canaux, un ou deux canaux ne laissent pas de doute.
        (None, 1) => "MONO".to_owned(),
        (None, 2) => ["FL", "FR"][rank].to_owned(),
        (None, _) => format!("AUX{rank}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn props(pairs: &[(&str, &str)]) -> Props {
        pairs.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect()
    }

    fn levels(volumes: &[f32]) -> Levels {
        Levels { volumes: volumes.to_vec(), map: vec![3, 4], mute: false }
    }

    fn node(serial: u64, pairs: &[(&str, &str)], volumes: &[f32]) -> Node {
        Node { serial, props: props(pairs), running: false, levels: Some(levels(volumes)) }
    }

    /// Carte à deux ports, dont le casque est actif, et un lecteur qui joue dessus.
    fn sample() -> World {
        let route = |index, name: &str, active: bool| Route {
            index,
            output: true,
            name: name.to_owned(),
            port_type: Some(name.to_owned()),
            devices: vec![9],
            profiles: vec![1],
            device: active.then_some(9),
            levels: active.then(|| levels(&[0.125, 0.125])),
            ..Route::default()
        };
        let profile = |index, name: &str| Profile { index, name: name.to_owned(), ..Profile::default() };
        let device = Device {
            serial: 500,
            props: props(&[("device.name", "carte"), ("device.description", "Audio interne")]),
            profiles: vec![profile(0, "off"), profile(1, "stereo")],
            active: Some(1),
            routes: vec![route(0, "speaker", false), route(1, "headphones", false)],
            active_routes: vec![route(1, "headphones", true)],
        };
        let sink = [
            ("media.class", "Audio/Sink"),
            ("node.name", "interne"),
            ("device.id", "50"),
            ("card.profile.device", "9"),
        ];
        let player = [("media.class", "Stream/Output/Audio"), ("application.name", "mpv")];
        World {
            nodes: BTreeMap::from([
                (60, node(600, &sink, &[1.0, 1.0])),
                (61, node(601, &[("media.class", "Audio/Sink"), ("node.name", "usb")], &[0.064, 0.008])),
                (70, node(700, &player, &[1.0, 1.0])),
            ]),
            devices: BTreeMap::from([(50, device)]),
            links: HashMap::from([(80, (70, 60))]),
            managers: vec![33],
            metadata: HashMap::from([(
                (0, "default.audio.sink".to_owned()),
                r#"{"name":"interne"}"#.to_owned(),
            )]),
            ..World::default()
        }
    }

    #[test]
    fn the_volume_of_a_card_is_the_one_of_its_active_route() {
        let world = sample();
        let state = world.snapshot();
        let sink = state.default_output().expect("sortie par défaut");
        assert_eq!((sink.serial, sink.sound.volume), (600, Some(50)));
        assert_eq!(sink.kind, model::Kind::Headphones);
        let ports: Vec<_> = sink.ports.iter().map(|p| (p.name.as_str(), p.active)).collect();
        assert_eq!(ports, [("speaker", false), ("headphones", true)]);
        assert_eq!(world.control(&world.nodes[&60]), Control::Route { device: 50, index: 1, port: 9 });
        assert_eq!(world.control(&world.nodes[&61]), Control::Node);
    }

    #[test]
    fn the_balance_is_visible_in_the_state() {
        let state = sample().snapshot();
        let usb = &state.endpoint(601).expect("usb").sound;
        assert_eq!((usb.volume, usb.balance), (Some(40), Some(-50)));
        assert_eq!(usb.channels[1].label, "Avant droit");
    }

    #[test]
    fn an_app_follows_the_default_until_it_is_moved() {
        let mut world = sample();
        let app = |world: &World| world.snapshot().apps[0].clone();
        assert_eq!((app(&world).device, app(&world).follows_default), (Some(600), true));
        world.metadata.insert((70, "target.object".to_owned()), "601".to_owned());
        assert!(!app(&world).follows_default);
        world.nodes.remove(&61);
        assert!(app(&world).follows_default, "une cible débranchée ne retient plus le flux");
        world.metadata.insert((70, "target.object".to_owned()), "-1".to_owned());
        assert!(app(&world).follows_default);
    }

    #[test]
    fn meters_and_the_dummy_output_are_hidden() {
        let mut world = sample();
        let meter = [("media.class", "Stream/Input/Audio"), ("stream.monitor", "true")];
        world.nodes.insert(90, node(900, &meter, &[1.0]));
        world
            .nodes
            .insert(91, node(901, &[("media.class", "Audio/Sink"), ("node.name", "auto_null")], &[1.0]));
        let state = world.snapshot();
        assert_eq!((state.apps.len(), state.outputs.len()), (1, 2));
    }

    #[test]
    fn a_nickname_used_twice_gives_way_to_the_description() {
        let mut world = sample();
        for (id, text) in [(60, "HDMI 1"), (61, "HDMI 2")] {
            let node = world.nodes.get_mut(&id).expect("nœud");
            node.props.insert("node.nick".into(), "HDA".into());
            node.props.insert("node.description".into(), text.into());
        }
        let labels: Vec<_> = world.snapshot().outputs.into_iter().map(|o| o.label).collect();
        assert_eq!(labels, ["HDMI 1", "HDMI 2"]);
    }

    #[test]
    fn a_doubled_bluetooth_profile_is_listed_once() {
        let mut world = sample();
        let device = world.devices.get_mut(&50).expect("carte");
        device.props.insert("device.api".into(), "bluez5".into());
        let named = |index, name: &str| Profile {
            index,
            name: name.into(),
            description: "High Fidelity Playback (A2DP Sink, codec AAC)".into(),
            unavailable: false,
        };
        device.profiles = vec![named(1, "a2dp-sink"), named(8, "a2dp-sink-aac")];
        device.active = Some(8);
        let names: Vec<_> = world.snapshot().cards[0].profiles.iter().map(|p| p.name.clone()).collect();
        assert_eq!(names, ["a2dp-sink-aac"]);
    }
}
