use std::sync::atomic::{AtomicU64, Ordering};

use dashmap::DashMap;

pub const SESSIONS_MAX: usize = 4096;

const TAIL: usize = 4;

const MAX_SKIP: usize = 8;

const ROUNDS: u64 = 4;

struct Slot {
    seed: u64,
    cursor: u32,
    len: u32,
    tail: [u64; TAIL],
    tail_pos: usize,
    last_used: u64,
    guard: bool,
}

impl Slot {
    fn new(len: u32, last_used: u64) -> Self {
        Self {
            seed: rand::random(),
            cursor: 0,
            len,
            tail: [u64::MAX; TAIL],
            tail_pos: 0,
            last_used,
            guard: false,
        }
    }

    fn reset(&mut self, len: u32) {
        self.seed = rand::random();
        self.cursor = 0;
        self.len = len;
        self.guard = true;
    }

    fn rotate(&mut self) {
        self.seed = rand::random();
        self.cursor = 0;
        self.guard = true;
    }

    fn holds(&self, tag: u64) -> bool {
        let keep = (self.len as usize).saturating_sub(1).min(TAIL);
        for step in 1..=keep {
            let index = (self.tail_pos + TAIL - step) % TAIL;
            if self.tail[index] == tag {
                return true;
            }
        }
        false
    }

    fn remember(&mut self, tag: u64) {
        self.tail[self.tail_pos] = tag;
        self.tail_pos = (self.tail_pos + 1) % TAIL;
    }
}

pub struct FairDeck {
    sessions: DashMap<String, Slot>,
    clock: AtomicU64,
}

impl Default for FairDeck {
    fn default() -> Self {
        Self::new()
    }
}

impl FairDeck {
    pub fn new() -> Self {
        Self {
            sessions: DashMap::new(),
            clock: AtomicU64::new(0),
        }
    }

    pub fn sessions(&self) -> usize {
        self.sessions.len()
    }

    pub fn draw(&self, session: &str, tags: &[u64]) -> Option<usize> {
        let len = tags.len();
        if len == 0 {
            return None;
        }
        if len == 1 {
            return Some(0);
        }
        let now = self.clock.fetch_add(1, Ordering::Relaxed);
        if self.sessions.len() >= SESSIONS_MAX && !self.sessions.contains_key(session) {
            self.evict();
        }
        let mut entry = self
            .sessions
            .entry(session.to_string())
            .or_insert_with(|| Slot::new(len as u32, now));
        let slot = entry.value_mut();
        slot.last_used = now;
        if slot.len as usize != len {
            slot.reset(len as u32);
        }
        if slot.cursor as usize >= len {
            slot.rotate();
        }
        let mut candidate = walk(slot.seed, slot.cursor, len);
        slot.cursor += 1;
        if slot.guard {
            slot.guard = false;
            let mut steps = 1;
            while slot.holds(tags[candidate]) && steps < MAX_SKIP {
                if slot.cursor as usize >= len {
                    break;
                }
                candidate = walk(slot.seed, slot.cursor, len);
                slot.cursor += 1;
                steps += 1;
            }
        }
        slot.remember(tags[candidate]);
        Some(candidate)
    }

    fn evict(&self) {
        let victim = self
            .sessions
            .iter()
            .min_by_key(|entry| entry.value().last_used)
            .map(|entry| entry.key().clone());
        if let Some(key) = victim {
            self.sessions.remove(&key);
        }
    }
}

pub fn tag(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

fn walk(seed: u64, index: u32, len: usize) -> usize {
    let mut x = feistel(seed, u64::from(index), len);
    while x >= len as u64 {
        x = feistel(seed, x, len);
    }
    x as usize
}

fn feistel(seed: u64, x: u64, len: usize) -> u64 {
    let halves = halves_for(len);
    let mask = (1u64 << halves) - 1;
    let mut left = x >> halves;
    let mut right = x & mask;
    for round in 0..ROUNDS {
        let mixed = splitmix(seed ^ round.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ right) & mask;
        let next = left ^ mixed;
        left = right;
        right = next;
    }
    ((left & mask) << halves) | (right & mask)
}

fn halves_for(len: usize) -> u32 {
    let bits = usize::BITS - (len - 1).leading_zeros();
    bits.div_ceil(2)
}

fn splitmix(mut value: u64) -> u64 {
    value = value.wrapping_add(0x9E37_79B9_7F4A_7C15);
    value = (value ^ (value >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    value = (value ^ (value >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    value ^ (value >> 31)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tags(len: usize) -> Vec<u64> {
        (0..len as u64).map(|index| splitmix(index)).collect()
    }

    #[test]
    fn one_round_covers_every_element_exactly_once() {
        for len in [1_usize, 2, 3, 7, 16, 17, 59, 349, 570] {
            let deck = FairDeck::new();
            let pool = tags(len);
            let mut seen: Vec<usize> = (0..len)
                .map(|_| deck.draw("s", &pool).expect("有池子就该抽得出"))
                .collect();
            seen.sort_unstable();
            assert_eq!(seen, (0..len).collect::<Vec<_>>(), "N={len} 不是双射");
        }
    }

    #[test]
    fn neighbours_never_repeat_across_rounds_and_resizes() {
        for len in [2_usize, 7, 59, 349] {
            let deck = FairDeck::new();
            let pool = tags(len);
            let mut last: Option<usize> = None;
            for step in 0..len * 3 {
                let pool = if step == len * 2 {
                    tags(len + 5)
                } else {
                    pool.clone()
                };
                let index = deck.draw("s", &pool).expect("抽得出");
                if let Some(previous) = last {
                    assert_ne!(index, previous, "N={len} step={step} 相邻重题");
                }
                last = Some(index);
            }
        }
    }

    #[test]
    fn first_draw_is_uniform_across_seeds() {
        let len = 349_usize;
        let buckets = 10_usize;
        let mut counts = vec![0_usize; buckets];
        let rounds = 100_000_u64;
        for round in 0..rounds {
            let seed = splitmix(round);
            let index = walk(seed, 0, len);
            counts[index * buckets / len] += 1;
        }
        let expected = rounds as usize / buckets;
        for (bucket, count) in counts.iter().enumerate() {
            let drift = (*count as f64 - expected as f64).abs() / expected as f64;
            assert!(drift < 0.05, "第 {bucket} 档偏移 {drift:.3}");
        }
    }

    #[test]
    fn sessions_are_bounded() {
        let deck = FairDeck::new();
        let pool = tags(8);
        for index in 0..SESSIONS_MAX + 100 {
            deck.draw(&format!("s{index}"), &pool);
        }
        assert!(deck.sessions() <= SESSIONS_MAX);
    }

    #[test]
    fn empty_pool_yields_nothing() {
        let deck = FairDeck::new();
        assert_eq!(deck.draw("s", &[]), None);
        assert_eq!(deck.draw("s", &[7]), Some(0));
    }
}
