use rand::{rngs::StdRng, Rng};

use super::util::{
    blend, block_avg, box_blur, clamp8, gray_of, luma, scale_i, shuffle_permutation, Pick,
};
use crate::plate::Plate;

pub const PALETTE_CENTERS: usize = 8;

pub const PALETTE_SAMPLES: usize = 2048;

pub const PALETTE_ROUNDS: usize = 4;

pub const CHART_KEEP: f64 = 0.16;

pub const CHART_REVEAL: f64 = 0.62;

pub const RADIAL_LUT: usize = 1024;

pub const SPOTLIGHT_BUDGET: f64 = 0.12;

pub const SPOTLIGHT_EDGE: f64 = 1.5;

pub fn warp(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng) {
    let w = src.w as f64;
    let h = src.h as f64;
    let cx = w * (0.35 + 0.30 * rng.gen::<f64>());
    let cy = h * (0.35 + 0.30 * rng.gen::<f64>());
    let amp = (0.05 + 0.09 * rng.gen::<f64>()) * w * amount;
    let lambda = (0.15 + 0.25 * rng.gen::<f64>()) * w;
    let bend = (0.5 + 1.1 * rng.gen::<f64>()) * amount;
    let tau = std::f64::consts::TAU;
    let max_x = cx.max(w - cx);
    let max_y = cy.max(h - cy);
    let radius2 = max_x * max_x + max_y * max_y;
    let half = w / 2.0;
    let mut lut = [0.0_f64; RADIAL_LUT + 1];
    for (index, slot) in lut.iter_mut().enumerate() {
        let ratio = index as f64 / RADIAL_LUT as f64;
        let dist = (ratio * radius2).sqrt();
        *slot = (dist / half).powf(2.0 * bend);
    }
    let mut wave_x = vec![0.0_f64; src.w];
    for (x, slot) in wave_x.iter_mut().enumerate() {
        *slot = amp * (tau * x as f64 / lambda).cos();
    }
    for y in 0..src.h {
        let fy = y as f64;
        let wobble_x = amp * (tau * fy / lambda).sin();
        for (x, wave) in wave_x.iter().enumerate() {
            let fx = x as f64;
            let mut sx = fx + wobble_x;
            let mut sy = fy + *wave;
            let dx = sx - cx;
            let dy = sy - cy;
            let dist2 = dx * dx + dy * dy;
            if dist2 > 0.0 && radius2 > 0.0 {
                let index = ((dist2 / radius2) * RADIAL_LUT as f64) as usize;
                let factor = lut[index.min(RADIAL_LUT)];
                sx = cx + dx * factor;
                sy = cy + dy * factor;
            }
            dst.put(x, y, src.sample(sx, sy));
        }
    }
}

pub fn polar(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng) {
    let w = src.w as f32;
    let h = src.h as f32;
    let cx = w * (0.5 + (rng.gen::<f32>() - 0.5) * 0.20);
    let cy = h * (0.5 + (rng.gen::<f32>() - 0.5) * 0.20);
    let lobes = (3 + rng.below(6)) as f32;
    let tau = std::f32::consts::TAU;
    let seg = tau / lobes;
    let half = seg / 2.0;
    let r_max = (w - cx).max(cx).hypot((h - cy).max(cy)).max(1.0);
    let amount = amount as f32;
    for y in 0..src.h {
        let fy = y as f32;
        let dy = fy - cy;
        for x in 0..src.w {
            let fx = x as f32;
            let dx = fx - cx;
            let mut angle = dy.atan2(dx) % tau;
            if angle < 0.0 {
                angle += tau;
            }
            angle %= seg;
            if angle > half {
                angle = seg - angle;
            }
            let u = (angle * lobes / tau + 0.5) * w;
            let v = (dx * dx + dy * dy).sqrt() / r_max * h;
            dst.put(
                x,
                y,
                src.sample(
                    f64::from(fx + (u - fx) * amount),
                    f64::from(fy + (v - fy) * amount),
                ),
            );
        }
    }
}

