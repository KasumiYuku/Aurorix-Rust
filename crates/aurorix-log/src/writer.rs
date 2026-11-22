use std::fmt;
use std::io::Write;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError};
use std::sync::Arc;
use std::thread::JoinHandle;

use crate::file::FileSink;
use crate::format::FormatOptions;
use crate::record::LogRecord;

pub(crate) const WRITE_ERROR_REPORT_INTERVAL: u64 = 64;

const WRITER_THREAD_NAME: &str = "aurorix-log-writer";

const WARN_MODULE: &str = "logger";

enum Message {
    Record(Box<LogRecord>),
    Flush(SyncSender<()>),
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ConsoleSpec {
    pub ansi: bool,
    pub format: FormatOptions,
}

pub(crate) struct WriterConfig {
    pub queue_capacity: usize,
    pub batch_limit: usize,
    pub sink: Option<Arc<FileSink>>,
    pub console: Option<ConsoleSpec>,
    pub sink_errors: Arc<AtomicU64>,
    pub dropped: Arc<AtomicU64>,
}

struct Context {
    sink: Option<Arc<FileSink>>,
    console: Option<ConsoleSpec>,
    sink_errors: Arc<AtomicU64>,
    batch_limit: usize,
}

impl Context {
    fn write_batch(&self, batch: &mut Vec<LogRecord>) {
        if batch.is_empty() {
            return;
        }
        if let Some(sink) = &self.sink {
            if let Err(err) = sink.write_batch(batch) {
                self.report(&err.to_string());
            }
        }
        if let Some(spec) = &self.console {
            self.write_console(spec, batch);
        }
        batch.clear();
    }

    fn write_console(&self, spec: &ConsoleSpec, batch: &[LogRecord]) {
        let mut text = String::new();
        for record in batch {
            let line = if spec.ansi {
                record.render_ansi(&spec.format)
            } else {
                record.render(&spec.format)
            };
            text.push_str(&line);
            text.push('\n');
        }
        let mut stderr = std::io::stderr().lock();
        if let Err(err) = stderr.write_all(text.as_bytes()) {
            self.report(&err.to_string());
        }
    }

    fn flush_sink(&self) {
        if let Some(sink) = &self.sink {
            if let Err(err) = sink.flush() {
                self.report(&err.to_string());
            }
        }
    }

    fn report(&self, detail: &str) {
        let total = self.sink_errors.fetch_add(1, Ordering::Relaxed) + 1;
        if total == 1 || total.is_multiple_of(WRITE_ERROR_REPORT_INTERVAL) {
            let line = format!("[WARN] {WARN_MODULE} | 日志写入失败累计 {total} 次: {detail}\n");
            let mut stderr = std::io::stderr().lock();
            stderr.write_all(line.as_bytes()).unwrap_or_default();
        }
    }

    fn run(&self, receiver: &Receiver<Message>) {
        let mut batch: Vec<LogRecord> = Vec::new();
        loop {
            let first = match receiver.recv() {
                Ok(message) => message,
                Err(_) => break,
            };
            match first {
                Message::Record(record) => {
                    batch.push(*record);
                    loop {
                        if batch.len() >= self.batch_limit {
                            break;
                        }
                        match receiver.try_recv() {
                            Ok(Message::Record(record)) => batch.push(*record),
                            Ok(Message::Flush(ack)) => {
                                self.write_batch(&mut batch);
                                self.flush_sink();
                                let _ = ack.send(());
                            }
                            Err(TryRecvError::Empty) | Err(TryRecvError::Disconnected) => break,
                        }
                    }
                    self.write_batch(&mut batch);
                }
                Message::Flush(ack) => {
                    self.flush_sink();
                    let _ = ack.send(());
                }
            }
        }
        self.write_batch(&mut batch);
        self.flush_sink();
    }
}

pub(crate) struct Queue {
    sender: SyncSender<Message>,
    dropped: Arc<AtomicU64>,
}

impl Queue {
    pub(crate) fn offer(&self, record: LogRecord) -> bool {
        if self
            .sender
            .try_send(Message::Record(Box::new(record)))
            .is_ok()
        {
            return true;
        }
        self.dropped.fetch_add(1, Ordering::Relaxed);
        false
    }

    pub(crate) fn wait_drained(&self) -> bool {
        let (ack, waited) = mpsc::sync_channel(1);
        if self.sender.send(Message::Flush(ack)).is_err() {
            return false;
        }
        waited.recv().is_ok()
    }
}

pub(crate) struct LogWriter {
    queue: Option<Queue>,
    handle: Option<JoinHandle<()>>,
}

impl fmt::Debug for LogWriter {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter
            .debug_struct("LogWriter")
            .field("queue", &self.queue.is_some())
            .field("thread", &self.handle.is_some())
            .finish()
    }
}

