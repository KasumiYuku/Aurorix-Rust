use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use aurorix_core::Scene;
use dashmap::DashMap;
use tokio::sync::{Mutex, Semaphore, SemaphorePermit};

use crate::upload::MediaResult;

pub const SEND_DEADLINE: Duration = Duration::from_secs(20);

pub const MESSAGE_TIMEOUT: Duration = Duration::from_secs(8);

pub const UPLOAD_TIMEOUT_FLOOR: Duration = Duration::from_secs(5);

pub const UPLOAD_RATE_FLOOR: usize = 128 << 10;

pub const SEND_MAX_ATTEMPTS: u32 = 4;

pub const BACKOFF_BASE: Duration = Duration::from_millis(250);

pub const BACKOFF_CAP: Duration = Duration::from_secs(4);

pub const CONNECT_TIMEOUT: Duration = Duration::from_secs(4);

pub const TCP_KEEPALIVE: Duration = Duration::from_secs(60);

pub const POOL_IDLE_TIMEOUT: Duration = Duration::from_secs(90);

pub const POOL_MAX_IDLE_PER_HOST: usize = 32;

pub const OUTBOUND_CONCURRENCY: usize = 64;

pub const PUSH_CONCURRENCY: usize = 8;

pub const FILE_INFO_CAPACITY: usize = 512;

pub const FILE_INFO_MARGIN_SECONDS: i64 = 60;

