use crate::degrade::{degrade, GUESS_SEED_PATTERN};
use crate::plate::{Canvas, Plate};
use crate::recipe::Recipe;
use crate::rng::Rand;
use crate::stage::Stage;

pub fn fragment_center(seed: u64) -> (f64, f64) {
    let mut rng = Rand::new(seed, GUESS_SEED_PATTERN);
    (
        0.28 + 0.44 * rng.unit(),
        0.28 + 0.44 * rng.unit(),
    )
}

pub struct Engine {
    canvas: Canvas,
}

impl Default for Engine {
    fn default() -> Self {
        Self::new()
    }
}

impl Engine {
    pub fn new() -> Self {
        Self {
            canvas: Canvas::new(0, 0),
        }
    }

    pub fn dims(&self) -> (usize, usize) {
        self.canvas.dims()
    }

    pub fn render(&mut self, art: &Plate, recipe: &Recipe, stage: &Stage, seed: u64) -> &Plate {
        if art.is_empty() {
            self.canvas.ensure(art.w, art.h);
            return self.canvas.front();
        }
        let out = degrade(art, recipe, stage, seed);
        self.canvas.ensure(out.w, out.h);
        *self.canvas.back() = out;
        self.canvas.swap();
        self.canvas.front()
    }

    pub fn reveal(&mut self, art: &Plate) -> &Plate {
        self.canvas.seed(art);
        self.canvas.front()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recipe::compose;
    use crate::stage::stage;

    fn checker(w: usize, h: usize) -> Plate {
        let mut plate = Plate::new(w, h);
        for y in 0..h {
            for x in 0..w {
                let ink = if (x / 3 + y / 3) % 2 == 0 { 30 } else { 210 };
                plate.put(x, y, [ink, ink / 2, 255 - ink, 255]);
            }
        }
        plate
    }

    #[test]
    fn render_keeps_the_artwork_size() {
        let art = checker(96, 56);
        let mut engine = Engine::new();
        let seed = 20260117;
        let out = engine.render(&art, &compose(seed), &stage(seed, 4), seed);
        assert_eq!((out.w, out.h), (art.w, art.h));
        assert_eq!(engine.dims(), (art.w, art.h));
    }

    #[test]
    fn same_inputs_produce_the_same_frame() {
        let art = checker(64, 40);
        let seed = 31337;
        let recipe = compose(seed);
        let slot = stage(seed, 5);
        let first = Engine::new().render(&art, &recipe, &slot, seed).clone();
        let second = Engine::new().render(&art, &recipe, &slot, seed).clone();
        assert_eq!(first, second);
    }

    #[test]
    fn later_steps_look_closer_to_the_answer() {
        let art = checker(80, 48);
        let seed = 20251120;
        let recipe = compose(seed);
        let mut engine = Engine::new();
        let opening = engine.render(&art, &recipe, &stage(seed, 1), seed).clone();
        let closing = engine
            .render(&art, &recipe, &stage(seed, crate::stage::STEPS + 1), seed)
            .clone();
        assert_ne!(opening, closing);
        let error = |plate: &Plate| {
            let mut total = 0.0;
            for y in 0..art.h {
                for x in 0..art.w {
                    let a = art.at(x, y);
                    let b = plate.at(x, y);
                    for channel in 0..3 {
                        total += (f64::from(a[channel]) - f64::from(b[channel])).abs();
                    }
                }
            }
            total
        };
        assert!(error(&closing) < error(&opening));
    }

    #[test]
    fn reveal_returns_the_untouched_pixels() {
        let art = checker(48, 32);
        let mut engine = Engine::new();
        assert_eq!(engine.reveal(&art), &art);
    }

    #[test]
    fn fragment_center_stays_inside_the_safe_area() {
        for seed in 0..256_u64 {
            let (cx, cy) = fragment_center(seed);
            assert!((0.28..=0.72).contains(&cx));
            assert!((0.28..=0.72).contains(&cy));
            assert_eq!((cx, cy), fragment_center(seed));
        }
    }
}
