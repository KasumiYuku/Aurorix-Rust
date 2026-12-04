use rand::{rngs::StdRng, Rng, SeedableRng};

use crate::effect::{conflicts, Category, Effect};

pub const BUDGET: f64 = 1.60;

pub const HERO_MIN_WEIGHT: f64 = 0.55;

pub const RECIPE_SALT: u64 = 0xA17C_0FF5_EED2_1B3D;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recipe {
    pub hero: Effect,
    pub complement: Option<Effect>,
    pub texture: Effect,
}

impl Default for Recipe {
    fn default() -> Self {
        Self {
            hero: Effect::Warp,
            complement: None,
            texture: Effect::Scanlines,
        }
    }
}

impl Recipe {
    pub fn weight(&self) -> f64 {
        self.hero.weight()
            + self.complement.map(Effect::weight).unwrap_or(0.0)
            + self.texture.weight()
    }

    pub fn effects(&self) -> Vec<Effect> {
        let mut list = vec![self.hero];
        if let Some(complement) = self.complement {
            list.push(complement);
        }
        list.push(self.texture);
        list
    }

    pub fn codes(&self) -> String {
        self.effects()
            .iter()
            .map(|effect| effect.code())
            .collect::<Vec<&str>>()
            .join("+")
    }

    pub fn names_zh(&self) -> String {
        self.effects()
            .iter()
            .map(|effect| effect.name_zh())
            .collect::<Vec<&str>>()
            .join(" + ")
    }

    pub fn is_valid(&self) -> bool {
        if self.hero.weight() < HERO_MIN_WEIGHT {
            return false;
        }
        if self.texture.category() != Category::Texture {
            return false;
        }
        if let Some(complement) = self.complement {
            if complement.category() == self.hero.category() {
                return false;
            }
        }
        if self.weight() > BUDGET {
            return false;
        }
        !conflicts(&self.effects())
    }
}

pub fn heroes() -> Vec<Effect> {
    Effect::ALL
        .iter()
        .copied()
        .filter(|effect| effect.weight() >= HERO_MIN_WEIGHT)
        .collect()
}

pub fn textures() -> Vec<Effect> {
    Effect::ALL
        .iter()
        .copied()
        .filter(|effect| effect.category() == Category::Texture)
        .collect()
}

pub fn variants() -> Vec<Recipe> {
    let mut out = Vec::new();
    for hero in heroes() {
        for complement in std::iter::once(None).chain(Effect::ALL.iter().copied().map(Some)) {
            for texture in textures() {
                let recipe = Recipe {
                    hero,
                    complement,
                    texture,
                };
                if recipe.is_valid() {
                    out.push(recipe);
                }
            }
        }
    }
    out
}

pub fn compose(seed: u64) -> Recipe {
    let all = variants();
    if all.is_empty() {
        return Recipe {
            hero: Effect::Warp,
            complement: None,
            texture: Effect::Scanlines,
        };
    }
    let mut rng = StdRng::seed_from_u64(seed ^ RECIPE_SALT);
    let index = rng.gen_range(0..all.len());
    all[index].clone()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn variants_are_all_valid_and_plentiful() {
        let all = variants();
        assert!(all.len() >= 96, "{}", all.len());
        for recipe in &all {
            assert!(recipe.is_valid(), "{}", recipe.codes());
            assert!(recipe.weight() <= BUDGET, "{}", recipe.codes());
            assert_eq!(recipe.texture.category(), Category::Texture);
        }
    }

    #[test]
    fn every_new_hero_clears_the_threshold() {
        let pool = heroes();
        for effect in [
            Effect::TileShuffle,
            Effect::Voronoi,
            Effect::Spotlight,
            Effect::Duotone,
            Effect::NeonEdge,
            Effect::PrismEcho,
        ] {
            assert!(
                pool.contains(&effect),
                "{} 权重 {} 低于主角门槛 {}",
                effect.code(),
                effect.weight(),
                HERO_MIN_WEIGHT
            );
        }
    }

    #[test]
    fn compose_is_deterministic() {
        for seed in [0_u64, 1, 7, 12345, u64::MAX] {
            assert_eq!(compose(seed), compose(seed));
        }
    }

    #[test]
    fn compose_covers_every_hero_and_stays_valid() {
        let mut seen = std::collections::BTreeSet::new();
        for seed in 0..2000_u64 {
            let recipe = compose(seed);
            assert!(recipe.is_valid(), "{}", recipe.codes());
            assert!(!conflicts(&recipe.effects()));
            seen.insert(recipe.hero);
            let _ = seen.insert(recipe.texture);
            if let Some(complement) = recipe.complement {
                seen.insert(complement);
            }
        }
        for effect in Effect::ALL {
            assert!(seen.contains(&effect), "{}", effect.code());
        }
    }

    #[test]
    fn compose_is_diverse() {
        let mut distinct = std::collections::BTreeSet::new();
        for seed in 0..2000_u64 {
            distinct.insert(compose(seed).codes());
        }
        assert!(distinct.len() >= 120, "{}", distinct.len());
    }

    #[test]
    fn complement_never_shares_the_hero_category() {
        for seed in 0..2000_u64 {
            let recipe = compose(seed);
            if let Some(complement) = recipe.complement {
                assert_ne!(complement.category(), recipe.hero.category());
            }
        }
    }
}
