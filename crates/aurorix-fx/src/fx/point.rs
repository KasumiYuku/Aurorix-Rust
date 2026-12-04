use rand::{rngs::StdRng, Rng};

use super::util::{clamp8, shift};
use crate::effect::Effect;
use crate::plate::Plate;

pub const BAYER4: [[f64; 4]; 4] = [
    [0.0, 8.0, 2.0, 10.0],
    [12.0, 4.0, 14.0, 6.0],
    [3.0, 11.0, 1.0, 9.0],
    [15.0, 7.0, 13.0, 5.0],
];

pub const DUOTONE_PALETTES: [([f32; 3], [f32; 3]); 4] = [
    ([10.0, 18.0, 48.0], [255.0, 214.0, 120.0]),
    ([24.0, 6.0, 44.0], [255.0, 236.0, 186.0]),
    ([4.0, 32.0, 40.0], [148.0, 255.0, 226.0]),
    ([38.0, 8.0, 20.0], [255.0, 168.0, 190.0]),
];

pub struct Scanline {
    pub period: usize,
    pub depth: f64,
    pub wobble: f64,
    pub phase: f64,
    pub freq: f64,
}

pub struct Grain {
    pub sw: usize,
    pub sh: usize,
    pub cell: f64,
    pub stain: Vec<f32>,
    pub x0: Vec<usize>,
    pub x1: Vec<usize>,
    pub delta: Vec<f32>,
}

pub struct PointPlan {
    pub chroma: Option<(i64, i64)>,
    pub hue: Option<(f64, f64)>,
    pub duotone: Option<([f32; 3], [f32; 3])>,
    pub posterize: Option<f64>,
    pub scanline: Option<Scanline>,
    pub clarity: f64,
    pub grain: Option<Grain>,
}

impl Default for PointPlan {
    fn default() -> Self {
        Self {
            chroma: None,
            hue: None,
            duotone: None,
            posterize: None,
            scanline: None,
            clarity: 1.0,
            grain: None,
        }
    }
}

impl PointPlan {
    pub fn is_empty(&self) -> bool {
        self.chroma.is_none()
            && self.hue.is_none()
            && self.duotone.is_none()
            && self.posterize.is_none()
            && self.scanline.is_none()
            && self.clarity >= 1.0
            && self.grain.is_none()
    }

    pub fn with_effect(&mut self, effect: Effect, amount: f64, rng: &mut StdRng, w: usize) {
        match effect {
            Effect::Chroma => {
                let amp = 1 + (amount * w as f64 * 0.03) as i64;
                let mut red = rng.gen_range(-amp..=amp);
                let blue = rng.gen_range(-amp..=amp);
                if red == 0 && blue == 0 {
                    red = amp.max(1);
                }
                self.chroma = Some((red, blue));
            }
            Effect::Hue => {
                let angle = amount * std::f64::consts::PI;
                self.hue = Some((angle.cos(), angle.sin()));
            }
            Effect::Duotone => {
                let index = rng.gen_range(0..DUOTONE_PALETTES.len());
                self.duotone = Some(DUOTONE_PALETTES[index]);
            }
            Effect::Posterize => {
                let levels = (9.0 - 7.0 * amount).max(2.0);
                self.posterize = Some(levels);
            }
            Effect::Scanlines => {
                self.scanline = Some(Scanline {
                    period: 2 + rng.gen_range(0..3),
                    depth: (0.30 + 0.45 * rng.gen::<f64>()) * amount,
                    wobble: (0.03 + 0.06 * rng.gen::<f64>()) * amount,
                    phase: rng.gen::<f64>() * std::f64::consts::TAU,
                    freq: 0.25 + 0.85 * rng.gen::<f64>(),
                });
            }
            _ => {}
        }
    }

    pub fn set_grain(&mut self, amount: f64, rng: &mut StdRng, w: usize, h: usize) {
        if amount <= 0.0 || w == 0 || h == 0 {
            self.grain = None;
            return;
        }
        let cell = 24.0;
        let sw = (w as f64 / cell).ceil() as usize + 2;
        let sh = (h as f64 / cell).ceil() as usize + 2;
        let amp = (amount * 31.0) as f32;
        let mut stain = Vec::with_capacity(sw * sh);
        for _ in 0..sw * sh {
            stain.push((rng.gen::<f64>() * 2.0 - 1.0) as f32 * amp);
        }
        let mut x0 = vec![0_usize; h];
        let mut x1 = vec![w; h];
        let mut delta = vec![0.0_f32; h];
        let streaks = 3 + rng.gen_range(0..4);
        let streak_amp = (amount * 0.22 * 90.0) as f32;
        for _ in 0..streaks {
            let row = rng.gen_range(0..h);
            let rows = 1 + rng.gen_range(0..(h / 50).max(1));
            let start = rng.gen_range(0..w);
            let width = w / 4 + rng.gen_range(0..(w / 2).max(1));
            let value = (rng.gen::<f64>() * 2.0 - 1.0) as f32 * streak_amp;
            for slot in row..(row + rows).min(h) {
                x0[slot] = start;
                x1[slot] = (start + width).min(w);
                delta[slot] = value;
            }
        }
        self.grain = Some(Grain {
            sw,
            sh,
            cell,
            stain,
            x0,
            x1,
            delta,
        });
    }
}