pub const FILE_INFO_MIN_TTL_SECONDS: i64 = 120;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Priority {
    Passive,
    Push,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Deadline {
    end: Instant,
}

impl Deadline {
    pub fn after(budget: Duration) -> Self {
        Self {
            end: Instant::now() + budget,
        }
    }

    pub fn at(end: Instant) -> Self {
        Self { end }
    }

    pub fn expired(self) -> bool {
        Instant::now() >= self.end
    }

    pub fn remaining(self) -> Duration {
        self.end.saturating_duration_since(Instant::now())
    }

    pub fn cap(self, wanted: Duration) -> Duration {
        let left = self.remaining();
        if left.is_zero() {
            return wanted.min(Duration::from_millis(1));
        }
        wanted.min(left)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Backoff {
    pub base: Duration,
    pub cap: Duration,
}

impl Default for Backoff {
    fn default() -> Self {
        Self {
            base: BACKOFF_BASE,
            cap: BACKOFF_CAP,
        }
    }
}

impl Backoff {
    pub fn delay(&self, attempt: u32) -> Duration {
        let shift = attempt.min(16);
        let ceiling = self
            .base
            .saturating_mul(1u32 << shift)
            .min(self.cap)
            .max(Duration::from_millis(1));
        let span = ceiling.as_nanos() as u64;
        Duration::from_nanos(full_jitter(span))
    }
}

fn full_jitter(span: u64) -> u64 {
    if span == 0 {
        return 0;
    }
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.subsec_nanos() as u64)
        .unwrap_or(0);
    static TICK: AtomicU64 = AtomicU64::new(0);
    let tick = TICK.fetch_add(1, Ordering::Relaxed);
    splitmix64(nanos ^ tick.wrapping_mul(0x9E37_79B9_7F4A_7C15)) % span
}

fn splitmix64(seed: u64) -> u64 {
    let mut state = seed.wrapping_add(0x9E37_79B9_7F4A_7C15);
    state = (state ^ (state >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    state = (state ^ (state >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    state ^ (state >> 31)
}

#[derive(Debug)]
pub struct OutboundGate {
    slots: Semaphore,
    push_slots: Semaphore,
}

impl Default for OutboundGate {
    fn default() -> Self {
        Self::new(OUTBOUND_CONCURRENCY, PUSH_CONCURRENCY)
    }
}

impl OutboundGate {
    pub fn new(slots: usize, push_slots: usize) -> Self {
        let slots = slots.max(1);
        Self {
            slots: Semaphore::new(slots),
            push_slots: Semaphore::new(push_slots.clamp(1, slots)),
        }
    }

    pub async fn acquire(&self, priority: Priority) -> GatePermit<'_> {
        match priority {
            Priority::Passive => GatePermit::Passive(self.slots.acquire().await.expect("出站闸门存活")),
            Priority::Push => {
                let push = self
                    .push_slots
                    .acquire()
                    .await
                    .expect("主动推送闸门存活");
                let slot = self.slots.acquire().await.expect("出站闸门存活");
                GatePermit::Push { _push: push, _slot: slot }
            }
        }
    }

    pub fn available(&self) -> usize {
        self.slots.available_permits()
    }
}

#[derive(Debug)]
pub enum GatePermit<'a> {
    Passive(SemaphorePermit<'a>),
    Push {
        _push: SemaphorePermit<'a>,
        _slot: SemaphorePermit<'a>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct FileKey {
    scene: Scene,
    target: Arc<str>,
    digest: [u8; 16],
}

impl FileKey {
    pub fn new(scene: Scene, target: &str, digest: [u8; 16]) -> Self {
        Self {
            scene,
            target: Arc::from(target),
            digest,
        }
    }

    pub fn scene(&self) -> Scene {
        self.scene
    }

    pub fn target(&self) -> &str {
        &self.target
    }

    pub fn digest(&self) -> [u8; 16] {
        self.digest
    }
}

#[derive(Debug, Clone)]
struct Cached {
    result: MediaResult,
    expires_at: Instant,
}

#[derive(Debug)]
pub struct FileGate<'a> {
    cache: &'a FileInfoCache,
    key: FileKey,
    lock: Arc<Mutex<()>>,
    leader: bool,
}

impl FileGate<'_> {
    pub async fn hold(&self) -> tokio::sync::MutexGuard<'_, ()> {
        self.lock.lock().await
    }
}

impl Drop for FileGate<'_> {
    fn drop(&mut self) {
        if self.leader {
            self.cache.release(&self.key, &self.lock);
        }
    }
}

#[derive(Debug)]
pub struct FileInfoCache {
    entries: DashMap<FileKey, Cached>,
    inflight: DashMap<FileKey, Arc<Mutex<()>>>,
    capacity: usize,
}

impl Default for FileInfoCache {
    fn default() -> Self {
        Self::new(FILE_INFO_CAPACITY)
    }
}

impl FileInfoCache {
    pub fn new(capacity: usize) -> Self {
        Self {
            entries: DashMap::new(),
            inflight: DashMap::new(),
            capacity: capacity.max(1),
        }
    }

    pub fn lookup(&self, key: &FileKey) -> Option<MediaResult> {
        let entry = self.entries.get(key)?;
        if entry.expires_at <= Instant::now() {
            drop(entry);
            self.entries.remove(key);
            return None;
        }
        Some(entry.result.clone())
    }

    pub fn store(&self, key: FileKey, result: MediaResult) {
        let window = result.ttl - FILE_INFO_MARGIN_SECONDS;
        if window < FILE_INFO_MIN_TTL_SECONDS || result.file_info.is_empty() {
            return;
        }
        if self.entries.len() >= self.capacity {
            self.evict();
        }
        let expires_at = Instant::now() + Duration::from_secs(window as u64);
        self.entries.insert(key, Cached { result, expires_at });
    }

    pub async fn gate(&self, key: &FileKey) -> FileGate<'_> {
        let (lock, leader) = match self.inflight.get(key) {
            Some(entry) => (Arc::clone(entry.value()), false),
            None => {
                let created = Arc::new(Mutex::new(()));
                let entry = self
                    .inflight
                    .entry(key.clone())
                    .or_insert_with(|| Arc::clone(&created));
                let leader = Arc::ptr_eq(entry.value(), &created);
                (Arc::clone(entry.value()), leader)
            }
        };
        FileGate {
            cache: self,
            key: key.clone(),
            lock,
            leader,
        }
    }

    fn release(&self, key: &FileKey, lock: &Arc<Mutex<()>>) {
        self.inflight
            .remove_if(key, |_, held| Arc::ptr_eq(held, lock));
    }

    pub fn len(&self) -> usize {
        self.entries.len()
    }

    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    pub fn clear(&self) {
        self.entries.clear();
        self.inflight.clear();
    }

    fn evict(&self) {
        let now = Instant::now();
        self.entries.retain(|_, entry| entry.expires_at > now);
        while self.entries.len() >= self.capacity {
            let victim = self.entries.iter().next().map(|entry| entry.key().clone());
            let Some(victim) = victim else {
                break;
            };
            self.entries.remove(&victim);
        }
    }
}

pub fn upload_timeout(size: usize) -> Duration {
    let seconds = (size / UPLOAD_RATE_FLOOR).max(1) as u64;
    Duration::from_secs(seconds).max(UPLOAD_TIMEOUT_FLOOR)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::time::timeout;

    #[test]
    fn deadline_caps_the_wanted_timeout() {
        let deadline = Deadline::after(Duration::from_millis(30));
        let capped = deadline.cap(Duration::from_secs(8));
        assert!(capped <= Duration::from_millis(31), "capped={capped:?}");
        let long = Deadline::after(Duration::from_secs(60));
        assert_eq!(long.cap(Duration::from_secs(8)), Duration::from_secs(8));
        assert!(!long.expired());
    }

    #[test]
    fn backoff_grows_to_the_cap_and_stays_inside_the_window() {
        let backoff = Backoff {
            base: Duration::from_millis(100),
            cap: Duration::from_millis(400),
        };
        for attempt in 0..8 {
            let ceiling = backoff
                .base
                .saturating_mul(1u32 << attempt.min(16))
                .min(backoff.cap);
            let delay = backoff.delay(attempt);
            assert!(delay <= ceiling, "attempt={attempt} delay={delay:?}");
        }
        let spread: Vec<u128> = (0..12).map(|_| backoff.delay(3).as_nanos()).collect();
        assert!(
            spread.iter().any(|left| *left != spread[0]),
            "全抖动必须产生不同的退避时长"
        );
    }

    #[test]
    fn file_cache_respects_ttl_and_target_isolation() {
        let cache = FileInfoCache::new(4);
        let digest = [7u8; 16];
        let group = FileKey::new(Scene::Group, "g1", digest);
        let c2c = FileKey::new(Scene::C2c, "g1", digest);
        assert_ne!(group, c2c, "群与单聊的 file_info 不能互通");
        assert!(cache.lookup(&group).is_none());

        let short = MediaResult {
            file_info: "short".to_string(),
            ttl: 60,
            ..MediaResult::default()
        };
        cache.store(group.clone(), short);
        assert!(cache.lookup(&group).is_none(), "ttl 不足以覆盖安全边际时不缓存");

        let usable = MediaResult {
            file_info: "long".to_string(),
            ttl: 3600,
            ..MediaResult::default()
        };
        cache.store(group.clone(), usable.clone());
        assert_eq!(cache.lookup(&group), Some(usable));
        assert!(cache.lookup(&c2c).is_none(), "别的目标不能命中");
    }

    #[test]
    fn file_cache_evicts_when_full() {
        let cache = FileInfoCache::new(2);
        for index in 0..5u8 {
            let key = FileKey::new(Scene::Group, "g", [index; 16]);
            cache.store(
                key,
                MediaResult {
                    file_info: format!("f{index}"),
                    ttl: 3600,
                    ..MediaResult::default()
                },
            );
        }
        assert!(cache.len() <= 2, "容量必须封顶: {}", cache.len());
        cache.clear();
        assert!(cache.is_empty());
    }

    #[test]
    fn same_key_shares_one_inflight_gate() {
        let cache = FileInfoCache::new(4);
        let key = FileKey::new(Scene::Group, "g1", [1u8; 16]);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .build()
            .expect("运行时");
        runtime.block_on(async {
            let leader = cache.gate(&key).await;
            let waiter = cache.gate(&key).await;
            assert!(
                Arc::ptr_eq(&leader.lock, &waiter.lock),
                "同键必须共用同一把单飞锁"
            );
            let stale = Arc::clone(&leader.lock);
            drop(leader);
            drop(waiter);
            assert!(
                cache.inflight.get(&key).is_none(),
                "领跑者离开后占位必须撤销"
            );
            let fresh = cache.gate(&key).await;
            assert!(!Arc::ptr_eq(&fresh.lock, &stale), "释放后必须重新占位");
        });
    }

    #[test]
    fn cancelled_leader_releases_the_inflight_slot() {
        let cache = FileInfoCache::new(4);
        let key = FileKey::new(Scene::Group, "g1", [3u8; 16]);
        let runtime = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .expect("运行时");
        runtime.block_on(async {
            let leader = cache.gate(&key).await;
            let guard = leader.hold().await;
            assert!(cache.inflight.get(&key).is_some());
            drop(guard);
            drop(leader);
            assert!(
                cache.inflight.get(&key).is_none(),
                "上传中被 cancel 也必须靠 Drop 撤销占位"
            );
            let next = cache.gate(&key).await;
            let _guard = timeout(Duration::from_millis(50), next.hold())
                .await
                .expect("后续等待者不能被永久挂起");
            assert!(cache.inflight.get(&key).is_some());
        });
    }

    #[test]
    fn upload_timeout_scales_with_size() {
        assert_eq!(upload_timeout(0), UPLOAD_TIMEOUT_FLOOR);
        assert_eq!(upload_timeout(1), UPLOAD_TIMEOUT_FLOOR);
        assert!(upload_timeout(4 << 20) >= Duration::from_secs(32));
    }

    #[test]
    fn gate_caps_push_below_the_global_pool() {
        let gate = OutboundGate::new(8, 2);
        assert_eq!(gate.available(), 8);
        let gate = OutboundGate::new(4, 99);
        assert_eq!(gate.available(), 4);
    }
}
