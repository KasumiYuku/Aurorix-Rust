use crate::plate::Plate;
use crate::raster::*;
use crate::rng::Rand;


pub const FX_SEED_PATTERN: u64 = 0x2545_F491_4F6C_DD1D;

pub(crate) fn fx_scanlines(src: &Plate, amount: f64, rng: &mut Rand) -> Plate {
    if amount <= 0.0 || src.w < 2 || src.h < 2 {
        return src.clone();
    }
    let period = 2 + rng.below(3);
    let depth = (0.30 + 0.45 * rng.unit()) * amount;
    let wobble = (0.03 + 0.06 * rng.unit()) * amount;
    let phase = rng.unit() * std::f64::consts::TAU;
    let freq = 0.25 + 0.85 * rng.unit();
    let mut out = src.clone();
    for y in 0..src.h {
        let mut k = 1.0 + wobble * ((y as f64) * freq + phase).sin();
        if y % period == 0 {
            k *= 1.0 - depth;
        }
        for x in 0..src.w {
            let c = out.at(x, y);
            out.put_rgb(
                x,
                y,
                clamp8(f64::from(c[0]) * k),
                clamp8(f64::from(c[1]) * k),
                clamp8(f64::from(c[2]) * k),
            );
        }
    }
    out
}

pub(crate) fn fx_chroma(src: &Plate, amount: f64, rng: &mut Rand) -> Plate {
    if amount <= 0.0 || src.w < 4 {
        return src.clone();
    }
    let w = src.w;
    let amp = 1 + (amount * w as f64 * 0.03) as i64;
    let mut dr = rng.below((2 * amp + 1) as usize) as i64 - amp;
    let db = rng.below((2 * amp + 1) as usize) as i64 - amp;
    if dr == 0 && db == 0 {
        dr = amp;
    }
    let mut out = src.clone();
    for y in 0..src.h {
        for x in 0..w {
            let r = src.at(shift_index(x, dr, w), y)[0];
            let g = src.at(x, y)[1];
            let b = src.at(shift_index(x, db, w), y)[2];
            out.put_rgb(x, y, r, g, b);
        }
    }
    out
}

pub(crate) fn fx_slice(src: &Plate, amount: f64, rng: &mut Rand) -> Plate {
    if amount <= 0.0 || src.w < 8 || src.h < 8 {
        return src.clone();
    }
    let w = src.w;
    let h = src.h;
    let mut shift = vec![0_i64; h];
    let bands = 4 + rng.below(7);
    for _ in 0..bands {
        let rows = 2 + rng.below((2_usize).max(h / 10));
        let y0 = rng.below(h.saturating_sub(rows).max(1));
        let dx = ((rng.unit() * 2.0 - 1.0) * w as f64 * 0.32 * amount) as i64;
        for slot in shift
            .iter_mut()
            .take((y0 + rows).min(h))
            .skip(y0)
        {
            *slot = dx;
        }
    }
    let mut out = src.clone();
    for (y, &offset) in shift.iter().enumerate() {
        if offset == 0 {
            continue;
        }
        for x in 0..w {
            let sx = (x as i64 - offset).rem_euclid(w as i64) as usize;
            let c = src.at(sx, y);
            out.put_rgb(x, y, c[0], c[1], c[2]);
        }
    }
    out
}

pub(crate) fn fx_pixel_sort(src: &Plate, amount: f64, rng: &mut Rand) -> Plate {
    if amount <= 0.0 || src.w < 8 || src.h < 4 {
        return src.clone();
    }
    let w = src.w;
    let h = src.h;
    let threshold = 60.0 + 120.0 * rng.unit();
    let mut out = src.clone();
    let mut px: Vec<[u8; 4]> = vec![[0; 4]; w];
    let mut keys: Vec<f64> = vec![0.0; w];
    for y in 0..h {
        let mut run = 0_usize;
        for x in 0..=w {
            let mut lit = false;
            if x < w {
                let c = src.at(x, y);
                if luma(c) > threshold {
                    px[run] = c;
                    keys[run] = luma(c);
                    run += 1;
                    lit = true;
                }
            }
            if lit || run == 0 {
                continue;
            }
            if run >= 3 && run <= w / 2 {
                let mut order: Vec<usize> = (0..run).collect();
                order.sort_by(|a, b| {
                    keys[*a]
                        .partial_cmp(&keys[*b])
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                let x0 = x - run;
                for (offset, slot) in order.iter().enumerate() {
                    let d = out.at(x0 + offset, y);
                    out.put(x0 + offset, y, blend(d, px[*slot], amount));
                }
            }
            run = 0;
        }
    }
    out
}

pub(crate) fn fx_halftone(src: &Plate, amount: f64, rng: &mut Rand) -> Plate {
    if amount <= 0.0 || src.w < 8 || src.h < 8 {
        return src.clone();
    }
    let w = src.w;
    let h = src.h;
    let cell = 3 + (9.0 * amount) as usize;
    let cols = w.div_ceil(cell);
    let rows = h.div_ceil(cell);
    let mut avg = vec![[0_u8; 4]; cols * rows];
    for by in 0..rows {
        for bx in 0..cols {
            avg[by * cols + bx] = block_avg(src, bx * cell, by * cell, cell, cell);
        }
    }
    let gain = 0.8 + 0.6 * rng.unit();
    let mut out = Plate::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let c = avg[(y / cell) * cols + x / cell];
            let centre_x = ((x / cell) * cell) as f64 + cell as f64 / 2.0 - 0.5;
            let centre_y = ((y / cell) * cell) as f64 + cell as f64 / 2.0 - 0.5;
            let lum = (luma(c) / 255.0 * gain).min(1.0);
            let rad = cell as f64 * 0.55 * lum.sqrt();
            let dist = (x as f64 + 0.5 - centre_x).hypot(y as f64 + 0.5 - centre_y);
            let cov = (rad - dist + 0.5).clamp(0.0, 1.0);
            let dot = [
                clamp8(f64::from(c[0]) * cov),
                clamp8(f64::from(c[1]) * cov),
                clamp8(f64::from(c[2]) * cov),
                255,
            ];
            let d = src.at(x, y);
            out.put(x, y, blend(d, dot, amount));
        }
    }
    out
}

