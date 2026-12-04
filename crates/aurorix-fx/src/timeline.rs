use rand::{rngs::StdRng, Rng, SeedableRng};

pub const STEPS: usize = 15;

pub const ZOOM_FROM: f64 = 0.22;

pub const ZOOM_TO: f64 = 0.90;

pub const AMOUNT_FROM: f64 = 0.86;

pub const AMOUNT_TO: f64 = 0.06;

pub const HERO_HOLD: usize = 7;

pub const HERO_OFF: usize = 10;

pub const ACCENT_HOLD: usize = 8;

pub const ACCENT_OFF: usize = 15;

pub const TEXTURE_HOLD: usize = 10;

pub const TEXTURE_OFF: usize = 15;

pub const TEXTURE_FLOOR: f64 = 0.08;

pub const ACCENT_FLOOR: f64 = 0.0;

pub const HERO_FLOOR: f64 = 0.0;

pub const TIMELINE_SALT: u64 = 0x7E11_3C05_5EED_9A41;

pub const JITTER_LOW: f64 = 0.72;

pub const JITTER_SPAN: f64 = 0.56;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Fog,
    Break,
    Detail,
}

impl Phase {
    pub fn of(step: usize) -> Phase {
        match step {
            0..=5 => Phase::Fog,
            6..=10 => Phase::Break,
            _ => Phase::Detail,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Phase::Fog => "迷雾",
            Phase::Break => "破壳",
            Phase::Detail => "细究",
        }
    }

