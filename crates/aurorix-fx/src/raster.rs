use crate::plate::Plate;
use crate::rng::Rand;

pub const GUESS_RESAMPLE: f64 = 16.0;

pub const GUESS_BLUR: i32 = 14;
pub const PALETTE_SAMPLES: usize = 6000;

pub const PALETTE_ROUNDS: usize = 6;

pub const PALETTE_SEED: u32 = 2654435761;

pub const PALETTE_PATTERN: u64 = 0x9E37_79B9_7F4A_7C15 + 1;

pub(crate) fn mix8(a: u8, b: u8, t: f64) -> u8 {
    clamp8(f64::from(a) * (1.0 - t) + f64::from(b) * t)
}

pub(crate) fn clamp8(value: f64) -> u8 {
    if value <= 0.0 {
        0
    } else if value >= 255.0 {
        255
    } else {
        (value + 0.5) as u8
    }
}

pub(crate) fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

pub(crate) fn scale_int(value: i64, amount: f64) -> i64 {
    (value as f64 * amount).round() as i64
}

pub(crate) fn blend(d: [u8; 4], s: [u8; 4], t: f64) -> [u8; 4] {
    [
        mix8(d[0], s[0], t),
        mix8(d[1], s[1], t),
        mix8(d[2], s[2], t),
        255,
    ]
}

pub(crate) fn resize_area(src: &Plate, w: usize, h: usize) -> Plate {
    let mut out = Plate::new(w, h);
    let sx = src.w as f64 / w as f64;
    let sy = src.h as f64 / h as f64;
    for y in 0..h {
        let y0 = ((y as f64) * sy) as usize;
        let y1 = (((y + 1) as f64) * sy) as usize;
        let y1 = y1.max(y0 + 1).min(src.h);
        for x in 0..w {
            let x0 = ((x as f64) * sx) as usize;
            let x1 = (((x + 1) as f64) * sx) as usize;
            let x1 = x1.max(x0 + 1).min(src.w);
            let (mut sr, mut sg, mut sb, mut sa, mut n) = (0.0, 0.0, 0.0, 0.0, 0.0);
            for yy in y0..y1 {
                for xx in x0..x1 {
                    let c = src.at(xx, yy);
                    let a = f64::from(c[3]);
                    sr += f64::from(c[0]) * a;
                    sg += f64::from(c[1]) * a;
                    sb += f64::from(c[2]) * a;
                    sa += a;
                    n += 1.0;
                }
            }
            if n > 0.0 && sa > 0.0 {
                out.put(
                    x,
                    y,
                    [
                        clamp8(sr / sa + 0.5),
                        clamp8(sg / sa + 0.5),
                        clamp8(sb / sa + 0.5),
                        clamp8(sa / n + 0.5),
                    ],
                );
            }
        }
    }
    out
}

pub(crate) fn resize_bilinear(src: &Plate, w: usize, h: usize) -> Plate {
    let mut out = Plate::new(w, h);
    let sx = src.w as f64 / w as f64;
    let sy = src.h as f64 / h as f64;
    for y in 0..h {
        let fy = (y as f64 + 0.5) * sy - 0.5;
        for x in 0..w {
            let fx = (x as f64 + 0.5) * sx - 0.5;
            out.put(x, y, src.sample(fx, fy));
        }
    }
    out
}

pub(crate) fn resample(src: &Plate, ratio: f64, amount: f64) -> Plate {
    if amount <= 0.0 || ratio <= 0.0 {
        return src.clone();
    }
    let scale = 1.0 / (1.0 + ratio * amount);
    let sw = (((src.w as f64 * scale) + 0.5) as usize).max(8);
    let sh = (((src.h as f64 * scale) + 0.5) as usize).max(8);
    if sw >= src.w && sh >= src.h {
        return src.clone();
    }
    let small = resize_area(src, sw.min(src.w), sh.min(src.h));
    resize_bilinear(&small, src.w, src.h)
}

