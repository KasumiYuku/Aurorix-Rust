use std::sync::{Mutex, MutexGuard};

use crate::engine::Engine;

pub const POOL_CAP: usize = 4;

pub struct EnginePool {
    idle: Mutex<Vec<Engine>>,
}

impl Default for EnginePool {
    fn default() -> Self {
        Self::new()
    }
}

impl EnginePool {
    pub fn new() -> Self {
        Self {
            idle: Mutex::new(Vec::new()),
        }
    }

    fn guard(&self) -> MutexGuard<'_, Vec<Engine>> {
        match self.idle.lock() {
            Ok(guard) => guard,
            Err(poisoned) => poisoned.into_inner(),
        }
    }

    pub fn idle_count(&self) -> usize {
        self.guard().len()
    }

    pub fn with<R>(&self, paint: impl FnOnce(&mut Engine) -> R) -> R {
        let mut engine = self.guard().pop().unwrap_or_default();
        let out = paint(&mut engine);
        let mut idle = self.guard();
        if idle.len() < POOL_CAP {
            idle.push(engine);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plate::Plate;
    use crate::recipe::compose;
    use crate::timeline::stage;

    #[test]
    fn pooled_engines_return_to_the_pool() {
        let pool = EnginePool::new();
        assert_eq!(pool.idle_count(), 0);
        let art = Plate::filled(32, 18, [40, 80, 120, 255]);
        let seed = 5_u64;
        let recipe = compose(seed);
        let first = pool.with(|engine| engine.render(&art, &recipe, &stage(seed, 2), seed).clone());
        assert_eq!(pool.idle_count(), 1);
        let second = pool.with(|engine| engine.render(&art, &recipe, &stage(seed, 2), seed).clone());
        assert_eq!(first, second);
    }

    #[test]
    fn sequential_use_reuses_a_single_engine() {
        let pool = EnginePool::new();
        assert_eq!(pool.idle_count(), 0);
        for _ in 0..POOL_CAP + 3 {
            pool.with(|_| ());
        }
        assert_eq!(pool.idle_count(), 1);
    }

    #[test]
    fn reused_engine_starts_from_the_new_artwork() {
        let pool = EnginePool::new();
        let left = Plate::filled(24, 12, [10, 20, 30, 255]);
        let right = Plate::filled(24, 12, [200, 210, 220, 255]);
        let seed = 9_u64;
        let recipe = compose(seed);
        let slot = stage(seed, 1);
        let a = pool.with(|engine| engine.render(&left, &recipe, &slot, seed).clone());
        let b = pool.with(|engine| engine.render(&right, &recipe, &slot, seed).clone());
        assert_ne!(a, b);
    }
}
