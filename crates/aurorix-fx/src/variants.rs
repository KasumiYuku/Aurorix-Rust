use crate::plate::Plate;
use crate::raster::*;
use crate::recipe::{
    VARIANT_COLOR, VARIANT_GLITCH, VARIANT_HUE, VARIANT_OUTLINE, VARIANT_POLAR, VARIANT_WARP,
};
use crate::rng::Rand;

pub const CHART_KEEP: f64 = 0.16;

pub const CHART_REVEAL: f64 = 0.62;

pub const CHART_TINT: u8 = 110;

pub(crate) fn variant_glitch(src: &Plate, amount: f64, rng: &mut Rand) -> Plate {
    if amount <= 0.0 {
        return src.clone();
    }
    let w = src.w;
    let h = src.h;
    let amp = 2 + (34.0 * rng.unit()) as i64;
    let count = 2 + rng.below(8);
    let mut bands: Vec<(usize, usize, i64)> = Vec::with_capacity(count);
    for _ in 0..count {
        let rows = 4 + rng.below((4_usize).max((h as f64 * 0.06) as usize));
        let y0 = rng.below((h.saturating_sub(rows)).max(1));
        let dx = ((rng.unit() * 2.0 - 1.0) * w as f64 * 0.22) as i64;
        bands.push((y0, rows, dx));
    }
    let mut out = src.clone();
    let dr = scale_int(rng.below((2 * amp + 1) as usize) as i64 - amp, amount);
    let db = -scale_int(rng.below((2 * amp + 1) as usize) as i64 - amp, amount);
    channel_shift(&mut out, dr, 0, db);
    for (y0, rows, dx) in bands {
        band_shift(&mut out, y0, rows, scale_int(dx, amount));
    }
    out
}

pub(crate) fn variant_ripple(src: &Plate, amount: f64, rng: &mut Rand) -> Plate {
    if amount <= 0.0 {
        return src.clone();
    }
    let w = src.w as f64;
    let h = src.h as f64;
    let cx = w * (0.35 + 0.30 * rng.unit());
    let cy = h * (0.35 + 0.30 * rng.unit());
    let amp = (0.05 + 0.09 * rng.unit()) * w * amount;
    let lambda = (0.15 + 0.25 * rng.unit()) * w;
    let bend = (0.5 + 1.1 * rng.unit()) * amount;
    let mut out = Plate::new(src.w, src.h);
    for y in 0..src.h {
        let fy = y as f64;
        for x in 0..src.w {
            let fx = x as f64;
            let mut sx = fx + amp * (std::f64::consts::TAU * fy / lambda).sin();
            let mut sy = fy + amp * (std::f64::consts::TAU * fx / lambda).cos();
            let (dx, dy) = (sx - cx, sy - cy);
            let dist = (dx * dx + dy * dy).sqrt();
            if dist > 0.0 {
                let factor = (dist / (w / 2.0)).powf(2.0 * bend);
                sx = cx + dx * factor;
                sy = cy + dy * factor;
            }
            out.put(x, y, src.sample(sx, sy));
        }
    }
    out
}

pub(crate) fn variant_kaleido(src: &Plate, amount: f64, rng: &mut Rand) -> Plate {
    if amount <= 0.0 {
        return src.clone();
    }
    let w = src.w as f64;
    let h = src.h as f64;
    let cx = w * (0.5 + (rng.unit() - 0.5) * 0.20);
    let cy = h * (0.5 + (rng.unit() - 0.5) * 0.20);
    let lobes = (3 + rng.below(6)) as f64;
    let seg = std::f64::consts::TAU / lobes;
    let r_max = (w - cx).max(cx).hypot((h - cy).max(cy));
    let mut out = Plate::new(src.w, src.h);
    for y in 0..src.h {
        let fy = y as f64;
        for x in 0..src.w {
            let fx = x as f64;
            let (dx, dy) = (fx - cx, fy - cy);
            let mut angle = dy.atan2(dx).rem_euclid(seg);
            if angle > seg / 2.0 {
                angle = seg - angle;
            }
            let u = (angle * lobes / std::f64::consts::TAU + 0.5) * w;
            let v = (dx * dx + dy * dy).sqrt() / r_max * h;
            out.put(
                x,
                y,
                src.sample(lerp(fx, u, amount), lerp(fy, v, amount)),
            );
        }
    }
    out
}

