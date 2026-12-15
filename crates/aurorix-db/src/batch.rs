use std::collections::BTreeMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use aurorix_core::Scene;
use sqlx::PgPool;
use tokio::sync::Notify;

use crate::error::{DbError, DbResult};
use crate::inbox::{preview, DirtyConversations, InboxMaintenance, InboxStore, Message};
use crate::stats::{ConvDelta, DayDelta, StatsBatch, StatsStore};

pub const DEFAULT_MAX_BATCH: usize = 256;

pub const DEFAULT_CAPACITY: usize = 4096;

pub const DEFAULT_FLUSH_INTERVAL: Duration = Duration::from_millis(250);

pub const DEFAULT_MAX_ATTEMPTS: usize = 5;
pub const TRIM_AFTER_ROWS: usize = 64;

pub use crate::inbox::{INBOX_CONVERSATIONS_UNNEST, INBOX_MESSAGES_UNNEST};
pub use crate::stats::{STATS_CONVERSATIONS_UNNEST, STATS_DAILY_UNNEST};

pub type BatchFuture<'a> = Pin<Box<dyn Future<Output = DbResult<usize>> + Send + 'a>>;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DurabilityPolicy {
    WriteBehind,
    Immediate,
}

impl DurabilityPolicy {
    pub const fn retains_on_failure(self) -> bool {
        matches!(self, Self::WriteBehind)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BatchConfig {
    pub max_batch: usize,
    pub capacity: usize,
    pub flush_interval: Duration,
    pub durability: DurabilityPolicy,
    pub retain_on_failure: bool,
    pub max_attempts: usize,
}

impl Default for BatchConfig {
    fn default() -> Self {
        Self {
            max_batch: DEFAULT_MAX_BATCH,
            capacity: DEFAULT_CAPACITY,
            flush_interval: DEFAULT_FLUSH_INTERVAL,
            durability: DurabilityPolicy::WriteBehind,
            retain_on_failure: true,
            max_attempts: DEFAULT_MAX_ATTEMPTS,
        }
    }
}

impl BatchConfig {
    pub const fn new() -> Self {
        Self {
            max_batch: DEFAULT_MAX_BATCH,
            capacity: DEFAULT_CAPACITY,
            flush_interval: DEFAULT_FLUSH_INTERVAL,
            durability: DurabilityPolicy::WriteBehind,
            retain_on_failure: true,
            max_attempts: DEFAULT_MAX_ATTEMPTS,
        }
    }

    pub const fn immediate() -> Self {
        Self {
            max_batch: 1,
            capacity: DEFAULT_CAPACITY,
            flush_interval: Duration::ZERO,
            durability: DurabilityPolicy::Immediate,
            retain_on_failure: false,
            max_attempts: 1,
        }
    }

    pub const fn with_max_batch(mut self, max_batch: usize) -> Self {
        self.max_batch = if max_batch == 0 { 1 } else { max_batch };
        self
    }

    pub const fn with_capacity(mut self, capacity: usize) -> Self {
        self.capacity = if capacity == 0 { 1 } else { capacity };
        self
    }

    pub const fn with_flush_interval(mut self, flush_interval: Duration) -> Self {
        self.flush_interval = flush_interval;
        self
    }

    pub const fn with_durability(mut self, durability: DurabilityPolicy) -> Self {
        self.durability = durability;
        self.retain_on_failure = durability.retains_on_failure();
        self
    }

    pub const fn with_retain_on_failure(mut self, retain_on_failure: bool) -> Self {
        self.retain_on_failure = retain_on_failure;
        self
    }

    pub const fn with_max_attempts(mut self, max_attempts: usize) -> Self {
        self.max_attempts = if max_attempts == 0 { 1 } else { max_attempts };
        self
    }
}

pub trait BatchMerge: Clone + Default + Send + 'static {
    fn absorb(&mut self, other: Self);

    fn is_empty(&self) -> bool;

    fn rows(&self) -> usize;
}

pub trait BatchSink<T: BatchMerge>: Send + Sync {
    fn flush_batch(&self, batch: T) -> BatchFuture<'_>;
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct FlushReport {
    pub rows: usize,
    pub pending: usize,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct BatcherStats {
    pub pending: usize,
    pub flushed_batches: u64,
    pub flushed_rows: u64,
    pub failures: u64,
    pub dropped_rows: u64,
}

pub struct Batcher<T: BatchMerge, S: BatchSink<T>> {
    sink: Arc<S>,
    config: BatchConfig,
    pending: Mutex<T>,
    pending_rows: AtomicUsize,
    flushed_batches: AtomicU64,
    flushed_rows: AtomicU64,
    failures: AtomicU64,
    dropped_rows: AtomicU64,
    attempts: AtomicUsize,
    last_error: Mutex<Option<String>>,
    running: AtomicBool,
    wake: Arc<Notify>,
    background: Mutex<Option<tokio::task::JoinHandle<()>>>,
    flushing: tokio::sync::Mutex<()>,
}

impl<T: BatchMerge, S: BatchSink<T>> std::fmt::Debug for Batcher<T, S> {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Batcher")
            .field("max_batch", &self.config.max_batch)
            .field("capacity", &self.config.capacity)
            .field("pending", &self.pending_rows.load(Ordering::Relaxed))
            .finish()
    }
}

impl<T: BatchMerge, S: BatchSink<T>> Batcher<T, S> {
    pub fn new(sink: Arc<S>, config: BatchConfig) -> Self {
        Self {
            sink,
            config,
            pending: Mutex::new(T::default()),
            pending_rows: AtomicUsize::new(0),
            flushed_batches: AtomicU64::new(0),
            flushed_rows: AtomicU64::new(0),
            failures: AtomicU64::new(0),
            dropped_rows: AtomicU64::new(0),
            attempts: AtomicUsize::new(0),
            last_error: Mutex::new(None),
            running: AtomicBool::new(false),
            wake: Arc::new(Notify::new()),
            background: Mutex::new(None),
            flushing: tokio::sync::Mutex::new(()),
        }
    }