pub fn twirl(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng) {
    let w = src.w as f64;
    let h = src.h as f64;
    let cx = w * (0.3 + 0.4 * rng.gen::<f64>());
    let cy = h * (0.3 + 0.4 * rng.gen::<f64>());
    let radius = w.hypot(h) * (0.3 + 0.5 * rng.gen::<f64>());
    let spin = (1.1 + 2.8 * rng.gen::<f64>()) * amount;
    let signed = if rng.below(2) == 0 { spin } else { -spin };
    let mut cos_lut = [0.0_f64; RADIAL_LUT + 1];
    let mut sin_lut = [0.0_f64; RADIAL_LUT + 1];
    for index in 0..=RADIAL_LUT {
        let ratio = index as f64 / RADIAL_LUT as f64;
        let falloff = (1.0 - ratio) * (1.0 - ratio);
        let angle = signed * falloff;
        cos_lut[index] = angle.cos();
        sin_lut[index] = angle.sin();
    }
    for y in 0..src.h {
        let fy = y as f64;
        for x in 0..src.w {
            let fx = x as f64;
            let dx = fx - cx;
            let dy = fy - cy;
            let dist = (dx * dx + dy * dy).sqrt();
            if dist >= radius || radius <= 0.0 {
                dst.put(x, y, src.at(x, y));
                continue;
            }
            let index = ((dist / radius) * RADIAL_LUT as f64) as usize;
            let index = index.min(RADIAL_LUT);
            let sx = cx + dx * cos_lut[index] - dy * sin_lut[index];
            let sy = cy + dx * sin_lut[index] + dy * cos_lut[index];
            dst.put(x, y, src.sample(sx, sy));
        }
    }
}

pub fn mirror(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng) {
    let w = src.w;
    let h = src.h;
    let vertical = rng.below(2) == 0;
    let axis = if vertical {
        w / 4 + rng.below((w / 2).max(1))
    } else {
        h / 4 + rng.below((h / 2).max(1))
    };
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
                dst.put(x, y, src.at(x, y));
                continue;
            }
            dst.put(x, y, blend(src.at(x, y), src.at(sx as usize, sy as usize), amount));
        }
    }
}

pub fn slice(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng) {
    let w = src.w;
    let h = src.h;
    let mut rows = vec![0_i64; h];
    let bands = 4 + rng.below(7);
    for _ in 0..bands {
        let height = 2 + rng.below((h / 10).max(2));
        let start = rng.below(h.saturating_sub(height).max(1));
        let delta = ((rng.gen::<f64>() * 2.0 - 1.0) * w as f64 * 0.32 * amount) as i64;
        for slot in rows.iter_mut().skip(start).take(height) {
            *slot = delta;
        }
    }
    for y in 0..h {
        let delta = rows[y];
        for x in 0..w {
            let source = super::util::shift(x, delta, w);
            dst.put(x, y, src.at(source, y));
        }
    }
}

pub fn tile_shuffle(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng) {
    let cols = 3 + rng.below(2);
    let rows = cols;
    let perm = shuffle_permutation(rng, cols * rows);
    let cell_w = (src.w / cols).max(1);
    let cell_h = (src.h / rows).max(1);
    for y in 0..src.h {
        let row = (y / cell_h).min(rows - 1);
        let local_y = y - row * cell_h;
        for x in 0..src.w {
            let col = (x / cell_w).min(cols - 1);
            let local_x = x - col * cell_w;
            let source = perm[row * cols + col];
            let sx = ((source % cols) * cell_w + local_x).min(src.w - 1);
            let sy = ((source / cols) * cell_h + local_y).min(src.h - 1);
            dst.put(x, y, blend(src.at(x, y), src.at(sx, sy), amount));
        }
    }
}

