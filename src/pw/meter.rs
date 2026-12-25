//! Niveau sonore en direct d'un nœud.
//!
//! PipeWire calcule lui-même le maximum (`resample.peaks`) : seules quelques valeurs par seconde
//! arrivent ici, jamais le son.

use std::{cell::RefCell, rc::Rc, time::Duration};

use pipewire::{
    core::CoreRc,
    properties::properties,
    spa::{pod::Pod, utils::Direction},
    stream::{StreamFlags, StreamListener, StreamRc, StreamState},
};

use super::pod;

/// Mesures par seconde.
const RATE: u32 = 30;

/// Intervalle d'affichage.
pub const EVERY: Duration = Duration::from_millis(40);

#[derive(Debug, Default)]
struct Shared {
    peaks: Vec<f32>,
    failed: bool,
}

pub(super) struct Meter {
    // Avant le flux : l'écoute s'arrête d'abord.
    _listener: StreamListener<Rc<RefCell<Shared>>>,
    _stream: StreamRc,
    shared: Rc<RefCell<Shared>>,
    /// Canaux mesurés.
    pub(super) map: Vec<u32>,
}

impl Meter {
    /// `sink` : lit ce qui sort d'une sortie. `passive` : ne réveille pas le périphérique.
    pub(super) fn new(
        core: &CoreRc,
        serial: u64,
        map: Vec<u32>,
        sink: bool,
        passive: bool,
    ) -> Result<Self, pipewire::Error> {
        let mut props = properties! {
            "media.type" => "Audio",
            "media.category" => "Capture",
            "media.name" => "Niveau sonore",
            "node.name" => "hdg-audio-niveau",
            "target.object" => serial.to_string(),
            // Signale une simple mesure : ni bascule du casque en mode appel, ni ligne dans les mélangeurs.
            "stream.monitor" => "true",
            "resample.peaks" => "true",
            "node.latency" => format!("1/{RATE}"),
            // Sans sa cible, la mesure s'arrête : elle ne se rabat pas sur un autre périphérique.
            "node.dont-fallback" => "true",
            "state.restore-props" => "false",
            "state.restore-target" => "false",
        };
        if sink {
            props.insert("stream.capture.sink", "true");
        }
        if passive {
            props.insert("node.passive", "true");
        }
        let shared = Rc::new(RefCell::new(Shared { peaks: vec![0.0; map.len()], failed: false }));
        let stream = StreamRc::new(core.clone(), "hdg-audio", props)?;
        let listener = stream
            .add_local_listener_with_user_data(shared.clone())
            .state_changed(|_, shared, _, state| {
                if matches!(state, StreamState::Error(_) | StreamState::Unconnected) {
                    shared.borrow_mut().failed = true;
                }
            })
            .process(|stream, shared| {
                while let Some(mut buffer) = stream.dequeue_buffer() {
                    let Some(data) = buffer.datas_mut().first_mut() else { continue };
                    let (start, size) = (data.chunk().offset() as usize, data.chunk().size() as usize);
                    let Some(bytes) = data.data().and_then(|d| d.get(start..start + size)) else { continue };
                    collect(&mut shared.borrow_mut().peaks, bytes);
                }
            })
            .register()?;
        let format = pod::meter_format(RATE, &map);
        let mut params = [Pod::from_bytes(&format).ok_or(pipewire::Error::CreationFailed)?];
        stream.connect(
            Direction::Input,
            None,
            StreamFlags::AUTOCONNECT | StreamFlags::MAP_BUFFERS | StreamFlags::DONT_RECONNECT,
            &mut params,
        )?;
        Ok(Self { _listener: listener, _stream: stream, shared, map })
    }

    pub(super) fn failed(&self) -> bool {
        self.shared.borrow().failed
    }

    /// Maximum par canal depuis le dernier appel.
    pub(super) fn take(&self) -> Vec<f32> {
        let mut shared = self.shared.borrow_mut();
        let empty = vec![0.0; shared.peaks.len()];
        std::mem::replace(&mut shared.peaks, empty)
    }
}

/// Garde le maximum de chaque canal dans des échantillons entrelacés.
fn collect(peaks: &mut [f32], bytes: &[u8]) {
    if peaks.is_empty() {
        return;
    }
    let count = peaks.len();
    for (rank, sample) in bytes.as_chunks::<4>().0.iter().enumerate() {
        let value = f32::from_le_bytes(*sample).abs();
        if value.is_finite() {
            peaks[rank % count] = peaks[rank % count].max(value);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::collect;

    #[test]
    fn each_channel_keeps_its_own_peak() {
        let samples = [0.1_f32, -0.8, 0.3, 0.2, f32::NAN, 0.0];
        let bytes: Vec<u8> = samples.iter().flat_map(|s| s.to_le_bytes()).collect();
        let mut peaks = [0.0, 0.0];
        collect(&mut peaks, &bytes);
        assert_eq!(peaks, [0.3, 0.8]);
        collect(&mut [], &bytes);
    }
}