    fn lock_pending(&self) -> MutexGuard<'_, T> {
        self.pending
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn lock_background(&self) -> MutexGuard<'_, Option<tokio::task::JoinHandle<()>>> {
        self.background
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn config(&self) -> BatchConfig {
        self.config
    }

    pub fn sink(&self) -> &Arc<S> {
        &self.sink
    }

    pub fn pending_rows(&self) -> usize {
        self.pending_rows.load(Ordering::Relaxed)
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::SeqCst)
    }

    pub fn stats(&self) -> BatcherStats {
        BatcherStats {
            pending: self.pending_rows.load(Ordering::Relaxed),
            flushed_batches: self.flushed_batches.load(Ordering::Relaxed),
            flushed_rows: self.flushed_rows.load(Ordering::Relaxed),
            failures: self.failures.load(Ordering::Relaxed),
            dropped_rows: self.dropped_rows.load(Ordering::Relaxed),
        }
    }

    pub fn last_error(&self) -> Option<String> {
        self.last_error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .clone()
    }

    fn note_error(&self, error: &DbError) {
        let mut slot = self
            .last_error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *slot = Some(error.to_string());
    }

    pub fn absorb(&self, delta: T) -> DbResult<()> {
        let mut pending = self.lock_pending();
        let pending_rows = pending.rows();
        let incoming = delta.rows();
        if pending_rows + incoming > self.config.capacity {
            return Err(DbError::BatchBufferFull {
                pending: pending_rows,
                capacity: self.config.capacity,
            });
        }
        pending.absorb(delta);
        self.pending_rows.store(pending.rows(), Ordering::Relaxed);
        Ok(())
    }

    pub async fn record(&self, delta: T) -> DbResult<()> {
        let flush_now = {
            let mut pending = self.lock_pending();
            let pending_rows = pending.rows();
            let incoming = delta.rows();
            if pending_rows + incoming > self.config.capacity {
                return Err(DbError::BatchBufferFull {
                    pending: pending_rows,
                    capacity: self.config.capacity,
                });
            }
            pending.absorb(delta);
            let merged = pending.rows();
            self.pending_rows.store(merged, Ordering::Relaxed);
            self.config.durability == DurabilityPolicy::Immediate || merged >= self.config.max_batch
        };
        if flush_now {
            self.flush().await?;
        }
        Ok(())
    }

