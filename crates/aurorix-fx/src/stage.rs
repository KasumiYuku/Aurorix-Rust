use rand::{rngs::StdRng, Rng, SeedableRng};

pub const STEPS: usize = 15;

pub const OPEN_ZOOM: f64 = 0.26;

pub const OPEN_LEVEL: f64 = 0.24;

pub const OPEN_NOISE: f64 = 0.85;

pub const ZOOM_STEP: f64 = 1.15;

pub const LEVEL_STEP: f64 = 0.27;

pub const LEVEL_MAX: f64 = 0.78;

pub const NOISE_DECAY: f64 = 0.77;

pub const OP_JITTER: f64 = 0.04;

pub const OP_SEED: u64 = 0x5EED_2A17;

pub const ZOOM_QUOTA: usize = 9;

pub const CLEAR_QUOTA: usize = 2;

pub const NOISE_QUOTA: usize = 4;

pub(crate) const OP_ZOOM: &str = "zoom";

pub(crate) const OP_CLEAR: &str = "clear";

pub(crate) const OP_NOISE: &str = "noise";

pub const ZOOM_LABEL: &str = "视野扩大";

pub const CLEAR_LABEL: &str = "清晰度上升";

pub const NOISE_LABEL: &str = "干扰减弱";

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Curve {
    pub zoom_step: f64,
    pub noise_decay: f64,
}

impl Curve {
    pub const PHIGROS: Curve = Curve {
        zoom_step: ZOOM_STEP,
        noise_decay: NOISE_DECAY,
    };

    pub const ARCAEA: Curve = Curve {
        zoom_step: 1.09,
        noise_decay: 0.70,
    };
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stage {
    pub step: usize,
    pub zoom: f64,
    pub level: f64,
    pub noise: f64,
    pub label: &'static str,
}

impl Default for Stage {
    fn default() -> Self {
        Self {
            step: 1,
            zoom: 1.0,
            level: 1.0,
            noise: 0.0,
            label: "",
        }
    }
}

impl Stage {
    pub fn is_clean(&self) -> bool {
        self.zoom >= 1.0 && self.level >= 1.0 && self.noise <= 0.0
    }
}

pub fn op_plan(seed: u64) -> Vec<&'static str> {
    let mut rng = StdRng::seed_from_u64(seed ^ OP_SEED);
    let mut slots: Vec<(f64, &'static str)> = Vec::with_capacity(STEPS);
    for (op, quota) in [
        (OP_ZOOM, ZOOM_QUOTA),
        (OP_CLEAR, CLEAR_QUOTA),
        (OP_NOISE, NOISE_QUOTA),
    ] {
        for index in 0..quota {
            let mut position = (index as f64 + 0.5) / quota as f64;
            position += (rng.gen::<f64>() - 0.5) * 2.0 * OP_JITTER;
            slots.push((position, op));
        }
    }
    slots.sort_by(|left, right| {
        left.0
            .partial_cmp(&right.0)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    slots.into_iter().map(|(_, op)| op).collect()
}

pub fn stage(seed: u64, step: usize) -> Stage {
    stage_with(Curve::PHIGROS, seed, step)
}

pub fn stage_with(curve: Curve, seed: u64, step: usize) -> Stage {
    let plan = op_plan(seed);
    let last = step.clamp(1, STEPS + 1);
    let mut stage = Stage {
        step: 1,
        zoom: OPEN_ZOOM,
        level: OPEN_LEVEL,
        noise: OPEN_NOISE,
        label: "",
    };
    for op in plan.iter().take(last - 1) {
        match *op {
            OP_ZOOM => {
                stage.zoom = (stage.zoom * curve.zoom_step).min(1.0);
                stage.label = ZOOM_LABEL;
            }
            OP_CLEAR => {
                stage.level = (stage.level + LEVEL_STEP).min(LEVEL_MAX);
                stage.label = CLEAR_LABEL;
            }
            OP_NOISE => {
                stage.noise *= curve.noise_decay;
                stage.label = NOISE_LABEL;
            }
            _ => {}
        }
    }
    stage.step = last;
    stage
}

pub fn reveal(steps: usize) -> Stage {
    Stage {
        step: steps + 1,
        zoom: 1.0,
        level: 1.0,
        noise: 0.0,
        label: "",
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SEEDS: [u64; 4] = [20260117, 20251120, 7, 424242];

    #[test]
    fn plan_holds_the_original_quotas() {
        for seed in SEEDS {
            let plan = op_plan(seed);
            assert_eq!(plan.len(), STEPS);
            assert_eq!(plan.iter().filter(|op| **op == OP_ZOOM).count(), ZOOM_QUOTA);
            assert_eq!(plan.iter().filter(|op| **op == OP_CLEAR).count(), CLEAR_QUOTA);
            assert_eq!(plan.iter().filter(|op| **op == OP_NOISE).count(), NOISE_QUOTA);
            assert_eq!(STEPS, ZOOM_QUOTA + CLEAR_QUOTA + NOISE_QUOTA);
        }
    }

    #[test]
    fn opening_matches_the_original_numbers() {
        for seed in SEEDS {
            let opening = stage(seed, 1);
            assert!((opening.zoom - OPEN_ZOOM).abs() < f64::EPSILON);
            assert!((opening.level - OPEN_LEVEL).abs() < f64::EPSILON);
            assert!((opening.noise - OPEN_NOISE).abs() < f64::EPSILON);
            assert!(opening.label.is_empty());
        }
    }

    #[test]
    fn every_step_moves_and_never_returns() {
        for seed in SEEDS {
            let mut previous = stage(seed, 1);
            for step in 2..=STEPS + 1 {
                let next = stage(seed, step);
                assert!(next.zoom >= previous.zoom);
                assert!(next.level >= previous.level);
                assert!(next.noise <= previous.noise);
                assert!(!next.label.is_empty());
                let moved = (next.zoom - previous.zoom).abs() > f64::EPSILON
                    || (next.level - previous.level).abs() > f64::EPSILON
                    || (next.noise - previous.noise).abs() > f64::EPSILON;
                assert!(moved, "第 {step} 步没有推进");
                previous = next;
            }
        }
    }

    #[test]
    fn last_step_leaves_the_answer_unfinished() {
        for seed in SEEDS {
            let closing = stage(seed, STEPS + 1);
            assert!(closing.zoom < 1.0);
            assert!(closing.noise > 0.0);
            assert!(!closing.is_clean());
        }
    }

    #[test]
    fn reveal_hands_over_the_untouched_artwork() {
        let clean = reveal(STEPS);
        assert!(clean.is_clean());
        assert!((clean.level - 1.0).abs() < f64::EPSILON);
        assert!((clean.zoom - 1.0).abs() < f64::EPSILON);
        assert!((clean.noise).abs() < f64::EPSILON);
    }

    #[test]
    fn arcaea_curve_stays_narrower_than_the_phigros_one() {
        for seed in SEEDS {
            let arcaea = stage_with(Curve::ARCAEA, seed, STEPS + 1);
            let phigros = stage_with(Curve::PHIGROS, seed, STEPS + 1);
            assert!(arcaea.zoom < phigros.zoom, "{arcaea:?} {phigros:?}");
            assert!(arcaea.zoom < 0.62, "收局只露六成不到: {}", arcaea.zoom);
            assert!(arcaea.noise < phigros.noise);
            assert_eq!(stage(seed, 3), stage_with(Curve::PHIGROS, seed, 3));
        }
    }

    #[test]
    fn step_index_is_clamped() {
        assert_eq!(stage(99, 0).step, 1);
        assert_eq!(stage(99, 99).step, STEPS + 1);
    }
}