fn sample_stain(grain: &Grain, fx: f64, fy: f64) -> f64 {
    let x = fx.clamp(0.0, grain.sw as f64 - 1.0);
    let y = fy.clamp(0.0, grain.sh as f64 - 1.0);
    let x0 = x as usize;
    let y0 = y as usize;
    let x1 = (x0 + 1).min(grain.sw - 1);
    let y1 = (y0 + 1).min(grain.sh - 1);
    let tx = x - x0 as f64;
    let ty = y - y0 as f64;
    let top = f64::from(grain.stain[y0 * grain.sw + x0]) * (1.0 - tx)
        + f64::from(grain.stain[y0 * grain.sw + x1]) * tx;
    let bottom = f64::from(grain.stain[y1 * grain.sw + x0]) * (1.0 - tx)
        + f64::from(grain.stain[y1 * grain.sw + x1]) * tx;
    top * (1.0 - ty) + bottom * ty
}

pub fn apply(src: &Plate, dst: &mut Plate, plan: &PointPlan) {
    if src.is_empty() {
        dst.copy_from(src);
        return;
    }
    let w = src.w;
    let h = src.h;
    let clarity = plan.clarity;
    let step = plan.posterize.map(|value| 255.0 / (value.max(2.0) - 1.0));
    let posterize_lut = step.map(|step| {
        let mut table = vec![0_u8; 16 * 256];
        for cell in 0..16_usize {
            let dither = BAYER4[(cell / 4) & 3][cell & 3] / 16.0 - 0.5;
            let jitter = dither * step * 0.6;
            for value in 0..256_usize {
                let quantized = ((value as f64 + jitter) / step).round() * step;
                table[cell * 256 + value] = quantized.clamp(0.0, 255.0) as u8;
            }
        }
        table
    });
    for y in 0..h {
        let scan_gain = plan.scanline.as_ref().map(|scanline| {
            let mut gain = 1.0
                + scanline.wobble * ((y as f64) * scanline.freq + scanline.phase).sin();
            if scanline.period > 0 && y % scanline.period == 0 {
                gain *= 1.0 - scanline.depth;
            }
            gain
        });
        let stain_row = plan.grain.as_ref().map(|grain| {
            let row = (y as f64 + 0.5) / grain.cell;
            (row, grain)
        });
        for x in 0..w {
            let mut color = match plan.chroma {
                Some((red, blue)) => {
                    let r = src.at(shift(x, red, w), y)[0];
                    let b = src.at(shift(x, blue, w), y)[2];
                    let rest = src.at(x, y);
                    [r, rest[1], b, rest[3]]
                }
                None => src.at(x, y),
            };
            let mut r = f64::from(color[0]);
            let mut g = f64::from(color[1]);
            let mut b = f64::from(color[2]);
            if let Some((cos, sin)) = plan.hue {
                let nr = (0.213 + cos * 0.787 - sin * 0.213) * r
                    + (0.715 - cos * 0.715 - sin * 0.715) * g
                    + (0.072 - cos * 0.072 + sin * 0.928) * b;
                let ng = (0.213 - cos * 0.213 + sin * 0.143) * r
                    + (0.715 + cos * 0.285 + sin * 0.140) * g
                    + (0.072 - cos * 0.072 - sin * 0.283) * b;
                let nb = (0.213 - cos * 0.213 - sin * 0.787) * r
                    + (0.715 - cos * 0.715 + sin * 0.715) * g
                    + (0.072 + cos * 0.928 + sin * 0.072) * b;
                r = nr;
                g = ng;
                b = nb;
            }
            if let Some((dark, light)) = plan.duotone {
                let level = (0.299 * r + 0.587 * g + 0.114 * b) / 255.0;
                let level = level.clamp(0.0, 1.0);
                r = f64::from(dark[0]) + (f64::from(light[0]) - f64::from(dark[0])) * level;
                g = f64::from(dark[1]) + (f64::from(light[1]) - f64::from(dark[1])) * level;
                b = f64::from(dark[2]) + (f64::from(light[2]) - f64::from(dark[2])) * level;
            }
            if let Some(table) = &posterize_lut {
                let offset = ((y & 3) * 4 + (x & 3)) * 256;
                r = f64::from(table[offset + r.clamp(0.0, 255.0) as usize]);
                g = f64::from(table[offset + g.clamp(0.0, 255.0) as usize]);
                b = f64::from(table[offset + b.clamp(0.0, 255.0) as usize]);
            }
            if clarity < 1.0 {
                let level = 0.299 * r + 0.587 * g + 0.114 * b;
                r = level + (r - level) * clarity;
                g = level + (g - level) * clarity;
                b = level + (b - level) * clarity;
            }
            if let Some(gain) = scan_gain {
                r *= gain;
                g *= gain;
                b *= gain;
            }
            if let Some((row, grain)) = stain_row {
                let fx = (x as f64 + 0.5) / grain.cell;
                let value = sample_stain(grain, fx, row);
                r += value;
                g += value;
                b += value;
                let delta = f64::from(grain.delta[y]);
                if delta != 0.0 && x >= grain.x0[y] && x < grain.x1[y] {
                    r += delta;
                    g += delta;
                    b += delta;
                }
            }
            color[0] = clamp8(r);
            color[1] = clamp8(g);
            color[2] = clamp8(b);
            dst.put(x, y, color);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rand::SeedableRng;

    #[test]
    fn empty_plan_is_identity() {
        let mut src = Plate::new(5, 4);
        for y in 0..4 {
            for x in 0..5 {
                src.put(x, y, [(x * 20) as u8, (y * 30) as u8, 77, 255]);
            }
        }
        let mut dst = Plate::new(5, 4);
        apply(&src, &mut dst, &PointPlan::default());
        assert_eq!(dst, src);
    }

    #[test]
    fn clarity_one_keeps_colors() {
        let src = Plate::filled(4, 4, [200, 40, 40, 255]);
        let mut dst = Plate::new(4, 4);
        let plan = PointPlan {
            clarity: 1.0,
            ..PointPlan::default()
        };
        apply(&src, &mut dst, &plan);
        assert_eq!(dst.at(1, 1), [200, 40, 40, 255]);
    }

    #[test]
    fn zero_clarity_flattens_to_luma() {
        let src = Plate::filled(4, 4, [200, 40, 40, 255]);
        let mut dst = Plate::new(4, 4);
        let plan = PointPlan {
            clarity: 0.0,
            ..PointPlan::default()
        };
        apply(&src, &mut dst, &plan);
        let pixel = dst.at(1, 1);
        assert!((i32::from(pixel[0]) - 88).abs() <= 2);
        assert_eq!(pixel[0], pixel[1]);
        assert_eq!(pixel[1], pixel[2]);
    }

    #[test]
    fn hue_zero_degrees_is_near_identity() {
        let src = Plate::filled(4, 4, [120, 60, 200, 255]);
        let mut dst = Plate::new(4, 4);
        let plan = PointPlan {
            hue: Some((1.0, 0.0)),
            ..PointPlan::default()
        };
        apply(&src, &mut dst, &plan);
        let pixel = dst.at(2, 2);
        assert!((i32::from(pixel[0]) - 120).abs() <= 2);
        assert!((i32::from(pixel[2]) - 200).abs() <= 2);
    }

    #[test]
    fn grain_is_zero_when_amount_is_zero() {
        let mut rng = StdRng::seed_from_u64(1);
        let mut plan = PointPlan::default();
        plan.set_grain(0.0, &mut rng, 32, 32);
        assert!(plan.grain.is_none());
        plan.set_grain(0.5, &mut rng, 32, 32);
        assert!(plan.grain.is_some());
    }

    #[test]
    fn plan_from_effects_is_populated() {
        let mut rng = StdRng::seed_from_u64(9);
        let mut plan = PointPlan::default();
        for effect in [
            Effect::Chroma,
            Effect::Hue,
            Effect::Duotone,
            Effect::Posterize,
            Effect::Scanlines,
        ] {
            plan.with_effect(effect, 0.5, &mut rng, 64);
        }
        assert!(plan.chroma.is_some());
        assert!(plan.hue.is_some());
        assert!(plan.duotone.is_some());
        assert!(plan.posterize.is_some());
        assert!(plan.scanline.is_some());
        assert!(!plan.is_empty());
    }

    #[test]
    fn plan_is_deterministic_for_a_seed() {
        let mut left = StdRng::seed_from_u64(42);
        let mut right = StdRng::seed_from_u64(42);
        let mut plan_a = PointPlan::default();
        let mut plan_b = PointPlan::default();
        plan_a.with_effect(Effect::Duotone, 0.5, &mut left, 64);
        plan_b.with_effect(Effect::Duotone, 0.5, &mut right, 64);
        assert_eq!(plan_a.duotone, plan_b.duotone);
    }

}