    fn take_pending(&self) -> Option<T> {
        let mut pending = self.lock_pending();
        if pending.is_empty() {
            return None;
        }
        let taken = std::mem::take(&mut *pending);
        self.pending_rows.store(0, Ordering::Relaxed);
        Some(taken)
    }

    fn retain(&self, batch: T) {
        let mut pending = self.lock_pending();
        pending.absorb(batch);
        self.pending_rows.store(pending.rows(), Ordering::Relaxed);
    }

    pub async fn flush(&self) -> DbResult<FlushReport> {
        let _serialized = self.flushing.lock().await;
        let Some(batch) = self.take_pending() else {
            return Ok(FlushReport {
                rows: 0,
                pending: 0,
            });
        };
        let rows = batch.rows();
        let retained = if self.config.retain_on_failure {
            Some(batch.clone())
        } else {
            None
        };
        match self.sink.flush_batch(batch).await {
            Ok(written) => {
                self.attempts.store(0, Ordering::Relaxed);
                self.flushed_batches.fetch_add(1, Ordering::Relaxed);
                self.flushed_rows
                    .fetch_add(written as u64, Ordering::Relaxed);
                if written >= TRIM_AFTER_ROWS {
                    aurorix_core::sys::trim_memory();
                }
                Ok(FlushReport {
                    rows: written,
                    pending: self.pending_rows(),
                })
            }
            Err(err) => {
                self.failures.fetch_add(1, Ordering::Relaxed);
                self.note_error(&err);
                if err.is_permanent() {
                    let attempt = self.attempts.fetch_add(1, Ordering::Relaxed) + 1;
                    if attempt >= self.config.max_attempts {
                        self.attempts.store(0, Ordering::Relaxed);
                        self.dropped_rows.fetch_add(rows as u64, Ordering::Relaxed);
                        return Err(err);
                    }
                } else {
                    self.attempts.store(0, Ordering::Relaxed);
                }
                if let Some(retained) = retained {
                    self.retain(retained);
                }
                Err(err)
            }
        }
    }

    pub fn start_background(self: &Arc<Self>, interval: Duration) -> DbResult<()>
    where
        S: 'static,
    {
        let mut slot = self.lock_background();
        if slot.is_some() {
            return Err(DbError::Invalid("写回定时器已经启动".to_string()));
        }
        let tick = if interval.is_zero() {
            if self.config.flush_interval.is_zero() {
                DEFAULT_FLUSH_INTERVAL
            } else {
                self.config.flush_interval
            }
        } else {
            interval
        };
        self.running.store(true, Ordering::SeqCst);
        let batcher = Arc::clone(self);
        let wake = Arc::clone(&self.wake);
        let handle = tokio::spawn(async move {
            loop {
                if !batcher.running.load(Ordering::SeqCst) {
                    break;
                }
                tokio::select! {
                    _ = tokio::time::sleep(tick) => {}
                    _ = wake.notified() => {}
                }
                if !batcher.running.load(Ordering::SeqCst) {
                    break;
                }
                if let Err(err) = batcher.flush().await {
                    batcher.note_error(&err);
                }
            }
        });
        *slot = Some(handle);
        Ok(())
    }

