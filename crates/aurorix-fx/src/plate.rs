pub const CHANNELS: usize = 4;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Plate {
    pub w: usize,
    pub h: usize,
    pub px: Vec<u8>,
}

impl Plate {
    pub fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            px: vec![0; w * h * CHANNELS],
        }
    }

    pub fn filled(w: usize, h: usize, color: [u8; 4]) -> Self {
        let mut plate = Self::new(w, h);
        plate.clear(color);
        plate
    }

    pub fn from_rgba(w: usize, h: usize, px: Vec<u8>) -> Self {
        let need = w * h * CHANNELS;
        let mut px = px;
        px.resize(need, 0);
        Self { w, h, px }
    }

    pub fn is_empty(&self) -> bool {
        self.w == 0 || self.h == 0
    }

    pub fn len(&self) -> usize {
        self.w * self.h
    }

    pub fn aspect(&self) -> f64 {
        if self.h == 0 {
            return 0.0;
        }
        self.w as f64 / self.h as f64
    }

    pub fn clear(&mut self, color: [u8; 4]) {
        for pixel in self.px.as_chunks_mut::<CHANNELS>().0 {
            pixel.copy_from_slice(&color);
        }
    }

    pub fn resize_to(&mut self, w: usize, h: usize) {
        if self.w == w && self.h == h {
            return;
        }
        self.w = w;
        self.h = h;
        self.px.clear();
        self.px.resize(w * h * CHANNELS, 0);
    }

    pub fn copy_from(&mut self, other: &Plate) {
        self.resize_to(other.w, other.h);
        self.px.copy_from_slice(&other.px);
    }

    #[inline(always)]
    pub fn at(&self, x: usize, y: usize) -> [u8; 4] {
        let offset = (y * self.w + x) * CHANNELS;
        [
            self.px[offset],
            self.px[offset + 1],
            self.px[offset + 2],
            self.px[offset + 3],
        ]
    }

    #[inline(always)]
    pub fn put(&mut self, x: usize, y: usize, color: [u8; 4]) {
        let offset = (y * self.w + x) * CHANNELS;
        self.px[offset..offset + CHANNELS].copy_from_slice(&color);
    }

    #[inline(always)]
    pub fn put_rgb(&mut self, x: usize, y: usize, r: u8, g: u8, b: u8) {
        let offset = (y * self.w + x) * CHANNELS;
        self.px[offset] = r;
        self.px[offset + 1] = g;
        self.px[offset + 2] = b;
    }

    #[inline(always)]
    pub fn sample(&self, fx: f64, fy: f64) -> [u8; 4] {
        if self.is_empty() {
            return [0, 0, 0, 255];
        }
        let max_x = self.w - 1;
        let max_y = self.h - 1;
        let x = fx.clamp(0.0, max_x as f64);
        let y = fy.clamp(0.0, max_y as f64);
        let x0 = x as usize;
        let y0 = y as usize;
        let x1 = if x0 < max_x { x0 + 1 } else { x0 };
        let y1 = if y0 < max_y { y0 + 1 } else { y0 };
        let tx = (((x - x0 as f64) * 256.0) as u32).min(256);
        let ty = (((y - y0 as f64) * 256.0) as u32).min(256);
        let itx = 256 - tx;
        let ity = 256 - ty;
        let top = y0 * self.w;
        let bottom = y1 * self.w;
        let px = &self.px;
        let left_top = (top + x0) * CHANNELS;
        let right_top = (top + x1) * CHANNELS;
        let left_bottom = (bottom + x0) * CHANNELS;
        let right_bottom = (bottom + x1) * CHANNELS;
        let mut out = [0_u8; 4];
        for channel in 0..CHANNELS {
            let up_left = u32::from(px[left_top + channel]) * itx;
            let up_right = u32::from(px[right_top + channel]) * tx;
            let low_left = u32::from(px[left_bottom + channel]) * itx;
            let low_right = u32::from(px[right_bottom + channel]) * tx;
            let up = up_left + up_right;
            let low = low_left + low_right;
            out[channel] = ((up * ity + low * ty) >> 16) as u8;
        }
        out
    }

    pub fn row(&self, y: usize) -> &[u8] {
        let start = y * self.w * CHANNELS;
        &self.px[start..start + self.w * CHANNELS]
    }

    pub fn row_mut(&mut self, y: usize) -> &mut [u8] {
        let start = y * self.w * CHANNELS;
        let end = start + self.w * CHANNELS;
        &mut self.px[start..end]
    }
}