pub fn spotlight(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng) {
    let count = 2 + rng.below(3);
    let total = (src.w * src.h) as f64;
    let radius = ((total * SPOTLIGHT_BUDGET / (count as f64 * std::f64::consts::PI)).sqrt()
        * SPOTLIGHT_EDGE)
        .max(10.0);
    let mut lamps: Vec<(f64, f64, f64, Vec<u16>)> = Vec::with_capacity(count);
    for _ in 0..count {
        let x = src.w as f64 * (0.18 + 0.64 * rng.gen::<f64>());
        let y = src.h as f64 * (0.18 + 0.64 * rng.gen::<f64>());
        let radius2 = radius * radius;
        let mut lut = vec![0_u16; RADIAL_LUT + 1];
        for (index, slot) in lut.iter_mut().enumerate() {
            let ratio = index as f64 / RADIAL_LUT as f64;
            let dist = (ratio * radius2).sqrt();
            let reach = (1.0 - dist / radius).clamp(0.0, 1.0);
            let soft = reach * reach * (3.0 - 2.0 * reach);
            *slot = (soft * 65535.0) as u16;
        }
        lamps.push((x, y, radius2, lut));
    }
    let floor = 0.14 + 0.20 * (1.0 - amount);
    let floor_fixed = (floor * 256.0) as u32;
    let span_fixed = ((1.0 - floor) * 256.0) as u32;
    for y in 0..src.h {
        let fy = y as f64;
        for x in 0..src.w {
            let fx = x as f64;
            let mut best = 0_u32;
            for (lx, ly, radius2, lut) in &lamps {
                let dx = fx - lx;
                let dy = fy - ly;
                let dist2 = dx * dx + dy * dy;
                if dist2 >= *radius2 {
                    continue;
                }
                let index = ((dist2 / radius2) * RADIAL_LUT as f64) as usize;
                let soft = u32::from(lut[index.min(RADIAL_LUT)]);
                if soft > best {
                    best = soft;
                }
            }
            let gain = floor_fixed + ((span_fixed * best) >> 16);
            let base = src.at(x, y);
            let lamped = [
                ((u32::from(base[0]) * gain) >> 8).min(255) as u8,
                ((u32::from(base[1]) * gain) >> 8).min(255) as u8,
                ((u32::from(base[2]) * gain) >> 8).min(255) as u8,
                base[3],
            ];
            dst.put(x, y, blend(base, lamped, amount));
        }
    }
}

fn nearest(color: [u8; 3], centers: &[[u8; 3]]) -> usize {
    let mut best = 0;
    let mut best_distance = i32::MAX;
    for (index, center) in centers.iter().enumerate() {
        let dr = i32::from(color[0]) - i32::from(center[0]);
        let dg = i32::from(color[1]) - i32::from(center[1]);
        let db = i32::from(color[2]) - i32::from(center[2]);
        let distance = dr * dr + dg * dg + db * db;
        if distance < best_distance {
            best = index;
            best_distance = distance;
        }
    }
    best
}

pub fn dominant(src: &Plate, rng: &mut StdRng) -> Vec<[u8; 3]> {
    if src.is_empty() {
        return Vec::new();
    }
    let total = src.len();
    let stride = if total > PALETTE_SAMPLES {
        total / PALETTE_SAMPLES + 1
    } else {
        1
    };
    let mut pool: Vec<[u8; 3]> = Vec::with_capacity(PALETTE_SAMPLES);
    let mut index = 0;
    while index < total {
        let color = src.at(index % src.w, index / src.w);
        pool.push([color[0], color[1], color[2]]);
        index += stride;
    }
    if pool.is_empty() {
        return Vec::new();
    }
    let k = PALETTE_CENTERS.min(pool.len());
    let mut centers: Vec<[u8; 3]> = Vec::with_capacity(k);
    for _ in 0..k {
        centers.push(pool[rng.below(pool.len())]);
    }
    let mut counts = vec![0_usize; k];
    let mut sums = vec![[0_u64; 3]; k];
    for _ in 0..PALETTE_ROUNDS {
        counts.fill(0);
        sums.fill([0; 3]);
        for sample in &pool {
            let hit = nearest(*sample, &centers);
            sums[hit][0] += u64::from(sample[0]);
            sums[hit][1] += u64::from(sample[1]);
            sums[hit][2] += u64::from(sample[2]);
            counts[hit] += 1;
        }
        for (slot, count) in counts.iter().enumerate() {
            if *count == 0 {
                continue;
            }
            let count = *count as u64;
            centers[slot] = [
                (sums[slot][0] / count) as u8,
                (sums[slot][1] / count) as u8,
                (sums[slot][2] / count) as u8,
            ];
        }
    }
    let mut order: Vec<usize> = (0..k).filter(|slot| counts[*slot] > 0).collect();
    order.sort_by(|left, right| counts[*right].cmp(&counts[*left]));
    order.into_iter().map(|slot| centers[slot]).collect()
}