pub(crate) fn variant_shuffle(src: &Plate, amount: f64, rng: &mut Rand) -> Plate {
    if amount <= 0.0 {
        return src.clone();
    }
    let w = src.w;
    let h = src.h;
    let width = w as f64 / (8 + rng.below(9)) as f64;
    if width <= 0.0 {
        return src.clone();
    }
    let n = ((w as f64 / width).ceil() as usize).max(2);
    let perm = rng.perm(n);
    let mut out = Plate::new(w, h);
    for (dst, from) in perm.iter().enumerate() {
        let x0 = (dst as f64 * width) as usize;
        let x1 = (((dst + 1) as f64 * width) as usize).min(w);
        let origin = (*from as f64 * width) as usize;
        for x in x0..x1 {
            let target = (origin + x - x0).min(w - 1);
            let sx = lerp(x as f64, target as f64, amount);
            for y in 0..h {
                out.put(x, y, src.sample(sx, y as f64));
            }
        }
    }
    out
}

pub(crate) fn variant_outline(src: &Plate, amount: f64, rng: &mut Rand) -> Plate {
    if amount <= 0.0 {
        return src.clone();
    }
    let gain = 4.0 + 14.0 * rng.unit();
    let w = src.w;
    let h = src.h;
    let mut gray = vec![0_f64; w * h];
    for y in 0..h {
        for x in 0..w {
            let c = src.at(x, y);
            gray[y * w + x] = 0.299 * f64::from(c[0]) + 0.587 * f64::from(c[1]) + 0.114 * f64::from(c[2]);
        }
    }
    let mut lines = Plate::new(w, h);
    for y in 0..h {
        for x in 0..w {
            let gx = gray[y * w + (x + 1).min(w - 1)] - gray[y * w + x.saturating_sub(1)];
            let gy = gray[(y + 1).min(h - 1) * w + x] - gray[y.saturating_sub(1) * w + x];
            let line = 255 - i32::from(clamp8((gx * gx + gy * gy).sqrt() * gain));
            let value = line.clamp(0, 255) as u8;
            lines.put(x, y, [value, value, value, 255]);
        }
    }
    cross_fade(src, &lines, amount)
}

pub(crate) fn variant_hue(src: &Plate, amount: f64) -> Plate {
    if amount <= 0.0 {
        return src.clone();
    }
    let cos = (amount * std::f64::consts::PI).cos();
    let sin = (amount * std::f64::consts::PI).sin();
    let m: [f64; 9] = [
        0.213 + cos * 0.787 - sin * 0.213,
        0.715 - cos * 0.715 - sin * 0.715,
        0.072 - cos * 0.072 + sin * 0.928,
        0.213 - cos * 0.213 + sin * 0.143,
        0.715 + cos * 0.285 + sin * 0.140,
        0.072 - cos * 0.072 - sin * 0.283,
        0.213 - cos * 0.213 - sin * 0.787,
        0.715 - cos * 0.715 + sin * 0.715,
        0.072 + cos * 0.928 + sin * 0.072,
    ];
    let mut out = src.clone();
    let mut i = 0;
    let len = out.px.len();
    while i + 3 < len {
        let r = f64::from(out.px[i]);
        let g = f64::from(out.px[i + 1]);
        let b = f64::from(out.px[i + 2]);
        out.px[i] = clamp8(m[0] * r + m[1] * g + m[2] * b);
        out.px[i + 1] = clamp8(m[3] * r + m[4] * g + m[5] * b);
        out.px[i + 2] = clamp8(m[6] * r + m[7] * g + m[8] * b);
        i += 4;
    }
    out
}

#[derive(Clone, Copy)]
pub(crate) enum Shape {
    Skew {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        lean: f64,
    },
    Round {
        x: f64,
        y: f64,
        w: f64,
        h: f64,
        r: f64,
    },
}

impl Shape {
    fn bounds(&self) -> (f64, f64, f64, f64) {
        match *self {
            Shape::Skew { x, y, w, h, lean } => {
                let cut = lean.abs() * h / 2.0;
                (x - cut, y, x + w + cut, y + h)
            }
            Shape::Round { x, y, w, h, .. } => (x, y, x + w, y + h),
        }
    }

    fn contains(&self, px: f64, py: f64) -> bool {
        match *self {
            Shape::Skew { x, y, w, h, lean } => {
                if py < y || py >= y + h {
                    return false;
                }
                let shift = lean * (y + h / 2.0 - py);
                px >= x + shift && px < x + w + shift
            }
            Shape::Round { x, y, w, h, r } => {
                let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
                let nx = px.clamp(x + r, x + w - r);
                let ny = py.clamp(y + r, y + h - r);
                let dx = px - nx;
                let dy = py - ny;
                dx * dx + dy * dy <= r * r
            }
        }
    }
}

