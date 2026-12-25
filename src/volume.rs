//! Calculs sur les volumes, sans entrée-sortie.
//!
//! Les volumes sont ici sur l'échelle perçue, celle de `wpctl`, de pavucontrol et du shell : 1,0
//! vaut 100 %, et l'amplitude réelle en est le cube.

use std::time::Duration;

/// Au-delà, la saturation l'emporte sur le gain. Même limite que la popup de hdg-hyprland.
pub const MAX: f32 = 1.5;

/// Intervalle entre deux pas d'une hausse.
pub const STEP_EVERY: Duration = Duration::from_millis(20);

/// Hausse maximale par pas : de 0 à 100 % en une seconde.
const STEP: f32 = 0.02;

/// Écart toléré entre un volume envoyé et son écho, arrondi par certains pilotes.
const SLACK: f32 = 0.006;

/// Volume d'un canal inaudible (−180 dB), mais non nul : il garde le rapport entre les canaux d'une
/// balance quand le volume passe par zéro.
const FLOOR: f32 = 0.001;

/// Côté d'un canal, pour la balance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Center,
}

pub fn from_linear(value: f32) -> f32 {
    value.max(0.0).cbrt()
}

pub fn to_linear(value: f32) -> f32 {
    value.max(0.0).powi(3)
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub fn percent(value: f32) -> u32 {
    (value.max(0.0) * 100.0).round() as u32
}

/// Volume d'ensemble : celui du canal le plus fort.
pub fn overall(volumes: &[f32]) -> f32 {
    volumes.iter().copied().fold(0.0, f32::max)
}

/// Change le volume d'ensemble en gardant le rapport entre les canaux.
pub fn scaled(volumes: &[f32], target: f32) -> Vec<f32> {
    let target = target.clamp(0.0, MAX);
    let now = overall(volumes);
    if now <= 0.0 {
        return vec![target; volumes.len()];
    }
    let even = volumes.iter().all(|v| (v - now).abs() < 1e-4);
    let target = if even { target } else { target.max(FLOOR) };
    volumes.iter().map(|v| v / now * target).collect()
}

fn side(volumes: &[f32], sides: &[Side], wanted: Side) -> Option<f32> {
    let mut found = volumes.iter().zip(sides).filter(|(_, s)| **s == wanted).peekable();
    found.peek()?;
    Some(found.fold(0.0, |most, (v, _)| f32::max(most, *v)))
}

/// Balance, de −100 (gauche) à 100 (droite). Absente sans canal gauche et droit.
#[allow(clippy::cast_possible_truncation)]
pub fn balance(volumes: &[f32], sides: &[Side]) -> Option<i32> {
    let (left, right) = (side(volumes, sides, Side::Left)?, side(volumes, sides, Side::Right)?);
    let most = left.max(right);
    if most <= 0.0 {
        return Some(0);
    }
    Some(((right - left) / most * 100.0).round() as i32)
}

/// Applique une balance : le côté le plus fort garde son volume, l'autre baisse.
#[allow(clippy::cast_precision_loss)]
pub fn balanced(volumes: &[f32], sides: &[Side], balance: i32) -> Vec<f32> {
    let (Some(left), Some(right)) = (side(volumes, sides, Side::Left), side(volumes, sides, Side::Right))
    else {
        return volumes.to_vec();
    };
    let balance = balance.clamp(-100, 100) as f32 / 100.0;
    let most = left.max(right);
    let wanted = |s: Side| match s {
        Side::Left => (left, most * (1.0 - balance.max(0.0))),
        Side::Right => (right, most * (1.0 + balance.min(0.0))),
        Side::Center => (1.0, 1.0),
    };
    volumes
        .iter()
        .zip(sides)
        .map(|(volume, s)| {
            let (now, target) = wanted(*s);
            if now > 0.0 { volume / now * target } else { target }
        })
        .collect()
}

/// Passage progressif vers un volume. Une baisse est immédiate, une hausse est étalée : un clic au
/// bout du curseur ne projette jamais le son d'un coup.
#[derive(Clone, Debug, PartialEq)]
pub struct Ramp {
    /// Étendue des volumes envoyés, dont l'écho peut encore arriver.
    low: Vec<f32>,
    high: Vec<f32>,
    sent: Vec<f32>,
    target: Vec<f32>,
}

impl Ramp {
    /// `None` si le nombre de canaux a changé entre-temps.
    pub fn new(now: &[f32], target: Vec<f32>) -> Option<Self> {
        (now.len() == target.len() && !target.is_empty()).then(|| Self {
            low: now.to_vec(),
            high: now.to_vec(),
            sent: now.to_vec(),
            target,
        })
    }

    /// Change le but sans repartir de l'état observé, qui retarde sur les pas déjà envoyés.
    pub fn retarget(&mut self, target: Vec<f32>) -> bool {
        let same = target.len() == self.sent.len();
        if same {
            self.target = target;
        }
        same
    }

    /// Dernier volume demandé, et celui qui le sera à la fin.
    pub fn target(&self) -> &[f32] {
        &self.target
    }

    /// Volumes à envoyer maintenant.
    pub fn advance(&mut self) -> &[f32] {
        let rise = self.sent.iter().zip(&self.target).map(|(now, to)| to - now).fold(0.0, f32::max);
        let share = if rise > STEP { STEP / rise } else { 1.0 };
        for (now, to) in self.sent.iter_mut().zip(&self.target) {
            *now = if share < 1.0 && *to > *now { *now + (*to - *now) * share } else { *to };
        }
        for (rank, now) in self.sent.iter().enumerate() {
            self.low[rank] = self.low[rank].min(*now);
            self.high[rank] = self.high[rank].max(*now);
        }
        &self.sent
    }

    pub fn finished(&self) -> bool {
        self.sent == self.target
    }

    /// Faux si le volume observé ne vient pas de cette hausse : quelqu'un d'autre a pris la main
    /// (touche du clavier, autre application), et c'est lui qui a raison.
    pub fn explains(&self, seen: &[f32]) -> bool {
        seen.len() == self.sent.len()
            && seen
                .iter()
                .zip(self.low.iter().zip(&self.high))
                .all(|(seen, (low, high))| *seen >= low - SLACK && *seen <= high + SLACK)
    }

    /// Vrai si le volume observé est le dernier envoyé.
    pub fn echoes(&self, seen: &[f32]) -> bool {
        seen.len() == self.sent.len()
            && seen.iter().zip(&self.sent).all(|(seen, sent)| (seen - sent).abs() <= SLACK)
    }

    /// Vrai quand la fin de la hausse est revenue de PipeWire.
    pub fn confirmed(&self, seen: &[f32]) -> bool {
        self.finished() && self.echoes(seen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const STEREO: [Side; 2] = [Side::Left, Side::Right];

    fn near(a: &[f32], b: &[f32]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-4)
    }

    #[test]
    fn the_scale_is_the_one_of_wpctl() {
        assert!((to_linear(0.5) - 0.125).abs() < 1e-6);
        assert_eq!(percent(from_linear(0.064)), 40);
        assert_eq!(percent(from_linear(-1.0)), 0);
    }

    #[test]
    fn scaling_keeps_the_balance() {
        assert!(near(&scaled(&[0.8, 0.4], 0.4), &[0.4, 0.2]));
        assert!(near(&scaled(&[0.0, 0.0], 0.4), &[0.4, 0.4]));
        assert!(near(&scaled(&[0.5, 0.5], 9.0), &[MAX, MAX]));
    }

    #[test]
    fn the_balance_survives_a_volume_of_zero() {
        let silent = scaled(&[0.8, 0.4], 0.0);
        assert_eq!(percent(overall(&silent)), 0);
        assert!(near(&scaled(&silent, 0.8), &[0.8, 0.4]));
        assert_eq!(scaled(&[0.8, 0.8], 0.0), [0.0, 0.0]);
    }

    #[test]
    fn balance_lowers_one_side_only() {
        let right = balanced(&[0.6, 0.6], &STEREO, 50);
        assert!(near(&right, &[0.3, 0.6]));
        assert_eq!(balance(&right, &STEREO), Some(50));
        assert!(near(&balanced(&right, &STEREO, -100), &[0.6, 0.0]));
        assert!(near(&balanced(&[0.6, 0.0], &STEREO, 0), &[0.6, 0.6]));
        assert_eq!(balance(&[0.5], &[Side::Center]), None);
    }

    #[test]
    fn balance_leaves_the_center_alone() {
        let sides = [Side::Left, Side::Right, Side::Center, Side::Left, Side::Right];
        assert!(near(&balanced(&[0.8, 0.8, 0.5, 0.4, 0.4], &sides, 50), &[0.4, 0.8, 0.5, 0.2, 0.4]));
    }

    #[test]
    fn a_rise_is_gradual_and_a_fall_immediate() {
        let mut ramp = Ramp::new(&[0.2, 0.2], vec![0.9, 0.9]).expect("mêmes canaux");
        let mut last = 0.2;
        let mut steps = 0;
        while !ramp.finished() {
            let now = ramp.advance()[0];
            assert!(now - last <= STEP + 1e-5, "saut de {last} à {now}");
            last = now;
            steps += 1;
        }
        assert!((35..=36).contains(&steps), "{steps} pas"); // 70 points, 2 par pas
        let mut fall = Ramp::new(&[0.9, 0.9], vec![0.1, 0.1]).expect("mêmes canaux");
        assert_eq!(fall.advance(), [0.1, 0.1]);
        assert!(fall.finished());
    }

    #[test]
    fn a_ramp_yields_to_someone_else() {
        let mut ramp = Ramp::new(&[0.4], vec![0.9]).expect("mêmes canaux");
        for _ in 0..5 {
            ramp.advance();
        }
        assert!(ramp.explains(&[0.44]) && ramp.explains(&[0.5]));
        assert!(!ramp.explains(&[0.35]) && !ramp.explains(&[0.6]) && !ramp.explains(&[0.5, 0.5]));
    }

    #[test]
    fn late_echoes_of_a_drag_are_not_foreign() {
        let mut ramp = Ramp::new(&[0.9], vec![0.3]).expect("mêmes canaux");
        ramp.advance();
        assert!(ramp.retarget(vec![0.5]));
        ramp.advance();
        assert!(ramp.explains(&[0.6]) && !ramp.confirmed(&[0.3]));
        while !ramp.finished() {
            ramp.advance();
        }
        assert!(ramp.confirmed(&[0.5]));
    }

    #[test]
    fn a_new_target_continues_from_the_last_step() {
        let mut ramp = Ramp::new(&[0.0], vec![1.0]).expect("mêmes canaux");
        ramp.advance();
        assert!(ramp.retarget(vec![0.5]));
        assert!(ramp.advance()[0] <= 2.0 * STEP + 1e-5);
        assert!(!ramp.retarget(vec![0.5, 0.5]));
    }
}