impl LogWriter {
    pub(crate) fn start(config: WriterConfig) -> Option<Self> {
        if config.sink.is_none() && config.console.is_none() {
            return None;
        }
        let WriterConfig {
            queue_capacity,
            batch_limit,
            sink,
            console,
            sink_errors,
            dropped,
        } = config;
        let (sender, receiver) = mpsc::sync_channel(queue_capacity.max(1));
        let context = Context {
            sink,
            console,
            sink_errors: Arc::clone(&sink_errors),
            batch_limit: batch_limit.max(1),
        };
        let spawned = std::thread::Builder::new()
            .name(WRITER_THREAD_NAME.to_string())
            .spawn(move || context.run(&receiver));
        match spawned {
            Ok(handle) => Some(Self {
                queue: Some(Queue { sender, dropped }),
                handle: Some(handle),
            }),
            Err(_) => {
                sink_errors.fetch_add(1, Ordering::Relaxed);
                None
            }
        }
    }

    pub(crate) fn offer(&self, record: LogRecord) {
        if let Some(queue) = &self.queue {
            queue.offer(record);
        }
    }

    pub(crate) fn wait_drained(&self) -> bool {
        match &self.queue {
            Some(queue) => queue.wait_drained(),
            None => true,
        }
    }
}

impl Drop for LogWriter {
    fn drop(&mut self) {
        self.queue.take();
        if let Some(handle) = self.handle.take() {
            handle.join().unwrap_or_default();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;
    use std::path::{Path, PathBuf};
    use std::time::Duration;

    use super::*;
    use crate::file::FileOptions;
    use crate::level::Level;

    fn record(msg: &str) -> LogRecord {
        LogRecord::new(Level::Info, "gateway", msg, BTreeMap::new())
    }

    fn temp_dir(tag: &str) -> PathBuf {
        static SEQ: AtomicU64 = AtomicU64::new(0);
        let seq = SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!(
            "aurorix-log-writer-{tag}-{}-{seq}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("建临时目录");
        dir
    }

    fn writer_config(dir: &Path, capacity: usize) -> WriterConfig {
        let sink = FileSink::open(
            FileOptions::new(dir)
                .with_prefix("app")
                .with_error_prefix("app-err")
                .with_min_level(Level::Debug),
        )
        .expect("打开日志文件");
        WriterConfig {
            queue_capacity: capacity,
            batch_limit: capacity,
            sink: Some(Arc::new(sink)),
            console: None,
            sink_errors: Arc::new(AtomicU64::new(0)),
            dropped: Arc::new(AtomicU64::new(0)),
        }
    }

    fn app_lines(dir: &Path) -> Vec<String> {
        let mut paths: Vec<PathBuf> = std::fs::read_dir(dir)
            .expect("读临时目录")
            .map(|entry| entry.expect("目录项").path())
            .filter(|path| {
                path.file_name()
                    .and_then(|name| name.to_str())
                    .map(|name| name.starts_with("app-") && !name.starts_with("app-err-"))
                    .unwrap_or(false)
            })
            .collect();
        paths.sort();
        let mut lines = Vec::new();
        for path in paths {
            let text = std::fs::read_to_string(&path).expect("读日志文件");
            lines.extend(text.lines().map(str::to_string));
        }
        lines
    }

    #[test]
    fn queue_drops_records_when_full_without_blocking() {
        let dropped = Arc::new(AtomicU64::new(0));
        let (sender, _kept_alive) = mpsc::sync_channel(2);
        let queue = Queue {
            sender,
            dropped: Arc::clone(&dropped),
        };
        assert!(queue.offer(record("一")), "空队列需收下");
        assert!(queue.offer(record("二")), "未满队列需收下");
        assert!(!queue.offer(record("三")), "队列满时需丢弃");
        assert!(!queue.offer(record("四")), "队列满时需丢弃");
        assert_eq!(dropped.load(Ordering::Relaxed), 2, "丢弃计数需累计");
    }

    #[test]
    fn queue_shrinks_to_a_slow_writer_without_failing_the_sink() {
        let dir = temp_dir("full");
        let config = writer_config(&dir, 1);
        let dropped = Arc::clone(&config.dropped);
        let sink_errors = Arc::clone(&config.sink_errors);
        let writer = LogWriter::start(config).expect("写线程需启动");
        for index in 0..256 {
            writer.offer(record(&format!("第 {index} 条")));
        }
        assert!(writer.wait_drained(), "排空需得到应答");
        drop(writer);
        assert_eq!(
            sink_errors.load(Ordering::Relaxed),
            0,
            "落盘不得失败, 丢弃 {}",
            dropped.load(Ordering::Relaxed)
        );
        assert!(
            app_lines(&dir).len() <= 256,
            "丢弃后落盘条数不得超过写入条数"
        );
        std::fs::remove_dir_all(&dir).expect("清理临时目录");
    }

    #[test]
    fn writer_flushes_pending_records_on_drop() {
        let dir = temp_dir("drop-flush");
        let writer = LogWriter::start(writer_config(&dir, 64)).expect("写线程需启动");
        for index in 0..8 {
            writer.offer(record(&format!("第 {index} 条")));
        }
        drop(writer);
        assert_eq!(app_lines(&dir).len(), 8, "drop 后残余队列需落盘");
        std::fs::remove_dir_all(&dir).expect("清理临时目录");
    }

    #[test]
    fn writer_thread_ends_after_drop() {
        let dir = temp_dir("shutdown");
        let writer = LogWriter::start(writer_config(&dir, 8)).expect("写线程需启动");
        let start = std::time::Instant::now();
        drop(writer);
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "写线程需在 drop 时立即收尾"
        );
        std::fs::remove_dir_all(&dir).expect("清理临时目录");
    }
}
