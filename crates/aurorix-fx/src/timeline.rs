use rand::{rngs::StdRng, Rng, SeedableRng};

pub const STEPS: usize = 15;

pub const ZOOM_FROM: f64 = 0.38;

pub const ZOOM_TO: f64 = 0.90;

pub const AMOUNT_FROM: f64 = 0.48;

pub const AMOUNT_TO: f64 = 0.06;

pub const HERO_FROM: f64 = 0.80;

pub const HERO_LAST: usize = 11;

pub const ACCENT_FROM: f64 = 0.70;

pub const ACCENT_LAST: usize = 13;

pub const TEXTURE_FROM: f64 = 0.65;

pub const TEXTURE_TO: f64 = 0.06;

pub const TIMELINE_SALT: u64 = 0x7E11_3C05_5EED_9A41;

pub const JITTER_LOW: f64 = 0.94;

pub const JITTER_SPAN: f64 = 0.12;

pub const EASE_LINEAR: f64 = 0.80;

pub const EASE_SMOOTH: f64 = 0.20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Phase {
    Start,
    Brighten,
    Clear,
}

impl Phase {
    pub fn of(step: usize) -> Phase {
        match step {
            0..=5 => Phase::Start,
            6..=10 => Phase::Brighten,
            _ => Phase::Clear,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Phase::Start => "初始",
            Phase::Brighten => "渐明",
            Phase::Clear => "清晰",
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
            phase: Phase::Start,
            zoom: ZOOM_FROM,
            amount: AMOUNT_FROM,
            hero: HERO_FROM,
            accent: ACCENT_FROM,
            texture: TEXTURE_FROM,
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

fn ease(progress: f64) -> f64 {
    EASE_LINEAR * progress + EASE_SMOOTH * progress * progress * (3.0 - 2.0 * progress)
}

fn ramp_shape(count: usize) -> [f64; STEPS] {
    let mut out = [0.0; STEPS];
    if count < 2 {
        return out;
    }
    let span = (count - 1) as f64;
    let mut previous = 0.0;
    for (index, slot) in out.iter_mut().enumerate().take(count) {
        let progress = ease(index as f64 / span);
        *slot = progress - previous;
        previous = progress;
    }
    out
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
    let mut out = [to; STEPS];
    if total <= 0.0 {
        return out;
    }
    let mut cumulative = 0.0;
    for step in 0..STEPS {
        cumulative += weights[step];
        out[step] = from + (to - from) * (cumulative / total).min(1.0);
    }
    out[STEPS - 1] = to;
    out
}

pub fn timeline(seed: u64) -> [Stage; STEPS] {
    let mut rng = StdRng::seed_from_u64(seed ^ TIMELINE_SALT);
    let zoom = ramp(&mut rng, ZOOM_FROM, ZOOM_TO, &ramp_shape(STEPS));
    let amount = ramp(&mut rng, AMOUNT_FROM, AMOUNT_TO, &ramp_shape(STEPS));
    let hero = ramp(&mut rng, HERO_FROM, 0.0, &ramp_shape(HERO_LAST));
    let accent = ramp(&mut rng, ACCENT_FROM, 0.0, &ramp_shape(ACCENT_LAST));
    let texture = ramp(&mut rng, TEXTURE_FROM, TEXTURE_TO, &ramp_shape(STEPS));
    let mut out = [Stage::default(); STEPS];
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
        phase: Phase::Clear,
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
            assert!(right.zoom > left.zoom, "{} zoom", seed);
            assert!(right.amount < left.amount, "{} amount", seed);
            assert!(right.hero <= left.hero, "{} hero", seed);
            assert!(right.accent <= left.accent, "{} accent", seed);
            assert!(right.texture < left.texture, "{} texture", seed);
        }
    }

    #[test]
    fn timeline_is_monotone_for_every_seed() {
        for seed in 0..2000_u64 {
            monotone(seed);
        }
    }

    #[test]
    fn timeline_opens_moderate_and_closes_readable() {
        for seed in 0..2000_u64 {
            let first = stage(seed, 1);
            assert!((0.36..=0.40).contains(&first.zoom), "{}", first.zoom);
            assert!((0.45..=0.50).contains(&first.amount), "{}", first.amount);
            assert!((HERO_FROM - 1e-9..=HERO_FROM + 1e-9).contains(&first.hero));
            assert!((ACCENT_FROM - 1e-9..=ACCENT_FROM + 1e-9).contains(&first.accent));
            assert!((TEXTURE_FROM - 1e-9..=TEXTURE_FROM + 1e-9).contains(&first.texture));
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
            assert!((0.13..=0.17).contains(&area), "{}", area);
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
    fn layers_retreat_in_staggered_order_without_plateaus() {
        for seed in 0..2000_u64 {
            let table = timeline(seed);
            for step in 1..HERO_LAST {
                assert!(
                    table[step].hero < table[step - 1].hero,
                    "{} hero plateau at {}",
                    seed,
                    step
                );
            }
            for step in HERO_LAST..STEPS {
                assert_eq!(table[step].hero, 0.0, "{} {}", seed, step);
            }
            for step in 1..ACCENT_LAST {
                assert!(
                    table[step].accent < table[step - 1].accent,
                    "{} accent plateau at {}",
                    seed,
                    step
                );
            }
            for step in ACCENT_LAST..STEPS {
                assert_eq!(table[step].accent, 0.0, "{} {}", seed, step);
            }
            assert_eq!(table[HERO_LAST - 1].hero, 0.0);
            assert_eq!(table[ACCENT_LAST - 1].accent, 0.0);
        }
    }

    #[test]
    fn every_step_gains_about_the_same_amount() {
        for seed in 0..2000_u64 {
            let table = timeline(seed);
            let mut zoom_steps: Vec<f64> = Vec::new();
            let mut amount_steps: Vec<f64> = Vec::new();
            for pair in table.windows(2) {
                zoom_steps.push(pair[1].zoom - pair[0].zoom);
                amount_steps.push(pair[0].amount - pair[1].amount);
            }
            for steps in [&zoom_steps, &amount_steps] {
                let low = steps.iter().cloned().fold(f64::MAX, f64::min);
                let high = steps.iter().cloned().fold(0.0, f64::max);
                assert!(low > 0.0, "{} 有平台期", seed);
                assert!(high / low <= 1.7, "{} 步长相差 {} 倍", seed, high / low);
            }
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
    fn phase_labels_are_plain_words() {
        assert_eq!(Phase::of(1).label(), "初始");
        assert_eq!(Phase::of(6).label(), "渐明");
        assert_eq!(Phase::of(11).label(), "清晰");
        assert_eq!(Phase::of(STEPS).label(), "清晰");
    }

    #[test]
    fn clean_stage_disables_every_layer() {
        let stage = reveal(9);
        assert!(stage.is_clean());
        assert_eq!(stage.blur_radius(), 0);
        assert_eq!(stage.block_ratio(), 0.0);
    }
}