pub(crate) fn fx_posterize(src: &Plate, amount: f64, rng: &mut Rand) -> Plate {
    if amount <= 0.0 {
        return src.clone();
    }
    let levels = (9.0 - 7.0 * amount) as i32;
    let levels = levels.max(2);
    let step = 255.0 / f64::from(levels - 1);
    let dither = (0.35 + 0.4 * rng.unit()) * step * amount;
    const BAYER: [[f64; 4]; 4] = [
        [0.0, 8.0, 2.0, 10.0],
        [12.0, 4.0, 14.0, 6.0],
        [3.0, 11.0, 1.0, 9.0],
        [15.0, 7.0, 13.0, 5.0],
    ];
    let mut out = src.clone();
    for y in 0..src.h {
        for x in 0..src.w {
            let c = out.at(x, y);
            let bias = (BAYER[y % 4][x % 4] / 16.0 - 0.5) * dither;
            out.put(
                x,
                y,
                [
                    clamp8(((f64::from(c[0]) + bias) / step).round() * step),
                    clamp8(((f64::from(c[1]) + bias) / step).round() * step),
                    clamp8(((f64::from(c[2]) + bias) / step).round() * step),
                    255,
                ],
            );
        }
    }
    out
}

pub(crate) fn fx_mosaic(src: &Plate, amount: f64, rng: &mut Rand) -> Plate {
    if amount <= 0.0 || src.w < 8 || src.h < 8 {
        return src.clone();
    }
    let w = src.w;
    let h = src.h;
    let base = 3 + (13.0 * amount) as usize;
    let mut xs: Vec<usize> = Vec::new();
    let mut x = 0;
    while x < w {
        xs.push(x);
        x += base + rng.below(base);
    }
    let mut ys: Vec<usize> = Vec::new();
    let mut y = 0;
    while y < h {
        ys.push(y);
        y += base + rng.below(base);
    }
    if xs.is_empty() || ys.is_empty() {
        return src.clone();
    }
    let cols = xs.len();
    let mut avg = vec![[0_u8; 4]; cols * ys.len()];
    for (j, y0) in ys.iter().enumerate() {
        let next_y = ys.get(j + 1).copied().unwrap_or(h);
        for (i, x0) in xs.iter().enumerate() {
            let next_x = xs.get(i + 1).copied().unwrap_or(w);
            avg[j * cols + i] = block_avg(src, *x0, *y0, next_x - x0, next_y - y0);
        }
    }
    let mut col_of = vec![0_usize; w];
    for (i, x0) in xs.iter().enumerate() {
        let next = xs.get(i + 1).copied().unwrap_or(w);
        for slot in col_of.iter_mut().take(next).skip(*x0) {
            *slot = i;
        }
    }
    let mut row_of = vec![0_usize; h];
    for (j, y0) in ys.iter().enumerate() {
        let next = ys.get(j + 1).copied().unwrap_or(h);
        for slot in row_of.iter_mut().take(next).skip(*y0) {
            *slot = j;
        }
    }
    let mut out = Plate::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let d = src.at(x, y);
            out.put(x, y, blend(d, avg[row_of[y] * cols + col_of[x]], amount));
        }
    }
    out
}

