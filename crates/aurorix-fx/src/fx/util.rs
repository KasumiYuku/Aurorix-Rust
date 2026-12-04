use crate::plate::Plate;

#[inline(always)]
pub fn clamp8(value: f64) -> u8 {
    let value = value.clamp(0.0, 255.0);
    value as u8
}

#[inline(always)]
pub fn luma(color: [u8; 4]) -> f64 {
    0.299 * f64::from(color[0]) + 0.587 * f64::from(color[1]) + 0.114 * f64::from(color[2])
}

#[inline(always)]
pub fn scale_i(value: i64, amount: f64) -> i64 {
    (value as f64 * amount).round() as i64
}

#[inline(always)]
pub fn shift(x: usize, delta: i64, limit: usize) -> usize {
    let value = x as i64 + delta;
    value.clamp(0, limit as i64 - 1) as usize
}

#[inline(always)]
pub fn blend(base: [u8; 4], top: [u8; 4], t: f64) -> [u8; 4] {
    let weight = (t.clamp(0.0, 1.0) * 256.0) as u32;
    let keep = 256 - weight;
    [
        (((u32::from(base[0]) * keep) + (u32::from(top[0]) * weight)) >> 8) as u8,
        (((u32::from(base[1]) * keep) + (u32::from(top[1]) * weight)) >> 8) as u8,
        (((u32::from(base[2]) * keep) + (u32::from(top[2]) * weight)) >> 8) as u8,
        base[3],
    ]
}

pub fn gray_of(src: &Plate) -> Vec<u8> {
    let mut out = vec![0_u8; src.len()];
    for y in 0..src.h {
        for x in 0..src.w {
            out[y * src.w + x] = clamp8(luma(src.at(x, y)));
        }
    }
    out
}

pub fn block_avg(src: &Plate, x0: usize, y0: usize, w: usize, h: usize) -> [u8; 4] {
    let x1 = (x0 + w.max(1)).min(src.w);
    let y1 = (y0 + h.max(1)).min(src.h);
    let mut sum = [0_u64; 4];
    let mut count = 0_u64;
    for y in y0..y1 {
        for x in x0..x1 {
            let color = src.at(x, y);
            sum[0] += u64::from(color[0]);
            sum[1] += u64::from(color[1]);
            sum[2] += u64::from(color[2]);
            sum[3] += u64::from(color[3]);
            count += 1;
        }
    }
    if count == 0 {
        return [0, 0, 0, 255];
    }
    [
        (sum[0] / count) as u8,
        (sum[1] / count) as u8,
        (sum[2] / count) as u8,
        (sum[3] / count) as u8,
    ]
}

pub fn box_blur(plate: &mut Plate, radius: usize) {
    if radius < 1 || plate.is_empty() {
        return;
    }
    let rad = radius + 1;
    let w = plate.w;
    let h = plate.h;
    let top = radius.min(h - 1);
    let mut ring = vec![[0_u8; 3]; rad];
    for x in 0..w {
        let (mut s0, mut s1, mut s2, mut n) = (0_i64, 0_i64, 0_i64, 0_i64);
        for y in 0..=top {
            let c = plate.at(x, y);
            s0 += i64::from(c[0]);
            s1 += i64::from(c[1]);
            s2 += i64::from(c[2]);
            n += 1;
        }
        for y in 0..h {
            let c = plate.at(x, y);
            ring[y % rad] = [c[0], c[1], c[2]];
            plate.put_rgb(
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
                let c = plate.at(x, y + radius + 1);
                s0 += i64::from(c[0]);
                s1 += i64::from(c[1]);
                s2 += i64::from(c[2]);
                n += 1;
            }
        }
    }
    let left = radius.min(w - 1);
    for y in 0..h {
        let (mut s0, mut s1, mut s2, mut n) = (0_i64, 0_i64, 0_i64, 0_i64);
        for x in 0..=left {
            let c = plate.at(x, y);
            s0 += i64::from(c[0]);
            s1 += i64::from(c[1]);
            s2 += i64::from(c[2]);
            n += 1;
        }
        for x in 0..w {
            let c = plate.at(x, y);
            ring[x % rad] = [c[0], c[1], c[2]];
            plate.put_rgb(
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
                let c = plate.at(x + radius + 1, y);
                s0 += i64::from(c[0]);
                s1 += i64::from(c[1]);
                s2 += i64::from(c[2]);
                n += 1;
            }
        }
    }
}

pub fn shuffle_permutation(rng: &mut StdRngSource, len: usize) -> Vec<usize> {
    let mut perm: Vec<usize> = (0..len).collect();
    for index in (1..len).rev() {
        let swap = rng.below(index + 1);
        perm.swap(index, swap);
    }
    perm
}

pub type StdRngSource = rand::rngs::StdRng;

pub trait Pick {
    fn below(&mut self, limit: usize) -> usize;
}

impl Pick for rand::rngs::StdRng {
    fn below(&mut self, limit: usize) -> usize {
        use rand::Rng;
        if limit == 0 {
            return 0;
        }
        self.gen_range(0..limit)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_blur_preserves_flat_color() {
        let mut plate = Plate::filled(16, 16, [40, 80, 120, 255]);
        box_blur(&mut plate, 3);
        assert_eq!(plate.at(8, 8), [40, 80, 120, 255]);
        assert_eq!(plate.at(0, 0), [40, 80, 120, 255]);
    }

    #[test]
    fn box_blur_spreads_an_impulse() {
        let mut plate = Plate::filled(9, 9, [0, 0, 0, 255]);
        plate.put(4, 4, [255, 255, 255, 255]);
        box_blur(&mut plate, 1);
        let center = plate.at(4, 4);
        assert!(center[0] > 0 && center[0] < 255);
        assert!(plate.at(4, 5)[0] > 0);
    }

    #[test]
    fn block_avg_matches_uniform_input() {
        let plate = Plate::filled(8, 8, [10, 20, 30, 255]);
        assert_eq!(block_avg(&plate, 2, 2, 4, 4), [10, 20, 30, 255]);
    }

    #[test]
    fn permutation_is_bijective() {
        use rand::SeedableRng;
        let mut rng = rand::rngs::StdRng::seed_from_u64(7);
        let perm = shuffle_permutation(&mut rng, 17);
        let mut sorted = perm.clone();
        sorted.sort_unstable();
        assert_eq!(sorted, (0..17).collect::<Vec<usize>>());
    }
}

pub fn blur_u8(buf: &mut [u8], w: usize, h: usize, radius: usize) {
    if radius < 1 || w == 0 || h == 0 {
        return;
    }
    let mut stage = vec![0_u8; buf.len()];
    for y in 0..h {
        let base = y * w;
        for x in 0..w {
            let from = x.saturating_sub(radius);
            let to = (x + radius).min(w - 1);
            let mut sum = 0_u32;
            for offset in from..=to {
                sum += u32::from(buf[base + offset]);
            }
            stage[base + x] = (sum / (to - from + 1) as u32) as u8;
        }
    }
    for x in 0..w {
        for y in 0..h {
            let from = y.saturating_sub(radius);
            let to = (y + radius).min(h - 1);
            let mut sum = 0_u32;
            for offset in from..=to {
                sum += u32::from(stage[offset * w + x]);
            }
            buf[y * w + x] = (sum / (to - from + 1) as u32) as u8;
        }
    }
}
