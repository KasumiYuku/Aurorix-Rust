pub(crate) const PCG_MUL_HI: u64 = 2_549_297_995_355_413_924;

pub(crate) const PCG_MUL_LO: u64 = 4_865_540_595_714_422_341;

pub(crate) const PCG_INC_HI: u64 = 6_364_136_223_846_793_005;

pub(crate) const PCG_INC_LO: u64 = 1_442_695_040_888_963_407;

pub(crate) struct Rand {
    lo: u64,
    hi: u64,
}

impl Rand {
    pub(crate) fn new(seed: u64, pattern: u64) -> Self {
        Self {
            lo: seed,
            hi: pattern | 1,
        }
    }

    pub(crate) fn next_u64(&mut self) -> u64 {
        let wide = u128::from(self.lo) * u128::from(PCG_MUL_LO);
        let mut hi = (wide >> 64) as u64;
        let mut lo = wide as u64;
        hi = hi
            .wrapping_add(self.hi.wrapping_mul(PCG_MUL_LO))
            .wrapping_add(self.lo.wrapping_mul(PCG_MUL_HI));
        let (next, carry) = lo.overflowing_add(PCG_INC_LO);
        lo = next;
        hi = hi.wrapping_add(PCG_INC_HI).wrapping_add(u64::from(carry));
        self.lo = lo;
        self.hi = hi;
        (lo ^ (lo >> 58)).rotate_right(5) ^ hi
    }

    pub(crate) fn unit(&mut self) -> f64 {
        ((self.next_u64() >> 11) as f64) / ((1_u64 << 53) as f64)
    }

    pub(crate) fn below(&mut self, n: usize) -> usize {
        if n == 0 {
            return 0;
        }
        let wide = u128::from(self.next_u64()) * (n as u128);
        ((wide >> 64) as usize).min(n - 1)
    }

    pub(crate) fn perm(&mut self, n: usize) -> Vec<usize> {
        let mut out: Vec<usize> = (0..n).collect();
        for i in 1..n {
            let j = self.below(i + 1);
            out.swap(i, j);
        }
        out
    }
}