pub fn palette(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng) {
    let centers = dominant(src, rng);
    if centers.is_empty() {
        dst.copy_from(src);
        return;
    }
    let bands = 6 + rng.below(6);
    let mut row_map: Vec<usize> = (0..bands).collect();
    for index in (1..bands).rev() {
        let swap = rng.below(index + 1);
        row_map.swap(index, swap);
    }
    let shuffle = if amount > 0.35 { amount } else { 0.0 };
    let band_height = src.h as f64 / bands as f64;
    for y in 0..src.h {
        let band = ((y as f64 / band_height) as usize).min(bands - 1);
        let source_band = row_map[band];
        let source_y = (source_band as f64 * band_height + (y as f64 - band as f64 * band_height))
            .clamp(0.0, src.h as f64 - 1.0);
        for x in 0..src.w {
            let base = if shuffle > 0.0 {
                src.sample(x as f64, source_y)
            } else {
                src.at(x, y)
            };
            let hit = centers[nearest([base[0], base[1], base[2]], &centers)];
            let quantized = [hit[0], hit[1], hit[2], base[3]];
            dst.put(x, y, blend(base, quantized, amount));
        }
    }
}

pub fn prism_echo(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng) {
    let w = src.w as f64;
    let spread = (0.010 + 0.022 * rng.gen::<f64>()) * w * amount;
    let angle = rng.gen::<f64>() * std::f64::consts::TAU;
    let gain = amount * 0.60;
    let echoes = [
        (-spread, angle.cos(), angle.sin(), [255_u32, 70, 70]),
        (spread, -angle.cos(), -angle.sin(), [70_u32, 130, 255]),
    ];
    let mut weights = [(0_i32, 0_i32, 0_i32, 0_f64, 0_f64); 2];
    for (index, (offset, dx, dy, tint)) in echoes.into_iter().enumerate() {
        weights[index] = (
            (f64::from(tint[0]) * gain * 256.0 / 255.0) as i32,
            (f64::from(tint[1]) * gain * 256.0 / 255.0) as i32,
            (f64::from(tint[2]) * gain * 256.0 / 255.0) as i32,
            dx * offset,
            dy * offset,
        );
    }
    for y in 0..src.h {
        let fy = y as f64;
        for x in 0..src.w {
            let fx = x as f64;
            let base = src.at(x, y);
            let mut r = i32::from(base[0]);
            let mut g = i32::from(base[1]);
            let mut b = i32::from(base[2]);
            for (wr, wg, wb, dx, dy) in weights {
                if wr == 0 && wg == 0 && wb == 0 {
                    continue;
                }
                let echo = src.sample(fx + dx, fy + dy);
                r += (i32::from(echo[0]) * wr) >> 8;
                g += (i32::from(echo[1]) * wg) >> 8;
                b += (i32::from(echo[2]) * wb) >> 8;
            }
            dst.put(
                x,
                y,
                [
                    r.clamp(0, 255) as u8,
                    g.clamp(0, 255) as u8,
                    b.clamp(0, 255) as u8,
                    base[3],
                ],
            );
        }
    }
}

pub fn glitch(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng) {
    let w = src.w;
    let h = src.h;
    let amp = 2 + (34.0 * rng.gen::<f64>()) as i64;
    let red = scale_i(rng.below((2 * amp + 1) as usize) as i64 - amp, amount);
    let blue = -scale_i(rng.below((2 * amp + 1) as usize) as i64 - amp, amount);
    let mut rows = vec![0_i64; h];
    let count = 2 + rng.below(8);
    for _ in 0..count {
        let height = 4 + rng.below((h / 16).max(4));
        let start = rng.below(h.saturating_sub(height).max(1));
        let delta = ((rng.gen::<f64>() * 2.0 - 1.0) * w as f64 * 0.22 * amount) as i64;
        for slot in rows.iter_mut().skip(start).take(height) {
            *slot = delta;
        }
    }
    for y in 0..h {
        let delta = rows[y];
        for x in 0..w {
            let r = src.at(super::util::shift(x, red + delta, w), y)[0];
            let g = src.at(super::util::shift(x, delta, w), y)[1];
            let b = src.at(super::util::shift(x, blue + delta, w), y)[2];
            let a = src.at(x, y)[3];
            dst.put(x, y, [r, g, b, a]);
        }
    }
}