pub(crate) fn window(dst: &mut Plate, src: &Plate, amount: f64, tint: u8, shapes: &[Shape]) {
    if amount <= 0.0 {
        return;
    }
    let tint_mix = f64::from(tint) / 255.0;
    let w = dst.w;
    let h = dst.h;
    for shape in shapes {
        let (x0, y0, x1, y1) = shape.bounds();
        let xa = (x0.floor().max(0.0)) as usize;
        let ya = (y0.floor().max(0.0)) as usize;
        let xb = (x1.ceil().min(w as f64)) as usize;
        let yb = (y1.ceil().min(h as f64)) as usize;
        for y in ya..yb {
            for x in xa..xb {
                if !shape.contains(x as f64, y as f64) {
                    continue;
                }
                let mut c = src.at(x, y);
                if tint_mix > 0.0 {
                    for slot in c.iter_mut().take(3) {
                        *slot = mix8(*slot, 255, tint_mix);
                    }
                }
                let d = dst.at(x, y);
                dst.put(
                    x,
                    y,
                    [
                        mix8(d[0], c[0], amount),
                        mix8(d[1], c[1], amount),
                        mix8(d[2], c[2], amount),
                        d[3],
                    ],
                );
            }
        }
    }
}

pub(crate) fn variant_chart(src: &Plate, amount: f64, rng: &mut Rand) -> Plate {
    let w = src.w as f64;
    let h = src.h as f64;
    let mut out = Plate::new(src.w, src.h);
    for y in 0..src.h {
        for x in 0..src.w {
            let c = src.at(x, y);
            out.put(
                x,
                y,
                [
                    (f64::from(c[0]) * CHART_KEEP) as u8,
                    (f64::from(c[1]) * CHART_KEEP) as u8,
                    (f64::from(c[2]) * CHART_KEEP) as u8,
                    c[3],
                ],
            );
        }
    }
    let mut shapes: Vec<Shape> = Vec::new();
    let slabs = 2 + (2.0 * (1.0 - amount)).round() as usize;
    for _ in 0..slabs {
        let cx = w * (0.2 + 0.6 * rng.unit());
        let cy = h * (0.2 + 0.6 * rng.unit());
        let angle = std::f64::consts::PI * (0.15 + 0.7 * rng.unit());
        let length = w * (0.5 + 0.5 * rng.unit());
        let lean = angle.tan().clamp(-2.5, 2.5);
        shapes.push(Shape::Skew {
            x: cx - length / 2.0,
            y: cy,
            w: length,
            h: h * 0.004,
            lean,
        });
        let notes = 4 + (10.0 * (1.0 - amount)).round() as usize;
        for note in 0..notes {
            let t = (note as f64 + 0.5) / notes as f64;
            let px = cx + angle.cos() * (t - 0.5) * length;
            let py = cy + angle.sin() * (t - 0.5) * length;
            shapes.push(Shape::Round {
                x: px - w * 0.003,
                y: py - h * 0.015,
                w: w * 0.006,
                h: h * 0.030,
                r: 2.0,
            });
        }
    }
    let dots = 8 + (26.0 * (1.0 - amount)).round() as usize;
    for _ in 0..dots {
        let px = rng.unit() * w;
        let py = rng.unit() * h;
        let size = w * (0.005 + 0.006 * rng.unit());
        shapes.push(Shape::Round {
            x: px,
            y: py,
            w: size * 2.0,
            h: size * 2.0,
            r: size,
        });
    }
    window(&mut out, src, CHART_REVEAL, CHART_TINT, &shapes);
    out
}

pub(crate) fn wash_then_shuffle(src: &Plate, amount: f64, rng: &mut Rand) -> Plate {
    if amount <= 0.0 {
        return src.clone();
    }
    let colors = 4 + rng.below(8);
    let washed = cross_fade(src, &quantize(src, colors), amount);
    if amount > 0.35 {
        return variant_shuffle(&washed, amount, rng);
    }
    washed
}

pub(crate) fn variant_step(src: &Plate, variant: &str, amount: f64, rng: &mut Rand) -> Plate {
    match variant {
        VARIANT_GLITCH => variant_glitch(src, amount, rng),
        VARIANT_WARP => variant_ripple(src, amount, rng),
        VARIANT_COLOR => wash_then_shuffle(src, amount, rng),
        VARIANT_POLAR => variant_kaleido(src, amount, rng),
        VARIANT_OUTLINE => variant_outline(src, amount, rng),
        VARIANT_HUE => variant_hue(src, amount),
        _ => variant_chart(src, amount, rng),
    }
}