    fn rate(self) -> f64 {
        match self {
            Phase::Fog => 0.85,
            Phase::Break => 2.10,
            Phase::Detail => 1.25,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stage {
    pub step: usize,
    pub phase: Phase,
    pub zoom: f64,
    pub amount: f64,
    pub hero: f64,
    pub accent: f64,
    pub texture: f64,
}

impl Default for Stage {
    fn default() -> Self {
        Self {
            step: 1,
            phase: Phase::Fog,
            zoom: ZOOM_FROM,
            amount: AMOUNT_FROM,
            hero: 1.0,
            accent: 1.0,
            texture: 1.0,
        }
    }
}

impl Stage {
    pub fn is_clean(&self) -> bool {
        self.zoom >= 1.0
            && self.amount <= 0.0
            && self.hero <= 0.0
            && self.accent <= 0.0
            && self.texture <= 0.0
    }

    pub fn blur_radius(&self) -> usize {
        blur_radius_for(self.amount)
    }

    pub fn block_ratio(&self) -> f64 {
        16.0 * self.amount
    }
}

pub fn blur_radius_for(amount: f64) -> usize {
    let radius = (12.0 * amount + 0.5) as usize;
    if radius < 2 {
        0
    } else {
        radius
    }
}

fn weights(rng: &mut StdRng, shape: &[f64; STEPS]) -> [f64; STEPS] {
    let mut out = [0.0; STEPS];
    for step in 0..STEPS {
        out[step] = shape[step] * (JITTER_LOW + JITTER_SPAN * rng.gen::<f64>());
    }
    out
}

fn ramp(rng: &mut StdRng, from: f64, to: f64, shape: &[f64; STEPS]) -> [f64; STEPS] {
    let weights = weights(rng, shape);
    let total: f64 = weights.iter().sum();
    let mut out = [from; STEPS];
    if total <= 0.0 {
        out[STEPS - 1] = to;
        return out;
    }
    let mut cumulative = 0.0;
    for step in 0..STEPS {
        cumulative += weights[step];
        out[step] = from + (to - from) * (cumulative / total);
    }
    out[STEPS - 1] = to;
    out
}

fn hold_drop(
    rng: &mut StdRng,
    from: f64,
    hold: usize,
    off: usize,
    floor: f64,
) -> [f64; STEPS] {
    let mut out = [floor; STEPS];
    for step in 0..STEPS.min(hold) {
        out[step] = from;
    }
    let span = off.saturating_sub(hold);
    if span > 0 {
        let mut tails = [0.0; STEPS];
        for step in hold..off.min(STEPS) {
            tails[step] = JITTER_LOW + JITTER_SPAN * rng.gen::<f64>();
        }
        let total: f64 = tails.iter().sum();
        let mut cumulative = 0.0;
        for step in hold..off.min(STEPS) {
            cumulative += tails[step];
            out[step] = from + (floor - from) * (cumulative / total);
        }
    }
    out
}

fn shape() -> [f64; STEPS] {
    let mut out = [0.0; STEPS];
    for step in 0..STEPS {
        out[step] = Phase::of(step + 1).rate();
    }
    out
}

pub fn timeline(seed: u64) -> [Stage; STEPS] {
    let mut rng = StdRng::seed_from_u64(seed ^ TIMELINE_SALT);
    let shape = shape();
    let zoom = ramp(&mut rng, ZOOM_FROM, ZOOM_TO, &shape);
    let amount = ramp(&mut rng, AMOUNT_FROM, AMOUNT_TO, &shape);
    let hero = hold_drop(&mut rng, 1.0, HERO_HOLD, HERO_OFF, HERO_FLOOR);
    let accent = hold_drop(&mut rng, 1.0, ACCENT_HOLD, ACCENT_OFF, ACCENT_FLOOR);
    let texture = hold_drop(&mut rng, 1.0, TEXTURE_HOLD, TEXTURE_OFF, TEXTURE_FLOOR);
    let mut out = [Stage {
        step: 1,
        phase: Phase::Fog,
        zoom: ZOOM_FROM,
        amount: AMOUNT_FROM,
        hero: 1.0,
        accent: 1.0,
        texture: 1.0,
    }; STEPS];
    for step in 0..STEPS {
        out[step] = Stage {
            step: step + 1,
            phase: Phase::of(step + 1),
            zoom: zoom[step],
            amount: amount[step],
            hero: hero[step],
            accent: accent[step],
            texture: texture[step],
        };
    }
    out
}

pub fn stage(seed: u64, step: usize) -> Stage {
    let table = timeline(seed);
    let index = step.clamp(1, STEPS) - 1;
    table[index]
}

pub fn reveal(step: usize) -> Stage {
    Stage {
        step,
        phase: Phase::Detail,
        zoom: 1.0,
        amount: 0.0,
        hero: 0.0,
        accent: 0.0,
        texture: 0.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn monotone(seed: u64) {
        let table = timeline(seed);
        for pair in table.windows(2) {
            let (left, right) = (pair[0], pair[1]);
            assert!(right.zoom >= left.zoom, "{} zoom", seed);
            assert!(right.amount <= left.amount, "{} amount", seed);
            assert!(right.hero <= left.hero, "{} hero", seed);
            assert!(right.accent <= left.accent, "{} accent", seed);
            assert!(right.texture <= left.texture, "{} texture", seed);
        }
    }

    #[test]
    fn timeline_is_monotone_for_every_seed() {
        for seed in 0..2000_u64 {
            monotone(seed);
        }
    }

    #[test]
    fn timeline_opens_foggy_and_closes_readable() {
        for seed in 0..2000_u64 {
            let first = stage(seed, 1);
            assert!(first.zoom <= 0.30, "{}", first.zoom);
            assert!(first.amount >= 0.75, "{}", first.amount);
            assert_eq!(first.hero, 1.0);
            let last = stage(seed, STEPS);
            assert!((0.86..=0.92).contains(&last.zoom), "{}", last.zoom);
            assert!((0.05..=0.08).contains(&last.amount), "{}", last.amount);
            assert_eq!(last.hero, 0.0);
            assert_eq!(last.accent, 0.0);
            assert!((0.0..=0.10).contains(&last.texture), "{}", last.texture);
            assert!(!last.is_clean());
        }
    }

    #[test]
    fn opening_reveals_only_a_local_slice() {
        for seed in 0..2000_u64 {
            let first = stage(seed, 1);
            let area = first.zoom * first.zoom;
            assert!(area <= 0.07, "{}", area);
        }
    }

    #[test]
    fn reveal_is_the_only_clean_frame() {
        for seed in 0..2000_u64 {
            for step in 1..=STEPS {
                assert!(!stage(seed, step).is_clean(), "{} {}", seed, step);
            }
        }
        assert!(reveal(STEPS).is_clean());
    }

    #[test]
    fn hero_shells_at_the_end_of_the_break_phase() {
        for seed in 0..2000_u64 {
            for step in 1..=HERO_HOLD {
                assert!(stage(seed, step).hero > 0.0);
            }
            for step in HERO_OFF..=STEPS {
                assert_eq!(stage(seed, step).hero, 0.0, "{} {}", seed, step);
            }
        }
    }

    #[test]
    fn rate_peaks_during_the_break_phase() {
        for seed in 0..2000_u64 {
            let table = timeline(seed);
            let fog = table[4].amount - table[3].amount;
            let peak = table[6].amount - table[5].amount;
            assert!(peak.abs() > fog.abs(), "{}", seed);
        }
    }

    #[test]
    fn timeline_is_deterministic() {
        for seed in [0_u64, 3, 99, 4_242_424, u64::MAX] {
            assert_eq!(timeline(seed), timeline(seed));
        }
    }

    #[test]
    fn timeline_is_diverse() {
        let mut distinct = std::collections::BTreeSet::new();
        for seed in 0..2000_u64 {
            let table = timeline(seed);
            let key: Vec<i64> = table
                .iter()
                .map(|stage| (stage.amount * 10_000.0) as i64)
                .collect();
            distinct.insert(format!("{key:?}"));
        }
        assert!(distinct.len() >= 1500, "{}", distinct.len());
    }

    #[test]
    fn clean_stage_disables_every_layer() {
        let stage = reveal(9);
        assert!(stage.is_clean());
        assert_eq!(stage.blur_radius(), 0);
        assert_eq!(stage.block_ratio(), 0.0);
    }
}