fn sobel_magnitude(gray: &[u8], w: usize, h: usize, x: usize, y: usize) -> i32 {
    let left = x.saturating_sub(1);
    let right = (x + 1).min(w - 1);
    let top = y.saturating_sub(1);
    let bottom = (y + 1).min(h - 1);
    let at = |px: usize, py: usize| i32::from(gray[py * w + px]);
    let top_left = at(left, top);
    let top_mid = at(x, top);
    let top_right = at(right, top);
    let mid_left = at(left, y);
    let mid_right = at(right, y);
    let bottom_left = at(left, bottom);
    let bottom_mid = at(x, bottom);
    let bottom_right = at(right, bottom);
    let gx = (top_right + 2 * mid_right + bottom_right) - (top_left + 2 * mid_left + bottom_left);
    let gy = (bottom_left + 2 * bottom_mid + bottom_right) - (top_left + 2 * top_mid + top_right);
    (gx * gx + gy * gy).isqrt()
}

pub fn outline(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng) {
    let gain = 1.6 + 4.2 * rng.gen::<f64>();
    let gray = gray_of(src);
    for y in 0..src.h {
        for x in 0..src.w {
            let magnitude = f64::from(sobel_magnitude(&gray, src.w, src.h, x, y)) * gain;
            let ink = clamp8(255.0 - magnitude);
            let base = src.at(x, y);
            dst.put(x, y, blend(base, [ink, ink, ink, base[3]], amount));
        }
    }
}

pub fn bloom(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng) {
    let sw = (src.w / 10).max(8);
    let sh = (src.h / 10).max(8);
    let mut small = Plate::new(sw, sh);
    for y in 0..sh {
        let y0 = y * src.h / sh;
        let y1 = ((y + 1) * src.h / sh).max(y0 + 1);
        for x in 0..sw {
            let x0 = x * src.w / sw;
            let x1 = ((x + 1) * src.w / sw).max(x0 + 1);
            small.put(x, y, block_avg(src, x0, y0, x1 - x0, y1 - y0));
        }
    }
    let threshold = 110.0 + 70.0 * rng.gen::<f64>();
    for y in 0..sh {
        for x in 0..sw {
            let color = small.at(x, y);
            let level = luma(color);
            let keep = if level > threshold {
                ((level - threshold) / threshold * 2.0).min(1.0)
            } else {
                0.0
            };
            small.put(
                x,
                y,
                [
                    clamp8(f64::from(color[0]) * keep),
                    clamp8(f64::from(color[1]) * keep),
                    clamp8(f64::from(color[2]) * keep),
                    255,
                ],
            );
        }
    }
    box_blur(&mut small, 1);
    box_blur(&mut small, 1);
    let gain = ((0.9 + 0.9 * rng.gen::<f64>()) * amount * 256.0) as u32;
    for y in 0..src.h {
        let fy = (y as f64 + 0.5) / src.h as f64 * sh as f64 - 0.5;
        for x in 0..src.w {
            let fx = (x as f64 + 0.5) / src.w as f64 * sw as f64 - 0.5;
            let glow = small.sample(fx, fy);
            let base = src.at(x, y);
            dst.put(
                x,
                y,
                [
                    (u32::from(base[0]) + ((u32::from(glow[0]) * gain) >> 8)).min(255) as u8,
                    (u32::from(base[1]) + ((u32::from(glow[1]) * gain) >> 8)).min(255) as u8,
                    (u32::from(base[2]) + ((u32::from(glow[2]) * gain) >> 8)).min(255) as u8,
                    base[3],
                ],
            );
        }
    }
}

struct Slab {
    x0: f64,
    x1: f64,
    y0: f64,
    y1: f64,
    lean: f64,
}

struct Dot {
    x: f64,
    y: f64,
    radius: f64,
}

