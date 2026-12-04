use rand::{rngs::StdRng, Rng, SeedableRng};

pub(crate) const VARIANT_GLITCH: &str = "glitch";

pub(crate) const VARIANT_WARP: &str = "warp";

pub(crate) const VARIANT_COLOR: &str = "color";

pub(crate) const VARIANT_POLAR: &str = "polar";

pub(crate) const VARIANT_OUTLINE: &str = "outline";

pub(crate) const VARIANT_HUE: &str = "hue";

pub(crate) const VARIANT_CHART: &str = "chart";

pub const VARIANT_SALT: u64 = 0x5EED_2A17_0BAD_F00D;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Variant {
    Glitch,
    Warp,
    Color,
    Polar,
    Outline,
    Hue,
    Chart,
}

pub const VARIANTS: [Variant; 6] = [
    Variant::Glitch,
    Variant::Warp,
    Variant::Color,
    Variant::Polar,
    Variant::Outline,
    Variant::Hue,
];

impl Variant {
    pub fn key(self) -> &'static str {
        match self {
            Self::Glitch => VARIANT_GLITCH,
            Self::Warp => VARIANT_WARP,
            Self::Color => VARIANT_COLOR,
            Self::Polar => VARIANT_POLAR,
            Self::Outline => VARIANT_OUTLINE,
            Self::Hue => VARIANT_HUE,
            Self::Chart => VARIANT_CHART,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Glitch => "信号干扰",
            Self::Warp => "空间扭曲",
            Self::Color => "色卡量化",
            Self::Polar => "极坐标",
            Self::Outline => "线稿",
            Self::Hue => "色相",
            Self::Chart => "谱面遮挡",
        }
    }
}

impl Default for Variant {
    fn default() -> Self {
        Self::Glitch
    }
}

pub type Recipe = Variant;

pub fn compose(seed: u64) -> Recipe {
    let mut rng = StdRng::seed_from_u64(seed ^ VARIANT_SALT);
    VARIANTS[rng.gen_range(0..VARIANTS.len())]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compose_stays_inside_the_playable_variants() {
        for seed in 0..256_u64 {
            let recipe = compose(seed);
            assert!(VARIANTS.contains(&recipe));
            assert!(!recipe.key().is_empty());
            assert!(!recipe.name().is_empty());
        }
    }

    #[test]
    fn every_variant_is_reachable() {
        let mut seen = Vec::new();
        for seed in 0..512_u64 {
            let recipe = compose(seed);
            if !seen.contains(&recipe) {
                seen.push(recipe);
            }
        }
        assert_eq!(seen.len(), VARIANTS.len());
    }

    #[test]
    fn distinct_seeds_spread_across_variants() {
        let counts = VARIANTS
            .iter()
            .map(|variant| {
                (0..600_u64)
                    .filter(|seed| compose(*seed) == *variant)
                    .count()
            })
            .collect::<Vec<_>>();
        assert!(counts.iter().all(|count| *count > 40));
    }
}