pub struct Canvas {
    first: Plate,
    second: Plate,
    front_is_first: bool,
}

impl Canvas {
    pub fn new(w: usize, h: usize) -> Self {
        Self {
            first: Plate::new(w, h),
            second: Plate::new(w, h),
            front_is_first: true,
        }
    }

    pub fn dims(&self) -> (usize, usize) {
        (self.first.w, self.first.h)
    }

    pub fn ensure(&mut self, w: usize, h: usize) {
        self.first.resize_to(w, h);
        self.second.resize_to(w, h);
        self.front_is_first = true;
    }

    pub fn front(&self) -> &Plate {
        if self.front_is_first {
            &self.first
        } else {
            &self.second
        }
    }

    pub fn back(&mut self) -> &mut Plate {
        if self.front_is_first {
            &mut self.second
        } else {
            &mut self.first
        }
    }

    pub fn split(&mut self) -> (&Plate, &mut Plate) {
        let Self {
            first,
            second,
            front_is_first,
        } = self;
        if *front_is_first {
            (&*first, &mut *second)
        } else {
            (&*second, &mut *first)
        }
    }

    pub fn swap(&mut self) {
        self.front_is_first = !self.front_is_first;
    }

    pub fn seed(&mut self, source: &Plate) {
        self.ensure(source.w, source.h);
        if self.front_is_first {
            self.first.copy_from(source);
        } else {
            self.second.copy_from(source);
        }
    }

    pub fn take(self) -> Plate {
        if self.front_is_first {
            self.first
        } else {
            self.second
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_hits_exact_pixels() {
        let mut plate = Plate::new(2, 2);
        plate.put(0, 0, [10, 20, 30, 255]);
        plate.put(1, 0, [40, 50, 60, 255]);
        plate.put(0, 1, [70, 80, 90, 255]);
        plate.put(1, 1, [100, 110, 120, 255]);
        assert_eq!(plate.sample(0.0, 0.0), [10, 20, 30, 255]);
        assert_eq!(plate.sample(1.0, 1.0), [100, 110, 120, 255]);
        let middle = plate.sample(0.5, 0.5);
        assert!((middle[0] as i32 - 55).abs() <= 1);
    }

    #[test]
    fn canvas_ping_pong_keeps_both_buffers() {
        let mut canvas = Canvas::new(4, 3);
        assert_eq!(canvas.front().w, 4);
        canvas.back().clear([1, 2, 3, 255]);
        canvas.swap();
        assert_eq!(canvas.front().at(0, 0), [1, 2, 3, 255]);
        let (front, back) = canvas.split();
        assert_eq!(front.at(0, 0), [1, 2, 3, 255]);
        back.clear([9, 9, 9, 255]);
        canvas.swap();
        assert_eq!(canvas.front().at(0, 0), [9, 9, 9, 255]);
        let taken = canvas.take();
        assert_eq!(taken.at(0, 0), [9, 9, 9, 255]);
    }

    #[test]
    fn canvas_ensure_reallocates_only_on_change() {
        let mut canvas = Canvas::new(4, 4);
        let before = canvas.front().px.capacity();
        canvas.ensure(4, 4);
        assert_eq!(canvas.front().px.capacity(), before);
        canvas.ensure(8, 8);
        assert_eq!(canvas.dims(), (8, 8));
        assert_eq!(canvas.front().px.len(), 8 * 8 * CHANNELS);
    }
}