pub(crate) fn fx_twirl(src: &Plate, amount: f64, rng: &mut Rand) -> Plate {
    if amount <= 0.0 || src.w < 8 || src.h < 8 {
        return src.clone();
    }
    let w = src.w as f64;
    let h = src.h as f64;
    let centre_x = w * (0.3 + 0.4 * rng.unit());
    let centre_y = h * (0.3 + 0.4 * rng.unit());
    let radius = w.hypot(h) * (0.3 + 0.5 * rng.unit());
    let mut spin = (1.1 + 2.8 * rng.unit()) * amount;
    if rng.below(2) == 0 {
        spin = -spin;
    }
    const TURNS: usize = 1024;
    let mut out = Plate::new(src.w, src.h);
    for y in 0..src.h {
        for x in 0..src.w {
            let dx = x as f64 - centre_x;
            let dy = y as f64 - centre_y;
            let t = 1.0 - dx.hypot(dy) / radius;
            if t <= 0.0 {
                out.put(x, y, src.at(x, y));
                continue;
            }
            let slot = ((t * t * TURNS as f64) as usize).min(TURNS);
            let u = slot as f64 / TURNS as f64;
            let angle = spin * u * u;
            let (sin, cos) = angle.sin_cos();
            out.put(
                x,
                y,
                src.sample(
                    centre_x + dx * cos - dy * sin,
                    centre_y + dx * sin + dy * cos,
                ),
            );
        }
    }
    out
}

pub(crate) fn fx_bloom(src: &Plate, amount: f64, rng: &mut Rand) -> Plate {
    if amount <= 0.0 || src.w < 32 || src.h < 32 {
        return src.clone();
    }
    let w = src.w;
    let h = src.h;
    let sw = (w / 10).max(8);
    let sh = (h / 10).max(8);
    let mut buf = Vec::with_capacity(sw * sh);
    for y in 0..sh {
        let y0 = y * h / sh;
        let y1 = (y * h / sh + 1).max((y + 1) * h / sh);
        for x in 0..sw {
            let x0 = x * w / sw;
            let x1 = (x * w / sw + 1).max((x + 1) * w / sw);
            buf.push(block_avg(src, x0, y0, x1 - x0, y1 - y0));
        }
    }
    let threshold = 110.0 + 70.0 * rng.unit();
    for c in &mut buf {
        let lum = luma(*c);
        let k = if lum > threshold {
            ((lum - threshold) / threshold * 2.0).min(1.0)
        } else {
            0.0
        };
        *c = [
            clamp8(f64::from(c[0]) * k),
            clamp8(f64::from(c[1]) * k),
            clamp8(f64::from(c[2]) * k),
            255,
        ];
    }
    box3(&mut buf, sw, sh);
    box3(&mut buf, sw, sh);
    let gain = (0.9 + 0.9 * rng.unit()) * amount;
    let mut out = Plate::new(w, h);
    for y in 0..h {
        let fy = (y as f64 + 0.5) / h as f64 * sh as f64 - 0.5;
        for x in 0..w {
            let fx = (x as f64 + 0.5) / w as f64 * sw as f64 - 0.5;
            let g = buf_sample(&buf, sw, sh, fx, fy);
            let d = src.at(x, y);
            out.put(
                x,
                y,
                [
                    clamp8(f64::from(d[0]) + f64::from(g[0]) * gain),
                    clamp8(f64::from(d[1]) + f64::from(g[1]) * gain),
                    clamp8(f64::from(d[2]) + f64::from(g[2]) * gain),
                    255,
                ],
            );
        }
    }
    out
}

pub(crate) fn fx_mirror(src: &Plate, amount: f64, rng: &mut Rand) -> Plate {
    if amount <= 0.0 || src.w < 16 || src.h < 16 {
        return src.clone();
    }
    let w = src.w;
    let h = src.h;
    let vertical = rng.below(2) == 0;
    let axis = if vertical {
        w / 4 + rng.below((w / 2).max(1))
    } else {
        h / 4 + rng.below((h / 2).max(1))
    };
    let mut out = src.clone();
    for y in 0..h {
        for x in 0..w {
            let sx = if vertical {
                axis as i64 * 2 - x as i64
            } else {
                x as i64
            };
            let sy = if vertical {
                y as i64
            } else {
                axis as i64 * 2 - y as i64
            };
            if sx < 0 || sx >= w as i64 || sy < 0 || sy >= h as i64 {
                continue;
            }
            let d = out.at(x, y);
            let s = src.at(sx as usize, sy as usize);
            out.put(x, y, blend(d, s, amount));
        }
    }
    out
}

pub(crate) fn fx_structural(index: usize, src: &Plate, amount: f64, rng: &mut Rand) -> Plate {
    match index {
        0 => fx_twirl(src, amount, rng),
        1 => fx_mosaic(src, amount, rng),
        2 => fx_halftone(src, amount, rng),
        _ => fx_mirror(src, amount, rng),
    }
}

pub(crate) fn fx_texture(index: usize, src: &Plate, amount: f64, rng: &mut Rand) -> Plate {
    match index {
        0 => fx_scanlines(src, amount, rng),
        1 => fx_chroma(src, amount, rng),
        2 => fx_slice(src, amount, rng),
        3 => fx_pixel_sort(src, amount, rng),
        4 => fx_posterize(src, amount, rng),
        _ => fx_bloom(src, amount, rng),
    }
}

pub(crate) fn fx_picks(seed: u64) -> (usize, [usize; 2]) {
    let mut rng = Rand::new(seed, FX_SEED_PATTERN);
    let structural = rng.below(4);
    let perm = rng.perm(6);
    (structural, [perm[0], perm[1]])
}
