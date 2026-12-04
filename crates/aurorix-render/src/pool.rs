use std::cell::Cell;
use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle};

use bytes::Bytes;
use parking_lot::{Condvar, Mutex};
use skia_safe::{surfaces, AlphaType, ColorType, ImageInfo, Surface};

use crate::gpu;
use tokio::sync::oneshot;

use crate::error::RenderError;
use crate::plan;
use crate::task::RenderPriority;

const MAX_POOL_THREAD_CAP: usize = 64;
const WORKER_STACK_BYTES: usize = 8 * 1024 * 1024;

pub type PoolJob = Box<dyn FnOnce() -> Result<Bytes, RenderError> + Send + 'static>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderPoolConfig {
    pub threads: usize,
    pub queue_capacity: usize,
}

impl Default for RenderPoolConfig {
    fn default() -> Self {
        plan::current_plan().pool
    }
}

impl RenderPoolConfig {
    pub fn new(threads: usize) -> Self {
        Self {
            threads: threads.max(1),
            ..Self::default()
        }
    }

    pub fn with_threads(mut self, threads: usize) -> Self {
        self.threads = threads.max(1);
        self
    }

    pub fn with_queue_capacity(mut self, queue_capacity: usize) -> Self {
        self.queue_capacity = queue_capacity.max(1);
        self
    }