pub fn chart(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng) {
    let w = src.w as f64;
    let h = src.h as f64;
    let mut mask = vec![0_u8; src.len()];
    let mut slabs: Vec<Slab> = Vec::new();
    let mut dots: Vec<Dot> = Vec::new();
    let count = 2 + (2.0 * (1.0 - amount)).round() as usize;
    for _ in 0..count {
        let cx = w * (0.2 + 0.6 * rng.gen::<f64>());
        let cy = h * (0.2 + 0.6 * rng.gen::<f64>());
        let angle = std::f64::consts::PI * (0.15 + 0.7 * rng.gen::<f64>());
        let length = w * (0.5 + 0.5 * rng.gen::<f64>());
        let lean = angle.tan().clamp(-2.5, 2.5);
        slabs.push(Slab {
            x0: cx - length / 2.0,
            x1: cx + length / 2.0,
            y0: cy,
            y1: cy + h * 0.004,
            lean,
        });
        let notes = 4 + (10.0 * (1.0 - amount)).round() as usize;
        for note in 0..notes {
            let ratio = (note as f64 + 0.5) / notes as f64;
            dots.push(Dot {
                x: cx + angle.cos() * (ratio - 0.5) * length,
                y: cy + angle.sin() * (ratio - 0.5) * length,
                radius: (w * 0.006).max(1.0),
            });
        }
    }
    let sparse = 8 + (26.0 * (1.0 - amount)).round() as usize;
    for _ in 0..sparse {
        dots.push(Dot {
            x: rng.gen::<f64>() * w,
            y: rng.gen::<f64>() * h,
            radius: (w * 0.005 + w * 0.006 * rng.gen::<f64>()).max(0.8),
        });
    }
    for slab in &slabs {
        let start = slab.y0.max(0.0) as usize;
        let stop = (slab.y1.min(h - 1.0) as usize) + 1;
        for y in start..stop.min(src.h) {
            let shift = (y as f64 - slab.y0) * slab.lean;
            let left = (slab.x0 + shift).max(0.0);
            let right = (slab.x1 + shift).min(w - 1.0);
            if right <= left {
                continue;
            }
            let from = left as usize;
            let to = (right as usize).min(src.w - 1);
            for x in from..=to {
                mask[y * src.w + x] = 1;
            }
        }
    }
    for dot in &dots {
        let radius = dot.radius.max(1.0);
        let radius2 = radius * radius;
        let y0 = (dot.y - radius).max(0.0) as usize;
        let y1 = ((dot.y + radius).min(h - 1.0) as usize) + 1;
        let x0 = (dot.x - radius).max(0.0) as usize;
        let x1 = ((dot.x + radius).min(w - 1.0) as usize) + 1;
        for y in y0..y1.min(src.h) {
            let dy = y as f64 - dot.y;
            for x in x0..x1.min(src.w) {
                let dx = x as f64 - dot.x;
                if dx * dx + dy * dy <= radius2 {
                    mask[y * src.w + x] = 1;
                }
            }
        }
    }
    for y in 0..src.h {
        for x in 0..src.w {
            let base = src.at(x, y);
            let dim = [
                clamp8(f64::from(base[0]) * CHART_KEEP),
                clamp8(f64::from(base[1]) * CHART_KEEP),
                clamp8(f64::from(base[2]) * CHART_KEEP),
                base[3],
            ];
            if mask[y * src.w + x] == 0 {
                dst.put(x, y, dim);
                continue;
            }
            let bright = [
                clamp8(f64::from(base[0]) * CHART_REVEAL + 120.0),
                clamp8(f64::from(base[1]) * CHART_REVEAL + 120.0),
                clamp8(f64::from(base[2]) * CHART_REVEAL + 130.0),
                base[3],
            ];
            dst.put(x, y, blend(dim, bright, amount));
        }
    }
}

struct Cell {
    x: f64,
    y: f64,
    color: [u8; 4],
}

pub fn voronoi(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng) {
    let cols = 3;
    let rows = 3;
    let cell_w = src.w as f64 / cols as f64;
    let cell_h = src.h as f64 / rows as f64;
    let mut cells: Vec<Cell> = Vec::with_capacity(cols * rows);
    for row in 0..rows {
        for col in 0..cols {
            let jitter_x = (rng.gen::<f64>() - 0.5) * cell_w * 0.5;
            let jitter_y = (rng.gen::<f64>() - 0.5) * cell_h * 0.5;
            let x = (col as f64 + 0.5) * cell_w + jitter_x;
            let y = (row as f64 + 0.5) * cell_h + jitter_y;
            let color = src.sample(x, y);
            cells.push(Cell { x, y, color });
        }
    }
    for y in 0..src.h {
        let fy = y as f64;
        for x in 0..src.w {
            let fx = x as f64;
            let mut best = f64::MAX;
            let mut chosen = [0_u8; 4];
            for cell in &cells {
                let dx = fx - cell.x;
                let dy = fy - cell.y;
                let distance = dx * dx + dy * dy;
                if distance < best {
                    best = distance;
                    chosen = cell.color;
                }
            }
            dst.put(x, y, blend(src.at(x, y), chosen, amount));
        }
    }
}