pub(crate) fn box_blur(img: &mut Plate, radius: usize) {
    if radius < 1 || img.w == 0 || img.h == 0 {
        return;
    }
    let rad = radius + 1;
    let w = img.w;
    let h = img.h;
    let top_v = radius.min(h - 1);
    let mut ring = vec![[0_u8; 3]; rad];
    for x in 0..w {
        let (mut s0, mut s1, mut s2, mut n) = (0_i64, 0_i64, 0_i64, 0_i64);
        for y in 0..=top_v {
            let c = img.at(x, y);
            s0 += i64::from(c[0]);
            s1 += i64::from(c[1]);
            s2 += i64::from(c[2]);
            n += 1;
        }
        for y in 0..h {
            let c = img.at(x, y);
            ring[y % rad] = [c[0], c[1], c[2]];
            img.put_rgb(
                x,
                y,
                (s0 / n) as u8,
                (s1 / n) as u8,
                (s2 / n) as u8,
            );
            if y >= radius {
                let d = ring[(y - radius) % rad];
                s0 -= i64::from(d[0]);
                s1 -= i64::from(d[1]);
                s2 -= i64::from(d[2]);
                n -= 1;
            }
            if y + radius + 1 < h {
                let c = img.at(x, y + radius + 1);
                s0 += i64::from(c[0]);
                s1 += i64::from(c[1]);
                s2 += i64::from(c[2]);
                n += 1;
            }
        }
    }
    let top_h = radius.min(w - 1);
    for y in 0..h {
        let (mut s0, mut s1, mut s2, mut n) = (0_i64, 0_i64, 0_i64, 0_i64);
        for x in 0..=top_h {
            let c = img.at(x, y);
            s0 += i64::from(c[0]);
            s1 += i64::from(c[1]);
            s2 += i64::from(c[2]);
            n += 1;
        }
        for x in 0..w {
            let c = img.at(x, y);
            ring[x % rad] = [c[0], c[1], c[2]];
            img.put_rgb(
                x,
                y,
                (s0 / n) as u8,
                (s1 / n) as u8,
                (s2 / n) as u8,
            );
            if x >= radius {
                let d = ring[(x - radius) % rad];
                s0 -= i64::from(d[0]);
                s1 -= i64::from(d[1]);
                s2 -= i64::from(d[2]);
                n -= 1;
            }
            if x + radius + 1 < w {
                let c = img.at(x + radius + 1, y);
                s0 += i64::from(c[0]);
                s1 += i64::from(c[1]);
                s2 += i64::from(c[2]);
                n += 1;
            }
        }
    }
}

pub(crate) fn blur(src: &Plate, radius: i32, amount: f64) -> Plate {
    let r = (f64::from(radius) * amount + 0.5) as usize;
    if r < 2 || src.w == 0 || src.h == 0 {
        return src.clone();
    }
    let mut out = src.clone();
    box_blur(&mut out, r);
    out
}

pub(crate) fn zoom(src: &Plate, reveal: f64, cx: f64, cy: f64) -> Plate {
    let reveal = reveal.clamp(0.02, 1.0);
    if reveal >= 1.0 || src.w < 2 || src.h < 2 {
        return src.clone();
    }
    let w = src.w as f64;
    let h = src.h as f64;
    let span_x = w * reveal;
    let span_y = h * reveal;
    let left = (cx * w - span_x / 2.0).clamp(0.0, w - span_x);
    let top = (cy * h - span_y / 2.0).clamp(0.0, h - span_y);
    let mut out = Plate::new(src.w, src.h);
    for y in 0..src.h {
        let sy = top + (y as f64 + 0.5) / h * span_y;
        for x in 0..src.w {
            let sx = left + (x as f64 + 0.5) / w * span_x;
            out.put(x, y, src.sample(sx, sy));
        }
    }
    out
}

pub(crate) fn channel_shift(img: &mut Plate, dr: i64, dg: i64, db: i64) {
    let src = img.clone();
    let w = src.w;
    for y in 0..src.h {
        for x in 0..w {
            let xr = shift_index(x, dr, w);
            let xg = shift_index(x, dg, w);
            let xb = shift_index(x, db, w);
            let r = src.at(xr, y)[0];
            let g = src.at(xg, y)[1];
            let b = src.at(xb, y)[2];
            img.put_rgb(x, y, r, g, b);
        }
    }
}

pub(crate) fn shift_index(x: usize, delta: i64, limit: usize) -> usize {
    let value = x as i64 + delta;
    value.clamp(0, limit as i64 - 1) as usize
}

pub(crate) fn band_shift(img: &mut Plate, y0: usize, rows: usize, dx: i64) {
    if dx == 0 {
        return;
    }
    let src = img.clone();
    let w = src.w;
    let h = src.h;
    let last = (y0 + rows).min(h);
    for y in y0..last {
        for x in 0..w {
            let c = src.at(shift_index(x, dx, w), y);
            img.put_rgb(x, y, c[0], c[1], c[2]);
        }
    }
}

pub(crate) fn cross_fade(a: &Plate, b: &Plate, t: f64) -> Plate {
    let mut out = a.clone();
    let len = out.px.len().min(b.px.len());
    let mut i = 0;
    while i + 3 < len {
        out.px[i] = mix8(out.px[i], b.px[i], t);
        out.px[i + 1] = mix8(out.px[i + 1], b.px[i + 1], t);
        out.px[i + 2] = mix8(out.px[i + 2], b.px[i + 2], t);
        i += 4;
    }
    out
}

pub(crate) fn nearest(c: [u8; 3], centers: &[[u8; 3]]) -> usize {
    let mut best = 0;
    let mut best_d = f64::MAX;
    for (index, m) in centers.iter().enumerate() {
        let dr = f64::from(c[0]) - f64::from(m[0]);
        let dg = f64::from(c[1]) - f64::from(m[1]);
        let db = f64::from(c[2]) - f64::from(m[2]);
        let d = dr * dr + dg * dg + db * db;
        if d < best_d {
            best = index;
            best_d = d;
        }
    }
    best
}