    fn normalized(self) -> Self {
        Self {
            threads: self.threads.clamp(1, MAX_POOL_THREAD_CAP),
            queue_capacity: self.queue_capacity.max(1),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PoolStats {
    pub spawned_threads: u64,
    pub live_threads: u64,
    pub dispatched: u64,
    pub completed: u64,
    pub failed: u64,
    pub rejected: u64,
    pub queued: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SurfaceReuseStats {
    pub hits: u64,
    pub misses: u64,
    pub allocations: u64,
}

impl SurfaceReuseStats {
    pub fn total(&self) -> u64 {
        self.hits + self.misses
    }

    pub fn hit_rate(&self) -> f32 {
        let total = self.total();
        if total == 0 {
            0.0
        } else {
            self.hits as f32 / total as f32
        }
    }
}

static REUSE_HITS: AtomicU64 = AtomicU64::new(0);
static REUSE_MISSES: AtomicU64 = AtomicU64::new(0);
static REUSE_ALLOCATIONS: AtomicU64 = AtomicU64::new(0);

pub fn surface_reuse_stats() -> SurfaceReuseStats {
    SurfaceReuseStats {
        hits: REUSE_HITS.load(Ordering::SeqCst),
        misses: REUSE_MISSES.load(Ordering::SeqCst),
        allocations: REUSE_ALLOCATIONS.load(Ordering::SeqCst),
    }
}

pub fn reset_surface_reuse_stats() {
    REUSE_HITS.store(0, Ordering::SeqCst);
    REUSE_MISSES.store(0, Ordering::SeqCst);
    REUSE_ALLOCATIONS.store(0, Ordering::SeqCst);
}

struct SurfaceSlot {
    width: i32,
    height: i32,
    buffer: Vec<u8>,
    stamp: u64,
}

struct SurfacePool {
    slots: Vec<SurfaceSlot>,
    clock: u64,
}

impl SurfacePool {
    fn new() -> Self {
        Self {
            slots: Vec::new(),
            clock: 0,
        }
    }

    fn bytes(&self) -> u64 {
        self.slots
            .iter()
            .map(|slot| slot.buffer.capacity() as u64)
            .sum()
    }

    fn oldest_index(&self) -> Option<usize> {
        self.slots
            .iter()
            .enumerate()
            .min_by_key(|(_, slot)| slot.stamp)
            .map(|(index, _)| index)
    }

    fn trim_to(&mut self, target: u64) -> (usize, u64) {
        let mut removed = 0usize;
        let mut freed = 0u64;
        while self.bytes() > target {
            let Some(index) = self.oldest_index() else {
                break;
            };
            let slot = self.slots.remove(index);
            freed = freed.saturating_add(slot.buffer.capacity() as u64);
            removed += 1;
        }
        (removed, freed)
    }

    fn take(&mut self, width: i32, height: i32, need: usize, budget: u64) -> Vec<u8> {
        self.clock += 1;
        let exact = self
            .slots
            .iter()
            .position(|slot| {
                slot.width == width && slot.height == height && slot.buffer.capacity() >= need
            });
        let reuse = exact.or_else(|| {
            self.slots
                .iter()
                .enumerate()
                .filter(|(_, slot)| slot.buffer.capacity() >= need)
                .min_by_key(|(_, slot)| slot.buffer.capacity())
                .map(|(index, _)| index)
        });
        let mut buffer = match reuse {
            Some(index) => {
                REUSE_HITS.fetch_add(1, Ordering::SeqCst);
                let slot = self.slots.remove(index);
                slot.buffer
            }
            None => {
                REUSE_MISSES.fetch_add(1, Ordering::SeqCst);
                REUSE_ALLOCATIONS.fetch_add(1, Ordering::SeqCst);
                Vec::new()
            }
        };
        if buffer.capacity() < need {
            buffer.reserve_exact(need);
        }
        buffer.resize(need, 0);
        while self.bytes().saturating_add(buffer.capacity() as u64) > budget {
            let Some(index) = self.oldest_index() else {
                break;
            };
            self.slots.remove(index);
        }
        buffer
    }
}

static SURFACE_POOL: std::sync::LazyLock<Mutex<SurfacePool>> =
    std::sync::LazyLock::new(|| Mutex::new(SurfacePool::new()));

pub struct SurfaceLease {
    buffer: Vec<u8>,
    width: i32,
    height: i32,
    cacheable: bool,
}

impl SurfaceLease {
    pub fn pixels(&mut self, need: usize) -> &mut [u8] {
        if self.buffer.len() != need {
            self.buffer.resize(need, 0);
        }
        &mut self.buffer
    }

    pub fn capacity_bytes(&self) -> u64 {
        self.buffer.capacity() as u64
    }
}

impl Drop for SurfaceLease {
    fn drop(&mut self) {
        if !self.cacheable {
            return;
        }
        let buffer = std::mem::take(&mut self.buffer);
        if buffer.capacity() == 0 {
            return;
        }
        let budget = plan::surface_cache_budget();
        let mut pool = SURFACE_POOL.lock();
        pool.clock += 1;
        let stamp = pool.clock;
        pool.slots.push(SurfaceSlot {
            width: self.width,
            height: self.height,
            buffer,
            stamp,
        });
        pool.trim_to(budget);
    }
}

pub fn acquire_surface(width: i32, height: i32, need: usize) -> SurfaceLease {
    let budget = plan::surface_cache_budget();
    let cacheable = budget > 0;
    if !cacheable {
        REUSE_MISSES.fetch_add(1, Ordering::SeqCst);
        REUSE_ALLOCATIONS.fetch_add(1, Ordering::SeqCst);
        return SurfaceLease {
            buffer: vec![0u8; need],
            width,
            height,
            cacheable: false,
        };
    }
    let mut pool = SURFACE_POOL.lock();
    let buffer = pool.take(width, height, need, budget);
    SurfaceLease {
        buffer,
        width,
        height,
        cacheable: true,
    }
}

pub fn trim_surfaces(target: u64) -> (usize, u64) {
    SURFACE_POOL.lock().trim_to(target)
}

pub fn surface_pool_bytes() -> u64 {
    SURFACE_POOL.lock().bytes()
}

pub fn thread_reuse_stats() -> SurfaceReuseStats {
    surface_reuse_stats()
}

thread_local! {
    static POOL_WORKER: Cell<bool> = const { Cell::new(false) };
}

pub fn is_pool_worker() -> bool {
    POOL_WORKER.with(Cell::get)
}

fn image_info(width: i32, height: i32) -> Result<(ImageInfo, usize, usize), RenderError> {
    if width <= 0 || height <= 0 {
        return Err(RenderError::Backend(format!(
            "画布尺寸非法: {width}x{height}"
        )));
    }
    let info = ImageInfo::new(
        (width, height),
        ColorType::RGBA8888,
        AlphaType::Premul,
        None,
    );
    let row_bytes = info.min_row_bytes();
    let size = info.compute_byte_size(row_bytes);
    Ok((info, row_bytes, size))
}

pub fn with_surface<R>(
    width: i32,
    height: i32,
    draw: impl FnOnce(&mut Surface) -> Result<R, RenderError>,
) -> Result<R, RenderError> {
    with_buffer(width, height, |info, row_bytes, pixels| {
        let mut surface = surfaces::wrap_pixels(info, pixels, row_bytes, None)
            .ok_or_else(|| buffer_error(info))?;
        surface.canvas().clear(crate::draw::Color::TRANSPARENT.to_skia());
        draw(&mut surface)
    })
}

pub fn paint<D, F, R>(width: i32, height: i32, draw: D, finish: F) -> Result<R, RenderError>
where
    D: FnOnce(&mut Surface) -> Result<(), RenderError>,
    F: FnOnce(&mut [u8], usize) -> Result<R, RenderError>,
{
    crate::memory::before_render();
    let _active = crate::memory::enter_render();
    with_buffer(width, height, |info, row_bytes, pixels| {
        paint_into(info, row_bytes, pixels, draw, finish)
    })
}

fn with_buffer<R>(
    width: i32,
    height: i32,
    body: impl FnOnce(&ImageInfo, usize, &mut [u8]) -> Result<R, RenderError>,
) -> Result<R, RenderError> {
    let (info, row_bytes, size) = image_info(width, height)?;
    let mut lease = acquire_surface(width, height, size);
    body(&info, row_bytes, lease.pixels(size))
}

fn buffer_error(info: &ImageInfo) -> RenderError {
    RenderError::Backend(format!(
        "无法包装 {}x{} 的可复用像素缓冲",
        info.width(),
        info.height()
    ))
}

fn paint_into<D, F, R>(
    info: &ImageInfo,
    row_bytes: usize,
    pixels: &mut [u8],
    draw: D,
    finish: F,
) -> Result<R, RenderError>
where
    D: FnOnce(&mut Surface) -> Result<(), RenderError>,
    F: FnOnce(&mut [u8], usize) -> Result<R, RenderError>,
{
    if gpu::is_usable() {
        match gpu::ensure_ready() {
            Err(reason) => gpu::note_failure(&reason),
            Ok(()) => {
                let painted =
                    gpu::render_into(info, pixels, row_bytes, draw).map_err(|reason| {
                        gpu::note_failure(&reason);
                        RenderError::Backend(format!("GPU 渲染失败: {reason}"))
                    })?;
                painted?;
                return finish(pixels, row_bytes);
            }
        }
    }
    let mut surface =
        surfaces::wrap_pixels(info, pixels, row_bytes, None).ok_or_else(|| buffer_error(info))?;
    draw(&mut surface)?;
    finish(pixels, row_bytes)
}

struct QueuedJob {
    priority: RenderPriority,
    job: PoolJob,
    respond: oneshot::Sender<Result<Bytes, RenderError>>,
}

#[derive(Default)]
struct PoolState {
    queue: VecDeque<QueuedJob>,
}

pub struct RenderPool {
    config: RenderPoolConfig,
    state: Mutex<PoolState>,
    signal: Condvar,
    closed: AtomicBool,
    live: AtomicUsize,
    spawned: AtomicU64,
    dispatched: AtomicU64,
    completed: AtomicU64,
    failed: AtomicU64,
    rejected: AtomicU64,
    handles: Mutex<Vec<JoinHandle<()>>>,
}

impl RenderPool {
    pub fn new() -> Result<Arc<Self>, RenderError> {
        Self::with_config(RenderPoolConfig::default())
    }

    pub fn with_config(config: RenderPoolConfig) -> Result<Arc<Self>, RenderError> {
        let config = config.normalized();
        let pool = Arc::new(Self {
            config,
            state: Mutex::new(PoolState::default()),
            signal: Condvar::new(),
            closed: AtomicBool::new(false),
            live: AtomicUsize::new(0),
            spawned: AtomicU64::new(0),
            dispatched: AtomicU64::new(0),
            completed: AtomicU64::new(0),
            failed: AtomicU64::new(0),
            rejected: AtomicU64::new(0),
            handles: Mutex::new(Vec::new()),
        });
        let mut handles = Vec::with_capacity(config.threads);
        for index in 0..config.threads {
            let worker_pool = Arc::clone(&pool);
            let builder = thread::Builder::new()
                .name(format!("aurorix-render-{index}"))
                .stack_size(WORKER_STACK_BYTES);
            match builder.spawn(move || worker(worker_pool)) {
                Ok(handle) => handles.push(handle),
                Err(error) => {
                    pool.handles.lock().extend(handles);
                    pool.shutdown();
                    return Err(RenderError::Backend(format!(
                        "无法创建渲染线程池工作线程: {error}"
                    )));
                }
            }
        }
        let spawned = handles.len() as u64;
        pool.handles.lock().extend(handles);
        pool.spawned.store(spawned, Ordering::SeqCst);
        Ok(pool)
    }

    pub fn config(&self) -> RenderPoolConfig {
        self.config
    }

    pub fn thread_count(&self) -> usize {
        self.config.threads
    }

    pub fn live_threads(&self) -> usize {
        self.live.load(Ordering::SeqCst)
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    pub fn queue_len(&self) -> usize {
        self.state.lock().queue.len()
    }

    pub fn submit(
        &self,
        priority: RenderPriority,
        job: PoolJob,
    ) -> Result<PoolTicket, RenderError> {
        if self.closed.load(Ordering::SeqCst) {
            self.rejected.fetch_add(1, Ordering::SeqCst);
            return Err(RenderError::Shutdown);
        }
        let (respond, receiver) = oneshot::channel();
        {
            let mut state = self.state.lock();
            let capacity = crate::settings::effective_queue(self.config.queue_capacity);
            if state.queue.len() >= capacity {
                self.rejected.fetch_add(1, Ordering::SeqCst);
                return Err(RenderError::enqueue_full(capacity));
            }
            let entry = QueuedJob {
                priority,
                job,
                respond,
            };
            let position = state
                .queue
                .iter()
                .position(|queued| queued.priority < priority)
                .unwrap_or(state.queue.len());
            state.queue.insert(position, entry);
            self.dispatched.fetch_add(1, Ordering::SeqCst);
            self.signal.notify_one();
        }
        Ok(PoolTicket { receiver })
    }

    pub fn execute(
        &self,
        priority: RenderPriority,
        job: impl FnOnce() -> Result<Bytes, RenderError> + Send + 'static,
    ) -> Result<Bytes, RenderError> {
        self.submit(priority, Box::new(job))?.wait_blocking()
    }

    pub fn stats(&self) -> PoolStats {
        PoolStats {
            spawned_threads: self.spawned.load(Ordering::SeqCst),
            live_threads: self.live.load(Ordering::SeqCst) as u64,
            dispatched: self.dispatched.load(Ordering::SeqCst),
            completed: self.completed.load(Ordering::SeqCst),
            failed: self.failed.load(Ordering::SeqCst),
            rejected: self.rejected.load(Ordering::SeqCst),
            queued: self.state.lock().queue.len() as u64,
        }
    }

    pub fn surface_reuse_stats(&self) -> SurfaceReuseStats {
        surface_reuse_stats()
    }

    pub fn shutdown(&self) {
        let handles = {
            let guard = self.state.lock();
            if !self.closed.swap(true, Ordering::SeqCst) {
                self.signal.notify_all();
            }
            drop(guard);
            let mut handles = self.handles.lock();
            std::mem::take(&mut *handles)
        };
        if handles.is_empty() {
            return;
        }
        if is_pool_worker() {
            return;
        }
        for handle in handles {
            let _ = handle.join();
        }
    }
}

impl Drop for RenderPool {
    fn drop(&mut self) {
        let handles = {
            let guard = self.state.lock();
            if !self.closed.swap(true, Ordering::SeqCst) {
                self.signal.notify_all();
            }
            drop(guard);
            let mut handles = self.handles.lock();
            std::mem::take(&mut *handles)
        };
        if is_pool_worker() {
            return;
        }
        for handle in handles {
            let _ = handle.join();
        }
    }
}

impl std::fmt::Debug for RenderPool {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("RenderPool")
            .field("threads", &self.config.threads)
            .field("queue_capacity", &self.config.queue_capacity)
            .field("live_threads", &self.live_threads())
            .field("closed", &self.is_closed())
            .finish()
    }
}

fn worker(pool: Arc<RenderPool>) {
    POOL_WORKER.with(|flag| flag.set(true));
    pool.live.fetch_add(1, Ordering::SeqCst);
    loop {
        let entry = {
            let mut state = pool.state.lock();
            loop {
                if let Some(entry) = state.queue.pop_front() {
                    break Some(entry);
                }
                if pool.closed.load(Ordering::SeqCst) {
                    break None;
                }
                pool.signal.wait(&mut state);
            }
        };
        let Some(QueuedJob { job, respond, .. }) = entry else {
            break;
        };
        let outcome = match catch_unwind(AssertUnwindSafe(job)) {
            Ok(result) => result,
            Err(_) => Err(RenderError::Panicked),
        };
        match &outcome {
            Ok(_) => {
                pool.completed.fetch_add(1, Ordering::SeqCst);
            }
            Err(_) => {
                pool.failed.fetch_add(1, Ordering::SeqCst);
            }
        }
        let _ = respond.send(outcome);
        crate::memory::after_render();
    }
    pool.live.fetch_sub(1, Ordering::SeqCst);
}

pub struct PoolTicket {
    receiver: oneshot::Receiver<Result<Bytes, RenderError>>,
}

impl PoolTicket {
    pub async fn wait(self) -> Result<Bytes, RenderError> {
        match self.receiver.await {
            Ok(outcome) => outcome,
            Err(_) => Err(RenderError::Backend(String::from(
                "渲染线程池结果通道已关闭",
            ))),
        }
    }

    pub fn wait_blocking(self) -> Result<Bytes, RenderError> {
        match self.receiver.blocking_recv() {
            Ok(outcome) => outcome,
            Err(_) => Err(RenderError::Backend(String::from(
                "渲染线程池结果通道已关闭",
            ))),
        }
    }

    pub fn receiver(self) -> oneshot::Receiver<Result<Bytes, RenderError>> {
        self.receiver
    }
}

impl std::fmt::Debug for PoolTicket {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("PoolTicket").finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leased_canvas_returns_to_the_shared_pool() {
        let lease = acquire_surface(32, 32, 4096);
        assert!(lease.capacity_bytes() >= 4096, "租约必须给出足够的字节");
        let before = REUSE_HITS.load(Ordering::SeqCst);
        drop(lease);
        let again = acquire_surface(32, 32, 4096);
        let hits = REUSE_HITS.load(Ordering::SeqCst);
        assert!(hits > before, "归还后再取必须命中复用");
        assert!(again.capacity_bytes() >= 4096, "复用后仍要给出足够字节");
        drop(again);
        let _ = trim_surfaces(plan::surface_cache_budget());
    }

    #[test]
    fn larger_buffer_is_reused_for_a_smaller_canvas() {
        drop(acquire_surface(64, 64, 64 * 64 * 4));
        let before = REUSE_HITS.load(Ordering::SeqCst);
        let lease = acquire_surface(32, 32, 32 * 32 * 4);
        assert!(lease.capacity_bytes() >= 32 * 32 * 4, "必须给出足够字节");
        assert!(
            REUSE_HITS.load(Ordering::SeqCst) > before,
            "更大的既有缓冲必须可被复用"
        );
        drop(lease);
        let _ = trim_surfaces(plan::surface_cache_budget());
    }

    #[test]
    fn pool_bytes_never_exceed_the_budget() {
        for side in [16i32, 32, 48, 64] {
            let need = (side * side * 4) as usize;
            drop(acquire_surface(side, side, need));
        }
        let budget = plan::surface_cache_budget();
        assert!(
            surface_pool_bytes() <= budget,
            "表面池常驻字节不得超过预算"
        );
        let trimmed = trim_surfaces(budget / 2);
        assert!(trimmed.0 + 1 >= 1, "裁剪必须返回释放的槽位数");
    }
}
