//! Lecture et écriture des paramètres de PipeWire (« pods »).

use std::io::Cursor;

use pipewire::spa::{
    pod::{Object, Property, PropertyFlags, Value, ValueArray, serialize::PodSerializer},
    sys,
};

/// Canaux connus, par identifiant croissant à partir de 2.
const CHANNELS: [&str; 36] = [
    "MONO", "FL", "FR", "FC", "LFE", "SL", "SR", "FLC", "FRC", "RC", "RL", "RR", "TC", "TFL", "TFC", "TFR",
    "TRL", "TRC", "TRR", "RLC", "RRC", "FLW", "FRW", "LFE2", "FLH", "FCH", "FRH", "TFLC", "TFRC", "TSL",
    "TSR", "LLFE", "RLFE", "BC", "BLC", "BRC",
];

pub(super) fn channel_name(id: u32) -> String {
    let known = (id as usize).checked_sub(2).and_then(|rank| CHANNELS.get(rank));
    match id.checked_sub(sys::SPA_AUDIO_CHANNEL_START_Aux) {
        Some(rank) if rank < 4096 => format!("AUX{rank}"),
        _ => known.map_or_else(|| format!("CH{id}"), |name| (*name).to_owned()),
    }
}

/// Volume et silence d'un nœud, ou d'une route de carte. Valeurs linéaires.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Levels {
    pub(super) volumes: Vec<f32>,
    pub(super) map: Vec<u32>,
    pub(super) mute: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Profile {
    pub(super) index: i32,
    pub(super) name: String,
    pub(super) description: String,
    pub(super) unavailable: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Route {
    pub(super) index: i32,
    pub(super) output: bool,
    pub(super) name: String,
    pub(super) description: String,
    pub(super) unavailable: bool,
    /// `port.type` : speaker, headphones, hdmi, mic…
    pub(super) port_type: Option<String>,
    /// Périphérique de la carte servi par une route active.
    pub(super) device: Option<i32>,
    pub(super) devices: Vec<i32>,
    pub(super) profiles: Vec<i32>,
    pub(super) levels: Option<Levels>,
}

struct Fields(Vec<Property>);

impl Fields {
    fn of(value: Value) -> Option<Self> {
        match value {
            Value::Object(object) => Some(Self(object.properties)),
            _ => None,
        }
    }

    fn take(&mut self, key: u32) -> Option<Value> {
        let rank = self.0.iter().position(|property| property.key == key)?;
        Some(self.0.swap_remove(rank).value)
    }

    fn int(&mut self, key: u32) -> Option<i32> {
        match self.take(key)? {
            Value::Int(value) => Some(value),
            _ => None,
        }
    }

    fn id(&mut self, key: u32) -> Option<u32> {
        match self.take(key)? {
            Value::Id(value) => Some(value.0),
            _ => None,
        }
    }

    fn text(&mut self, key: u32) -> String {
        match self.take(key) {
            Some(Value::String(value)) => value,
            _ => String::new(),
        }
    }

    fn ints(&mut self, key: u32) -> Vec<i32> {
        match self.take(key) {
            Some(Value::ValueArray(ValueArray::Int(values))) => values,
            _ => Vec::new(),
        }
    }
}

pub(super) fn levels(value: Value) -> Option<Levels> {
    let mut fields = Fields::of(value)?;
    let mut levels = Levels::default();
    if let Some(Value::ValueArray(ValueArray::Float(volumes))) = fields.take(sys::SPA_PROP_channelVolumes) {
        // Une valeur aberrante d'un pilote ne doit pas se propager aux calculs.
        levels.volumes = volumes.into_iter().map(|v| if v.is_finite() { v.max(0.0) } else { 0.0 }).collect();
    }
    if let Some(Value::ValueArray(ValueArray::Id(map))) = fields.take(sys::SPA_PROP_channelMap) {
        levels.map = map.into_iter().map(|id| id.0).collect();
    }
    // Un nœud neuf annonce parfois un volume stéréo pour six canaux : PipeWire applique alors la moyenne.
    #[allow(clippy::cast_precision_loss)]
    if !levels.volumes.is_empty() && !levels.map.is_empty() && levels.volumes.len() != levels.map.len() {
        let average = levels.volumes.iter().sum::<f32>() / levels.volumes.len() as f32;
        levels.volumes = vec![average; levels.map.len()];
    }
    let mute = fields.take(sys::SPA_PROP_mute);
    levels.mute = mute == Some(Value::Bool(true));
    (mute.is_some() || !levels.volumes.is_empty()).then_some(levels)
}

pub(super) fn profile(value: Value) -> Option<Profile> {
    let mut fields = Fields::of(value)?;
    Some(Profile {
        index: fields.int(sys::SPA_PARAM_PROFILE_index)?,
        name: fields.text(sys::SPA_PARAM_PROFILE_name),
        description: fields.text(sys::SPA_PARAM_PROFILE_description),
        unavailable: fields.id(sys::SPA_PARAM_PROFILE_available) == Some(sys::SPA_PARAM_AVAILABILITY_no),
    })
}

pub(super) fn route(value: Value) -> Option<Route> {
    let mut fields = Fields::of(value)?;
    Some(Route {
        index: fields.int(sys::SPA_PARAM_ROUTE_index)?,
        output: fields.id(sys::SPA_PARAM_ROUTE_direction) == Some(sys::SPA_DIRECTION_OUTPUT),
        name: fields.text(sys::SPA_PARAM_ROUTE_name),
        description: fields.text(sys::SPA_PARAM_ROUTE_description),
        unavailable: fields.id(sys::SPA_PARAM_ROUTE_available) == Some(sys::SPA_PARAM_AVAILABILITY_no),
        port_type: fields.take(sys::SPA_PARAM_ROUTE_info).and_then(port_type),
        device: fields.int(sys::SPA_PARAM_ROUTE_device),
        devices: fields.ints(sys::SPA_PARAM_ROUTE_devices),
        profiles: fields.ints(sys::SPA_PARAM_ROUTE_profiles),
        levels: fields.take(sys::SPA_PARAM_ROUTE_props).and_then(levels),
    })
}

/// Les informations d'une route sont une suite « nombre, clé, valeur, clé, valeur… ».
fn port_type(info: Value) -> Option<String> {
    let Value::Struct(items) = info else { return None };
    let texts: Vec<_> = items
        .into_iter()
        .filter_map(|item| match item {
            Value::String(text) => Some(text),
            _ => None,
        })
        .collect();
    let pair = texts.as_chunks::<2>().0.iter().find(|pair| pair[0] == "port.type")?;
    Some(pair[1].clone())
}

fn object(kind: u32, id: u32, properties: Vec<(u32, Value)>) -> Object {
    let property = |(key, value)| Property { key, flags: PropertyFlags::empty(), value };
    Object { type_: kind, id, properties: properties.into_iter().map(property).collect() }
}

/// Octets d'un objet, à lire avec `Pod::from_bytes`.
fn bytes(object: Object) -> Vec<u8> {
    PodSerializer::serialize(Cursor::new(Vec::new()), &Value::Object(object))
        .map(|(cursor, _)| cursor.into_inner())
        .expect("l'écriture en mémoire n'échoue pas")
}

/// Changement de volume ou de silence.
#[derive(Clone, Debug)]
pub(super) enum Change {
    Volumes(Vec<f32>),
    Mute(bool),
}

fn change(id: u32, change: &Change) -> Object {
    let property = match change {
        Change::Volumes(v) => (sys::SPA_PROP_channelVolumes, Value::ValueArray(ValueArray::Float(v.clone()))),
        Change::Mute(mute) => (sys::SPA_PROP_mute, Value::Bool(*mute)),
    };
    object(sys::SPA_TYPE_OBJECT_Props, id, vec![property])
}

pub(super) fn node_props(value: &Change) -> Vec<u8> {
    bytes(change(sys::SPA_PARAM_Props, value))
}

/// Choisit une route et, avec `value`, change son volume. `save` demande à WirePlumber de retenir ce
/// choix : c'est ce que font `wpctl` et pavucontrol.
pub(super) fn set_route(index: i32, device: i32, value: Option<&Change>) -> Vec<u8> {
    let mut properties = vec![
        (sys::SPA_PARAM_ROUTE_index, Value::Int(index)),
        (sys::SPA_PARAM_ROUTE_device, Value::Int(device)),
    ];
    if let Some(value) = value {
        properties.push((sys::SPA_PARAM_ROUTE_props, Value::Object(change(sys::SPA_PARAM_Route, value))));
    }
    properties.push((sys::SPA_PARAM_ROUTE_save, Value::Bool(true)));
    bytes(object(sys::SPA_TYPE_OBJECT_ParamRoute, sys::SPA_PARAM_Route, properties))
}

pub(super) fn set_profile(index: i32) -> Vec<u8> {
    let properties = vec![
        (sys::SPA_PARAM_PROFILE_index, Value::Int(index)),
        (sys::SPA_PARAM_PROFILE_save, Value::Bool(true)),
    ];
    bytes(object(sys::SPA_TYPE_OBJECT_ParamProfile, sys::SPA_PARAM_Profile, properties))
}

/// Format demandé pour lire un niveau : une valeur par canal, `rate` fois par seconde.
pub(super) fn meter_format(rate: u32, map: &[u32]) -> Vec<u8> {
    use pipewire::spa::param::audio::{AudioFormat, AudioInfoRaw, MAX_CHANNELS};
    let mut info = AudioInfoRaw::new();
    info.set_format(AudioFormat::F32LE);
    info.set_rate(rate);
    let count = map.len().min(MAX_CHANNELS);
    info.set_channels(u32::try_from(count).unwrap_or(2));
    let mut position = [0; MAX_CHANNELS];
    position[..count].copy_from_slice(&map[..count]);
    info.set_position(position);
    bytes(Object {
        type_: sys::SPA_TYPE_OBJECT_Format,
        id: sys::SPA_PARAM_EnumFormat,
        properties: info.into(),
    })
}

#[cfg(test)]
pub(super) mod tests {
    use pipewire::spa::{pod::deserialize::PodDeserializer, utils::Id};

    use super::*;

    pub(crate) fn parse(bytes: &[u8]) -> Value {
        PodDeserializer::deserialize_any_from(bytes).expect("pod valide").1
    }

    #[test]
    fn channel_names_match_pipewire() {
        assert_eq!(channel_name(sys::SPA_AUDIO_CHANNEL_FL), "FL");
        assert_eq!(channel_name(sys::SPA_AUDIO_CHANNEL_RR), "RR");
        assert_eq!(channel_name(sys::SPA_AUDIO_CHANNEL_TSR), "TSR");
        assert_eq!(channel_name(sys::SPA_AUDIO_CHANNEL_BRC), "BRC");
        assert_eq!(channel_name(sys::SPA_AUDIO_CHANNEL_AUX3), "AUX3");
        assert_eq!(channel_name(1), "CH1");
    }

    #[test]
    fn a_route_is_written_with_its_volume_and_saved() {
        let change = Change::Volumes(vec![0.125, 0.064]);
        let mut fields = Fields::of(parse(&set_route(3, 7, Some(&change)))).expect("objet");
        assert_eq!(fields.take(sys::SPA_PARAM_ROUTE_save), Some(Value::Bool(true)));
        assert_eq!(fields.int(sys::SPA_PARAM_ROUTE_device), Some(7));
        let props = fields.take(sys::SPA_PARAM_ROUTE_props).and_then(levels).expect("volumes");
        assert_eq!(props.volumes, [0.125, 0.064]);
    }

    #[test]
    fn a_port_change_leaves_the_volume_to_wireplumber() {
        let mut fields = Fields::of(parse(&set_route(3, 7, None))).expect("objet");
        assert_eq!(fields.take(sys::SPA_PARAM_ROUTE_props), None);
    }

    #[test]
    fn absurd_volumes_are_neutralised() {
        let read = levels(parse(&node_props(&Change::Volumes(vec![f32::NAN, -1.0, 0.5])))).expect("volumes");
        assert_eq!(read.volumes, [0.0, 0.0, 0.5]);
    }

    #[test]
    fn a_volume_for_other_channels_is_averaged_like_pipewire_does() {
        let map = Value::ValueArray(ValueArray::Id([3, 4, 5].map(Id).to_vec()));
        let volumes = Value::ValueArray(ValueArray::Float(vec![0.2, 0.4]));
        let props = vec![(sys::SPA_PROP_channelVolumes, volumes), (sys::SPA_PROP_channelMap, map)];
        let read = levels(Value::Object(object(sys::SPA_TYPE_OBJECT_Props, 0, props))).expect("volumes");
        assert_eq!(read.volumes.len(), 3);
        assert!(read.volumes.iter().all(|v| (v - 0.3).abs() < 1e-6));
    }

    #[test]
    fn the_port_type_is_read_from_the_route_information() {
        let text = |t: &str| Value::String(t.to_owned());
        let info = Value::Struct(vec![Value::Int(2), text("a"), text("b"), text("port.type"), text("hdmi")]);
        assert_eq!(port_type(info).as_deref(), Some("hdmi"));
    }

    #[test]
    fn foreign_values_are_ignored() {
        assert_eq!(profile(Value::Int(3)), None);
        assert_eq!(route(Value::Object(object(sys::SPA_TYPE_OBJECT_ParamRoute, 0, vec![]))), None);
    }
}