pub(crate) fn dominant(src: &Plate, k: usize) -> Vec<[u8; 3]> {
    if src.w == 0 || src.h == 0 || k == 0 {
        return Vec::new();
    }
    let total = src.w * src.h;
    let step = if total > PALETTE_SAMPLES {
        total / PALETTE_SAMPLES + 1
    } else {
        1
    };
    let mut pool: Vec<[u8; 3]> = Vec::with_capacity(PALETTE_SAMPLES.min(total));
    let mut index = 0;
    while index < total {
        let c = src.at(index % src.w, index / src.w);
        pool.push([c[0], c[1], c[2]]);
        index += step;
    }
    if pool.is_empty() {
        return Vec::new();
    }
    let k = k.min(pool.len());
    let seed = (pool.len() as u64)
        .wrapping_mul(u64::from(PALETTE_SEED))
        .wrapping_add(17);
    let mut rng = Rand::new(seed, PALETTE_PATTERN);
    let mut centers: Vec<[u8; 3]> = (0..k).map(|_| pool[rng.below(pool.len())]).collect();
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
            let n = *count as u64;
            centers[slot] = [
                (sums[slot][0] / n) as u8,
                (sums[slot][1] / n) as u8,
                (sums[slot][2] / n) as u8,
            ];
        }
    }
    let mut order: Vec<usize> = (0..k).filter(|slot| counts[*slot] > 0).collect();
    order.sort_by(|a, b| counts[*b].cmp(&counts[*a]));
    order.into_iter().map(|slot| centers[slot]).collect()
}

pub(crate) fn quantize(src: &Plate, k: usize) -> Plate {
    let centers = dominant(src, k);
    if centers.is_empty() {
        return src.clone();
    }
    let mut out = src.clone();
    let mut i = 0;
    let len = out.px.len();
    while i + 3 < len {
        let c = [out.px[i], out.px[i + 1], out.px[i + 2]];
        let hit = centers[nearest(c, &centers)];
        out.px[i] = hit[0];
        out.px[i + 1] = hit[1];
        out.px[i + 2] = hit[2];
        i += 4;
    }
    out
}

pub(crate) fn luma(c: [u8; 4]) -> f64 {
    0.299 * f64::from(c[0]) + 0.587 * f64::from(c[1]) + 0.114 * f64::from(c[2])
}

pub(crate) fn block_avg(src: &Plate, x0: usize, y0: usize, bw: usize, bh: usize) -> [u8; 4] {
    let mut sr = 0.0;
    let mut sg = 0.0;
    let mut sb = 0.0;
    let mut n = 0.0;
    for y in y0..(y0 + bh).min(src.h) {
        for x in x0..(x0 + bw).min(src.w) {
            let c = src.at(x, y);
            sr += f64::from(c[0]);
            sg += f64::from(c[1]);
            sb += f64::from(c[2]);
            n += 1.0;
        }
    }
    if n == 0.0 {
        return [0, 0, 0, 255];
    }
    [
        clamp8(sr / n),
        clamp8(sg / n),
        clamp8(sb / n),
        255,
    ]
}

pub(crate) fn box3(buf: &mut [[u8; 4]], w: usize, h: usize) {
    if w < 3 || h < 3 {
        return;
    }
    let src = buf.to_vec();
    for y in 0..h {
        for x in 0..w {
            let (mut sr, mut sg, mut sb) = (0.0, 0.0, 0.0);
            for dy in -1_i64..=1 {
                for dx in -1_i64..=1 {
                    let px = (x as i64 + dx).clamp(0, w as i64 - 1) as usize;
                    let py = (y as i64 + dy).clamp(0, h as i64 - 1) as usize;
                    let c = src[py * w + px];
                    sr += f64::from(c[0]);
                    sg += f64::from(c[1]);
                    sb += f64::from(c[2]);
                }
            }
            buf[y * w + x] = [clamp8(sr / 9.0), clamp8(sg / 9.0), clamp8(sb / 9.0), 255];
        }
    }
}

pub(crate) fn buf_sample(buf: &[[u8; 4]], w: usize, h: usize, fx: f64, fy: f64) -> [u8; 4] {
    let fx = fx.clamp(0.0, w as f64 - 1.0);
    let fy = fy.clamp(0.0, h as f64 - 1.0);
    let x0 = fx as usize;
    let y0 = fy as usize;
    let tx = fx - x0 as f64;
    let ty = fy - y0 as f64;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let mut out = [255_u8; 4];
    for channel in 0..3 {
        let lo = mix8(buf[y0 * w + x0][channel], buf[y0 * w + x1][channel], tx);
        let hi = mix8(buf[y1 * w + x0][channel], buf[y1 * w + x1][channel], tx);
        out[channel] = mix8(lo, hi, ty);
    }
    out
}

pub(crate) fn sample_gray(buf: &[u8], w: usize, h: usize, fx: f64, fy: f64) -> u8 {
    let fx = fx.clamp(0.0, w as f64 - 1.0);
    let fy = fy.clamp(0.0, h as f64 - 1.0);
    let x0 = fx as usize;
    let y0 = fy as usize;
    let tx = fx - x0 as f64;
    let ty = fy - y0 as f64;
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let lo = mix8(buf[y0 * w + x0], buf[y0 * w + x1], tx);
    let hi = mix8(buf[y1 * w + x0], buf[y1 * w + x1], tx);
    mix8(lo, hi, ty)
}
