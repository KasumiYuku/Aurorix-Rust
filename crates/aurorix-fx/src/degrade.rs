use crate::engine::fragment_center;
use crate::fx::{fx_picks, fx_structural, fx_texture};
use crate::plate::Plate;
use crate::raster::*;
use crate::recipe::Recipe;
use crate::rng::Rand;
use crate::stage::Stage;
use crate::variants::variant_step;

pub const GUESS_COMPANION: f64 = 0.90;

pub const GUESS_CHROMA: f64 = 0.5;

pub const GUESS_SEED_PATTERN: u64 = 0x9E37_79B9_7F4A_7C15;

pub(crate) fn clarity_chroma(src: &Plate, amount: f64, k: f64) -> Plate {
    if k <= 0.0 || amount <= 0.0 {
        return src.clone();
    }
    let keep = (1.0 - k * amount).max(0.0);
    let mut out = src.clone();
    let mut i = 0;
    let len = out.px.len();
    while i + 3 < len {
        let r = f64::from(out.px[i]);
        let g = f64::from(out.px[i + 1]);
        let b = f64::from(out.px[i + 2]);
        let l = 0.299 * r + 0.587 * g + 0.114 * b;
        out.px[i] = clamp8(l + (r - l) * keep);
        out.px[i + 1] = clamp8(l + (g - l) * keep);
        out.px[i + 2] = clamp8(l + (b - l) * keep);
        i += 4;
    }
    out
}

pub(crate) fn mottle(img: &mut Plate, cell: usize, amp: f64, rng: &mut Rand) {
    if cell == 0 {
        return;
    }
    let sw = img.w.div_ceil(cell) + 2;
    let sh = img.h.div_ceil(cell) + 2;
    let mut stain = vec![0_u8; sw * sh];
    for value in &mut stain {
        *value = clamp8(128.0 + (rng.unit() * 2.0 - 1.0) * amp);
    }
    for y in 0..img.h {
        let fy = (y as f64 + 0.5) / cell as f64;
        for x in 0..img.w {
            let fx = (x as f64 + 0.5) / cell as f64;
            let d = f64::from(sample_gray(&stain, sw, sh, fx, fy)) - 128.0;
            let c = img.at(x, y);
            img.put_rgb(
                x,
                y,
                clamp8(f64::from(c[0]) + d),
                clamp8(f64::from(c[1]) + d),
                clamp8(f64::from(c[2]) + d),
            );
        }
    }
}

pub(crate) fn streaks(img: &mut Plate, amount: f64, rng: &mut Rand) {
    if amount <= 0.0 || img.w == 0 || img.h == 0 {
        return;
    }
    let w = img.w;
    let h = img.h;
    let count = 3 + rng.below(4);
    for _ in 0..count {
        let y0 = rng.below(h);
        let rows = 1 + rng.below((h / 50).max(1));
        let x0 = rng.below(w);
        let x1 = x0 + w / 4 + rng.below((w / 2).max(1));
        let d = (rng.unit() * 2.0 - 1.0) * amount * 90.0;
        for y in y0..(y0 + rows).min(h) {
            for x in x0..x1.min(w) {
                let c = img.at(x, y);
                img.put_rgb(
                    x,
                    y,
                    clamp8(f64::from(c[0]) + d),
                    clamp8(f64::from(c[1]) + d),
                    clamp8(f64::from(c[2]) + d),
                );
            }
        }
    }
}

pub(crate) fn grain(src: &Plate, amount: f64, rng: &mut Rand) -> Plate {
    if amount <= 0.0 {
        return src.clone();
    }
    let mut out = src.clone();
    mottle(&mut out, 24, amount * 31.0, rng);
    streaks(&mut out, amount * 0.22, rng);
    out
}

pub(crate) fn degrade(art: &Plate, recipe: &Recipe, stage: &Stage, seed: u64) -> Plate {
    let amount = 1.0 - stage.level.clamp(0.0, 1.0);
    if amount <= 0.0 {
        return art.clone();
    }
    let mut rng = Rand::new(seed, GUESS_SEED_PATTERN);
    let (cx, cy) = fragment_center(seed);
    let mut out = zoom(art, stage.zoom, cx, cy);
    out = resample(&out, GUESS_RESAMPLE, amount);
    out = blur(&out, GUESS_BLUR, amount);
    let interference = stage.noise.clamp(0.0, 1.0);
    out = variant_step(&out, recipe.key(), amount * interference, &mut rng);
    if interference > 0.0 {
        let damp = interference * GUESS_COMPANION;
        let (structural, textures) = fx_picks(seed);
        out = fx_structural(structural, &out, damp, &mut rng);
        for index in textures {
            out = fx_texture(index, &out, damp, &mut rng);
        }
    }
    out = clarity_chroma(&out, amount, GUESS_CHROMA);
    grain(&out, amount, &mut rng)
}