    pub async fn shutdown(&self) -> DbResult<FlushReport> {
        self.running.store(false, Ordering::SeqCst);
        self.wake.notify_one();
        let handle = self.lock_background().take();
        if let Some(handle) = handle {
            handle
                .await
                .map_err(|err| DbError::Invalid(format!("写回定时器异常退出: {err}")))?;
        }
        self.flush().await
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConversationDelta {
    pub kind: Scene,
    pub last_at: i64,
    pub last_preview: String,
}

impl ConversationDelta {
    fn observe(&mut self, kind: Scene, last_at: i64, last_preview: &str) {
        let newer_preview = last_at >= self.last_at;
        self.kind = kind;
        if newer_preview {
            self.last_preview = last_preview.to_string();
        }
        if last_at > self.last_at {
            self.last_at = last_at;
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct InboxBatch {
    pub messages: Vec<Message>,
    pub conversations: BTreeMap<String, ConversationDelta>,
}

impl InboxBatch {
    pub fn is_empty(&self) -> bool {
        self.messages.is_empty() && self.conversations.is_empty()
    }

    pub fn rows(&self) -> usize {
        self.messages.len() + self.conversations.len()
    }

    pub fn note_conversation(
        &mut self,
        conv_id: &str,
        kind: Scene,
        last_at: i64,
        last_preview: &str,
    ) -> &mut Self {
        let entry = self.conversations.entry(conv_id.to_string()).or_default();
        entry.observe(kind, last_at, last_preview);
        self
    }

    pub fn push_message(&mut self, message: Message) -> &mut Self {
        let at = message.created_at.timestamp();
        let short = preview(&message.content);
        self.note_conversation(&message.conv_id, message.kind, at, &short);
        self.messages.push(message);
        self
    }
}

impl BatchMerge for StatsBatch {
    fn absorb(&mut self, other: Self) {
        for ((scene, id), delta) in other.conversations {
            let entry = self.conversations.entry((scene, id)).or_default();
            entry.msg += delta.msg;
            if !delta.name.is_empty() {
                entry.name = delta.name;
            }
            entry.friend |= delta.friend;
        }
        for (day, delta) in other.days {
            let entry = self.days.entry(day).or_default();
            entry.recv += delta.recv;
            entry.sent += delta.sent;
            entry.button += delta.button;
        }
        self.trim |= other.trim;
    }

    fn is_empty(&self) -> bool {
        StatsBatch::is_empty(self)
    }

    fn rows(&self) -> usize {
        self.conversations.len() + self.days.len() + usize::from(self.trim)
    }
}

impl BatchMerge for InboxBatch {
    fn absorb(&mut self, other: Self) {
        for (conv_id, delta) in other.conversations {
            let entry = self.conversations.entry(conv_id).or_default();
            entry.observe(delta.kind, delta.last_at, &delta.last_preview);
        }
        self.messages.extend(other.messages);
    }

    fn is_empty(&self) -> bool {
        InboxBatch::is_empty(self)
    }

    fn rows(&self) -> usize {
        InboxBatch::rows(self)
    }
}

#[derive(Debug, Clone)]
pub struct StatsFlushSink {
    store: StatsStore,
}

impl StatsFlushSink {
    pub fn new(pool: PgPool) -> Self {
        Self {
            store: StatsStore::new(pool),
        }
    }

    pub fn with_keep_days(pool: PgPool, keep_days: i64) -> Self {
        Self {
            store: StatsStore::with_keep_days(pool, keep_days),
        }
    }

    pub fn store(&self) -> &StatsStore {
        &self.store
    }
}

impl BatchSink<StatsBatch> for StatsFlushSink {
    fn flush_batch(&self, batch: StatsBatch) -> BatchFuture<'_> {
        Box::pin(async move { self.store.write_batch(&batch).await })
    }
}

#[derive(Debug, Clone)]
pub struct InboxFlushSink {
    store: InboxStore,
    dirty: Arc<DirtyConversations>,
}

impl InboxFlushSink {
    pub fn new(pool: PgPool) -> Self {
        Self::with_store(InboxStore::new(pool))
    }

    pub fn with_store(store: InboxStore) -> Self {
        Self {
            store,
            dirty: Arc::new(DirtyConversations::new()),
        }
    }

    pub fn store(&self) -> &InboxStore {
        &self.store
    }

    pub fn dirty(&self) -> Arc<DirtyConversations> {
        Arc::clone(&self.dirty)
    }
}

impl BatchSink<InboxBatch> for InboxFlushSink {
    fn flush_batch(&self, batch: InboxBatch) -> BatchFuture<'_> {
        Box::pin(async move {
            let written = self.store.write_batch(&batch).await?;
            if !batch.conversations.is_empty() {
                self.dirty
                    .mark_all(batch.conversations.keys().map(String::as_str));
            }
            Ok(written)
        })
    }
}

pub type StatsBatcher = Batcher<StatsBatch, StatsFlushSink>;

pub type InboxBatcher = Batcher<InboxBatch, InboxFlushSink>;

#[derive(Debug, Clone)]
pub struct WriteBehind {
    pub stats: Arc<StatsBatcher>,
    pub inbox: Arc<InboxBatcher>,
}

impl WriteBehind {
    pub fn start_background(&self, interval: Duration) -> DbResult<()> {
        self.stats.start_background(interval)?;
        self.inbox.start_background(interval)
    }

    pub async fn flush(&self) -> DbResult<(FlushReport, FlushReport)> {
        let stats = self.stats.flush().await?;
        let inbox = self.inbox.flush().await?;
        Ok((stats, inbox))
    }

    pub async fn shutdown(&self) -> DbResult<()> {
        self.stats.shutdown().await?;
        self.inbox.shutdown().await?;
        Ok(())
    }

    pub fn stats_counters(&self) -> BatcherStats {
        self.stats.stats()
    }

    pub fn inbox_counters(&self) -> BatcherStats {
        self.inbox.stats()
    }

    pub fn inbox_maintenance(&self) -> InboxMaintenance {
        InboxMaintenance::new(self.inbox.sink().store().clone(), self.inbox.sink().dirty())
    }
}

pub fn stats_rows_of(batch: &StatsBatch) -> usize {
    batch.rows()
}

pub fn conv_delta(name: &str, msg: i64, friend: bool) -> ConvDelta {
    ConvDelta {
        name: name.to_string(),
        msg,
        friend,
    }
}

pub fn day_delta(recv: i64, sent: i64, button: i64) -> DayDelta {
    DayDelta { recv, sent, button }
}

#[cfg(test)]
mod tests {

    use super::*;

    #[derive(Default)]
    struct RecordingSink {
        batches: Mutex<Vec<StatsBatch>>,
        inbox: Mutex<Vec<InboxBatch>>,
        fail_times: AtomicUsize,
        fail_permanent: AtomicBool,
    }

    impl RecordingSink {
        fn batches(&self) -> Vec<StatsBatch> {
            self.batches
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone()
        }

        fn inbox_batches(&self) -> Vec<InboxBatch> {
            self.inbox
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .clone()
        }

        fn failure(&self) -> DbError {
            if self.fail_permanent.load(Ordering::SeqCst) {
                DbError::Invalid("模拟永久写失败".to_string())
            } else {
                DbError::Io(std::io::Error::other("模拟连接中断"))
            }
        }
    }

    impl BatchSink<StatsBatch> for RecordingSink {
        fn flush_batch(&self, batch: StatsBatch) -> BatchFuture<'_> {
            Box::pin(async move {
                if self.fail_times.load(Ordering::SeqCst) > 0 {
                    self.fail_times.fetch_sub(1, Ordering::SeqCst);
                    return Err(self.failure());
                }
                let rows = batch.rows();
                self.batches
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .push(batch);
                Ok(rows)
            })
        }
    }

    impl BatchSink<InboxBatch> for RecordingSink {
        fn flush_batch(&self, batch: InboxBatch) -> BatchFuture<'_> {
            Box::pin(async move {
                let rows = batch.rows();
                self.inbox
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .push(batch);
                Ok(rows)
            })
        }
    }

    fn conv(name: &str, msg: i64, friend: bool) -> StatsBatch {
        let mut batch = StatsBatch::default();
        batch.conversations.insert(
            (Scene::Group, "g1".to_string()),
            ConvDelta {
                name: name.to_string(),
                msg,
                friend,
            },
        );
        batch
    }

    fn day(key: &str, recv: i64, sent: i64, button: i64) -> StatsBatch {
        let mut batch = StatsBatch::default();
        batch
            .days
            .insert(key.to_string(), DayDelta { recv, sent, button });
        batch
    }

    #[tokio::test]
    async fn two_deltas_on_the_same_conversation_and_day_collapse_into_one_row() {
        let sink = Arc::new(RecordingSink::default());
        let batcher = Batcher::new(Arc::clone(&sink), BatchConfig::new().with_max_batch(64));
        batcher.record(conv("群一", 1, false)).await.expect("记录");
        batcher.record(conv("群二", 2, true)).await.expect("记录");
        batcher
            .record(day("2024-01-01", 1, 2, 3))
            .await
            .expect("记录");
        batcher
            .record(day("2024-01-01", 4, 0, 1))
            .await
            .expect("记录");
        assert_eq!(batcher.pending_rows(), 2, "一个会话加一天只应当占两行");
        let report = batcher.flush().await.expect("刷新");
        assert_eq!(report.rows, 2);
        let batches = sink.batches();
        assert_eq!(batches.len(), 1, "同一批只应当写一次");
        let merged = &batches[0];
        let entry = &merged.conversations[&(Scene::Group, "g1".to_string())];
        assert_eq!(entry.msg, 3, "消息数应当求和");
        assert_eq!(entry.name, "群二", "名字应当是最后一次写入");
        assert!(entry.friend, "私聊标记应当是或");
        let daily = &merged.days["2024-01-01"];
        assert_eq!(daily.recv, 5);
        assert_eq!(daily.sent, 2);
        assert_eq!(daily.button, 4);
        assert_eq!(batcher.pending_rows(), 0, "刷新后缓冲区应当清空");
        assert_eq!(batcher.stats().flushed_batches, 1);
        assert_eq!(batcher.stats().flushed_rows, 2);
    }

    #[tokio::test]
    async fn reaching_max_batch_flushes_immediately() {
        let sink = Arc::new(RecordingSink::default());
        let batcher = Batcher::new(Arc::clone(&sink), BatchConfig::new().with_max_batch(2));
        batcher.record(conv("群一", 1, false)).await.expect("记录");
        assert_eq!(sink.batches().len(), 0, "未到阈值不该写");
        batcher
            .record(day("2024-01-02", 1, 0, 0))
            .await
            .expect("记录");
        assert_eq!(sink.batches().len(), 1, "到达阈值应当立刻写");
        assert_eq!(batcher.pending_rows(), 0);
    }

    #[tokio::test]
    async fn immediate_durability_writes_on_every_record() {
        let sink = Arc::new(RecordingSink::default());
        let batcher = Batcher::new(Arc::clone(&sink), BatchConfig::immediate());
        batcher.record(conv("群一", 1, false)).await.expect("记录");
        batcher.record(conv("群二", 1, false)).await.expect("记录");
        assert_eq!(sink.batches().len(), 2);
        assert_eq!(batcher.pending_rows(), 0);
    }

    #[tokio::test]
    async fn capacity_overflow_reports_backpressure_and_keeps_pending_rows() {
        let sink = Arc::new(RecordingSink::default());
        let batcher = Batcher::new(
            Arc::clone(&sink),
            BatchConfig::new().with_capacity(2).with_max_batch(64),
        );
        batcher.record(conv("群一", 1, false)).await.expect("记录");
        batcher
            .record(day("2024-01-03", 1, 0, 0))
            .await
            .expect("记录");
        let mut third = StatsBatch::default();
        third.conversations.insert(
            (Scene::Group, "g2".to_string()),
            ConvDelta {
                name: String::new(),
                msg: 1,
                friend: false,
            },
        );
        let err = batcher.record(third).await.unwrap_err();
        match err {
            DbError::BatchBufferFull { pending, capacity } => {
                assert_eq!(pending, 2);
                assert_eq!(capacity, 2);
            }
            other => panic!("期望缓冲区背压错误, 实际 {other}"),
        }
        assert_eq!(batcher.pending_rows(), 2, "背压不该丢掉已有数据");
        assert!(!batcher.stats().pending.to_string().is_empty());
    }

    #[tokio::test]
    async fn write_behind_failure_keeps_rows_pending() {
        let sink = Arc::new(RecordingSink::default());
        sink.fail_times.store(1, Ordering::SeqCst);
        let batcher = Batcher::new(Arc::clone(&sink), BatchConfig::new().with_max_batch(64));
        batcher.record(conv("群一", 1, false)).await.expect("记录");
        let err = batcher.flush().await.unwrap_err();
        assert!(!err.is_permanent(), "断连属于可重试错误");
        assert_eq!(batcher.pending_rows(), 1, "写失败必须保留待写数据");
        assert_eq!(batcher.stats().failures, 1);
        batcher.flush().await.expect("重试");
        assert_eq!(batcher.pending_rows(), 0);
        assert_eq!(sink.batches().len(), 1);
    }

    #[tokio::test]
    async fn immediate_failure_reports_to_the_caller_without_retaining() {
        let sink = Arc::new(RecordingSink::default());
        sink.fail_times.store(1, Ordering::SeqCst);
        let batcher = Batcher::new(Arc::clone(&sink), BatchConfig::immediate());
        let err = batcher.record(conv("群一", 1, false)).await.unwrap_err();
        assert!(!err.is_permanent());
        assert_eq!(batcher.pending_rows(), 0, "立即模式下由调用方重试");
    }

    #[tokio::test]
    async fn permanent_failure_drops_the_batch_once_the_attempt_budget_is_spent() {
        let sink = Arc::new(RecordingSink::default());
        sink.fail_times.store(usize::MAX, Ordering::SeqCst);
        sink.fail_permanent.store(true, Ordering::SeqCst);
        let batcher = Batcher::new(
            Arc::clone(&sink),
            BatchConfig::new().with_max_batch(64).with_max_attempts(3),
        );
        batcher.record(conv("群一", 1, false)).await.expect("记录");
        for _ in 0..2 {
            assert!(batcher.flush().await.is_err());
            assert_eq!(batcher.pending_rows(), 1, "重试预算未用完时必须保留");
        }
        assert!(batcher.flush().await.is_err());
        assert_eq!(batcher.stats().dropped_rows, 1, "超过重试预算必须丢弃死信行");
        assert_eq!(batcher.pending_rows(), 0, "死信丢弃后不该继续占用缓冲区");
        assert!(batcher.last_error().is_some(), "死信必须留下错误记录");
        batcher.flush().await.expect("丢弃后恢复");
        assert_eq!(batcher.stats().dropped_rows, 1, "丢弃只发生一次");
    }

    #[tokio::test]
    async fn transient_failure_outlives_the_attempt_budget() {
        let sink = Arc::new(RecordingSink::default());
        sink.fail_times.store(usize::MAX, Ordering::SeqCst);
        let batcher = Batcher::new(
            Arc::clone(&sink),
            BatchConfig::new().with_max_batch(64).with_max_attempts(2),
        );
        batcher.record(conv("群一", 1, false)).await.expect("记录");
        for _ in 0..6 {
            assert!(batcher.flush().await.is_err());
        }
        assert_eq!(batcher.pending_rows(), 1, "可重试错误必须一直保留");
        assert_eq!(batcher.stats().dropped_rows, 0);
        sink.fail_times.store(0, Ordering::SeqCst);
        batcher.flush().await.expect("恢复后写出");
        assert_eq!(batcher.pending_rows(), 0);
        assert_eq!(sink.batches().len(), 1);
    }

    #[test]
    fn permanent_errors_are_told_apart_from_transient_ones() {
        assert!(DbError::Invalid("坏数据".to_string()).is_permanent());
        assert!(!DbError::BatchBufferFull {
            pending: 1,
            capacity: 2
        }
        .is_permanent());
        assert!(!DbError::Io(std::io::Error::other("断连")).is_permanent());
    }

    #[tokio::test]
    async fn empty_flush_does_not_touch_the_sink() {
        let sink = Arc::new(RecordingSink::default());
        let batcher: Batcher<StatsBatch, RecordingSink> =
            Batcher::new(Arc::clone(&sink), BatchConfig::new());
        let report = batcher.flush().await.expect("空刷新");
        assert_eq!(report.rows, 0);
        assert_eq!(batcher.stats().flushed_batches, 0);
        assert_eq!(sink.batches().len(), 0);
    }

    #[tokio::test]
    async fn shutdown_flushes_remaining_rows_and_stops_the_timer() {
        let sink = Arc::new(RecordingSink::default());
        let batcher = Arc::new(Batcher::new(
            Arc::clone(&sink),
            BatchConfig::new().with_max_batch(64),
        ));
        batcher
            .start_background(Duration::from_secs(3600))
            .expect("启动");
        assert!(batcher.is_running());
        batcher.record(conv("群一", 1, false)).await.expect("记录");
        batcher.record(conv("群二", 2, true)).await.expect("记录");
        batcher
            .record(day("2024-01-04", 3, 0, 0))
            .await
            .expect("记录");
        assert_eq!(sink.batches().len(), 0);
        let report = batcher.shutdown().await.expect("关闭");
        assert!(report.rows > 0, "关闭必须把剩余数据写完");
        assert!(!batcher.is_running());
        let written: usize = sink
            .batches()
            .iter()
            .map(|batch| batch.rows())
            .sum::<usize>();
        assert_eq!(written, report.rows, "关闭后不该有丢行");
        assert_eq!(batcher.pending_rows(), 0);
    }

    #[tokio::test]
    async fn background_timer_flushes_on_interval() {
        let sink = Arc::new(RecordingSink::default());
        let batcher = Arc::new(Batcher::new(
            Arc::clone(&sink),
            BatchConfig::new().with_max_batch(64),
        ));
        batcher
            .start_background(Duration::from_millis(10))
            .expect("启动");
        batcher.record(conv("群一", 1, false)).await.expect("记录");
        tokio::time::sleep(Duration::from_millis(120)).await;
        assert_eq!(sink.batches().len(), 1, "定时器应当把数据刷出去");
        assert_eq!(batcher.pending_rows(), 0);
        batcher.shutdown().await.expect("关闭");
    }

    #[tokio::test]
    async fn starting_the_timer_twice_is_rejected() {
        let sink = Arc::new(RecordingSink::default());
        let batcher: Arc<Batcher<StatsBatch, RecordingSink>> =
            Arc::new(Batcher::new(Arc::clone(&sink), BatchConfig::new()));
        batcher
            .start_background(Duration::from_secs(60))
            .expect("启动");
        let err = batcher
            .start_background(Duration::from_secs(60))
            .expect_err("重复启动");
        assert!(matches!(err, DbError::Invalid(_)));
        batcher.shutdown().await.expect("关闭");
    }

    #[tokio::test]
    async fn inbox_batch_merges_conversations_with_last_writer_wins_preview() {
        let sink = Arc::new(RecordingSink::default());
        let batcher = Batcher::new(Arc::clone(&sink), BatchConfig::new().with_max_batch(64));
        let mut batch = InboxBatch::default();
        batch.note_conversation("c1", Scene::Group, 100, "旧");
        batch.note_conversation("c1", Scene::Channel, 100, "新");
        batch.note_conversation("c1", Scene::Channel, 90, "更旧");
        assert_eq!(batch.conversations["c1"].last_at, 100, "时间取最大");
        assert_eq!(
            batch.conversations["c1"].last_preview, "新",
            "同一时间戳最后一次写入胜出"
        );
        assert_eq!(batch.conversations["c1"].kind, Scene::Channel);
        batcher.record(batch).await.expect("记录");
        let report = batcher.flush().await.expect("刷新");
        assert_eq!(report.rows, 1);
        let written = sink.inbox_batches();
        assert_eq!(written.len(), 1);
        assert_eq!(written[0].conversations.len(), 1);
    }

    #[test]
    fn unnest_sql_keeps_go_merge_semantics() {
        assert!(STATS_CONVERSATIONS_UNNEST.contains("UNNEST($1::text[], $2::text[]"));
        assert!(STATS_CONVERSATIONS_UNNEST
            .contains("msg_count = stats_conversations.msg_count + excluded.msg_count"));
        assert!(
            STATS_CONVERSATIONS_UNNEST.contains("CASE WHEN excluded.name <> '' THEN excluded.name")
        );
        assert!(STATS_CONVERSATIONS_UNNEST
            .contains("friend = stats_conversations.friend OR excluded.friend"));
        assert!(STATS_DAILY_UNNEST.contains("recv = stats_daily.recv + excluded.recv"));
        assert!(INBOX_CONVERSATIONS_UNNEST
            .contains("GREATEST(inbox_conversations.last_at, excluded.last_at)"));
        assert!(INBOX_CONVERSATIONS_UNNEST
            .contains("WHEN excluded.last_at >= inbox_conversations.last_at"));
        assert!(INBOX_MESSAGES_UNNEST.contains("$7::bigint[]"));
    }
}