pub const NEON_DARK: u32 = 54;

pub const NEON_DARK_BLUE: u32 = 61;

pub const NEON_FLOOR: u32 = 18;

pub const NEON_TARGET_MEAN: f64 = 48.0;

pub const NEON_BOOST_MAX: f64 = 14.0;

pub fn neon_edge(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng) {
    let gain = 1.4 + 3.4 * rng.gen::<f64>();
    let gray = gray_of(src);
    let mut edges: Vec<u8> = vec![0; src.len()];
    let mut total = 0_u64;
    for y in 0..src.h {
        for x in 0..src.w {
            let magnitude = f64::from(sobel_magnitude(&gray, src.w, src.h, x, y)) * gain;
            let value = clamp8(magnitude);
            total += u64::from(value);
            edges[y * src.w + x] = value;
        }
    }
    let mean = total as f64 / src.len().max(1) as f64;
    if mean < NEON_TARGET_MEAN {
        let boost = (NEON_TARGET_MEAN / mean.max(0.5)).clamp(1.0, NEON_BOOST_MAX);
        for value in edges.iter_mut() {
            *value = clamp8(f64::from(*value) * boost);
        }
    }
    let mut glow = edges.clone();
    super::util::blur_u8(&mut glow, src.w, src.h, 3);
    let weight = (amount.clamp(0.0, 1.0) * 256.0) as u32;
    let keep = 256 - weight;
    for y in 0..src.h {
        for x in 0..src.w {
            let index = y * src.w + x;
            let edge = u32::from(edges[index]);
            let halo = u32::from(glow[index]);
            let mix_ratio = ((edge * 192) / 255 + (halo * 26) / 255).min(255);
            let neon = [
                (60 + (195 * halo) / 255 + (120 * edge) / 255).min(255) as u8,
                ((200 * edge) / 255 + (90 * halo) / 255).min(255) as u8,
                ((235 * edge) / 255 + (120 * halo) / 255).min(255) as u8,
            ];
            let base = src.at(x, y);
            let dark = [
                (((u32::from(base[0]) * NEON_DARK) / 255) + NEON_FLOOR).min(255) as u8,
                (((u32::from(base[1]) * NEON_DARK) / 255) + NEON_FLOOR).min(255) as u8,
                (((u32::from(base[2]) * NEON_DARK_BLUE) / 255) + NEON_FLOOR).min(255) as u8,
            ];
            let frame = [
                (((u32::from(dark[0]) * (255 - mix_ratio)) + (u32::from(neon[0]) * mix_ratio)) / 255) as u8,
                (((u32::from(dark[1]) * (255 - mix_ratio)) + (u32::from(neon[1]) * mix_ratio)) / 255) as u8,
                (((u32::from(dark[2]) * (255 - mix_ratio)) + (u32::from(neon[2]) * mix_ratio)) / 255) as u8,
            ];
            dst.put(
                x,
                y,
                [
                    (((u32::from(base[0]) * keep) + (u32::from(frame[0]) * weight)) >> 8) as u8,
                    (((u32::from(base[1]) * keep) + (u32::from(frame[1]) * weight)) >> 8) as u8,
                    (((u32::from(base[2]) * keep) + (u32::from(frame[2]) * weight)) >> 8) as u8,
                    base[3],
                ],
            );
        }
    }
}

pub fn mosaic(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng) {
    let base = 3 + (13.0 * amount) as usize;
    let mut xs: Vec<usize> = Vec::new();
    let mut x = 0;
    while x < src.w {
        xs.push(x);
        x += base + rng.below(base);
    }
    let mut ys: Vec<usize> = Vec::new();
    let mut y = 0;
    while y < src.h {
        ys.push(y);
        y += base + rng.below(base);
    }
    if xs.is_empty() || ys.is_empty() {
        dst.copy_from(src);
        return;
    }
    for (row, start_y) in ys.iter().enumerate() {
        let end_y = ys.get(row + 1).copied().unwrap_or(src.h);
        for (col, start_x) in xs.iter().enumerate() {
            let end_x = xs.get(col + 1).copied().unwrap_or(src.w);
            let average = block_avg(src, *start_x, *start_y, end_x - *start_x, end_y - *start_y);
            for py in *start_y..end_y {
                for px in *start_x..end_x {
                    dst.put(px, py, blend(src.at(px, py), average, amount));
                }
            }
        }
    }
}

pub fn halftone(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng) {
    let cell = 3 + (9.0 * amount) as usize;
    let cols = src.w.div_ceil(cell);
    let rows = src.h.div_ceil(cell);
    let total = cols * rows;
    let tint = 0.35 + 0.35 * rng.gen::<f64>();
    let mut ink_inside: Vec<[u8; 3]> = Vec::with_capacity(total);
    let mut radius2: Vec<u32> = Vec::with_capacity(total);
    for row in 0..rows {
        for col in 0..cols {
            let average = block_avg(src, col * cell, row * cell, cell, cell);
            let level = luma(average) / 255.0;
            let radius = (cell as f64 * 0.5) * level.sqrt();
            radius2.push((radius * radius) as u32);
            ink_inside.push([
                clamp8(255.0 * (1.0 - tint) + f64::from(average[0]) * tint),
                clamp8(255.0 * (1.0 - tint) + f64::from(average[1]) * tint),
                clamp8(255.0 * (1.0 - tint) + f64::from(average[2]) * tint),
            ]);
        }
    }
    let mut dx2 = vec![0_u32; cell];
    for (offset, slot) in dx2.iter_mut().enumerate() {
        let dx = offset as f64 - (cell as f64 * 0.5);
        *slot = (dx * dx) as u32;
    }
    let outside = [10_u8, 12, 20];
    for y in 0..src.h {
        let row = (y / cell).min(rows - 1);
        let dy = y as f64 - ((row as f64 + 0.5) * cell as f64);
        let dy2 = (dy * dy) as u32;
        for x in 0..src.w {
            let col = (x / cell).min(cols - 1);
            let index = row * cols + col;
            let distance2 = dy2 + dx2[x % cell];
            let ink = if distance2 <= radius2[index] {
                ink_inside[index]
            } else {
                outside
            };
            let base = src.at(x, y);
            dst.put(
                x,
                y,
                [
                    (((u32::from(base[0]) * (256 - (amount * 256.0) as u32))
                        + (u32::from(ink[0]) * (amount * 256.0) as u32))
                        >> 8) as u8,
                    (((u32::from(base[1]) * (256 - (amount * 256.0) as u32))
                        + (u32::from(ink[1]) * (amount * 256.0) as u32))
                        >> 8) as u8,
                    (((u32::from(base[2]) * (256 - (amount * 256.0) as u32))
                        + (u32::from(ink[2]) * (amount * 256.0) as u32))
                        >> 8) as u8,
                    base[3],
                ],
            );
        }
    }
}

pub fn pixel_sort(src: &Plate, dst: &mut Plate, amount: f64, rng: &mut StdRng) {
    let threshold = 60.0 + 120.0 * rng.gen::<f64>();
    let w = src.w;
    let mut row: Vec<[u8; 4]> = vec![[0; 4]; w];
    let mut keys: Vec<f64> = vec![0.0; w];
    for y in 0..src.h {
        for (x, slot) in row.iter_mut().enumerate() {
            *slot = src.at(x, y);
            keys[x] = luma(*slot);
        }
        let mut start = 0;
        while start < w {
            if keys[start] < threshold {
                start += 1;
                continue;
            }
            let mut end = start;
            while end < w && keys[end] >= threshold {
                end += 1;
            }
            let mut packed: Vec<(u32, [u8; 4])> = (start..end)
                .map(|index| (keys[index] as u32, row[index]))
                .collect();
            packed.sort_unstable_by_key(|item| item.0);
            for (offset, item) in packed.into_iter().enumerate() {
                row[start + offset] = item.1;
            }
            start = end;
        }
        for (x, slot) in row.iter().enumerate() {
            dst.put(x, y, blend(src.at(x, y), *slot, amount));
        }
    }
}
