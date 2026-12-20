//! Progress reporting for long operations (prepare/install).
//!
//! The callback receives a [`Progress`] value that serializes to plain JSON,
//! so the Tauri layer can forward it 1:1 as an event.

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    Metadata,
    Java,
    Client,
    Libraries,
    Natives,
    Assets,
    Loader,
    Processors,
    Done,
}

/// One progress update. `files_*`/`bytes_*` are for the current stage.
/// `bytes_total` may be 0 when unknown.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub stage: Stage,
    pub files_done: u64,
    pub files_total: u64,
    pub bytes_done: u64,
    pub bytes_total: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message: Option<String>,
}

impl Progress {
    pub fn stage(stage: Stage, message: impl Into<Option<String>>) -> Self {
        Self {
            stage,
            files_done: 0,
            files_total: 0,
            bytes_done: 0,
            bytes_total: 0,
            message: message.into(),
        }
    }
}

/// Progress callback. Cheap to clone; must be quick (it is called from
/// download tasks; byte updates are throttled to ~10 per second).
pub type ProgressFn = Arc<dyn Fn(Progress) + Send + Sync>;

/// A callback that ignores everything.
pub fn no_progress() -> ProgressFn {
    Arc::new(|_| {})
}

/// A callback that forwards into an unbounded tokio channel.
pub fn progress_channel() -> (ProgressFn, tokio::sync::mpsc::UnboundedReceiver<Progress>) {
    let (tx, rx) = tokio::sync::mpsc::unbounded_channel();
    (
        Arc::new(move |p| {
            let _ = tx.send(p);
        }),
        rx,
    )
}

/// Shared counters for one stage of parallel downloads.
pub(crate) struct Tracker {
    stage: Stage,
    cb: ProgressFn,
    files_done: AtomicU64,
    files_total: u64,
    bytes_done: AtomicU64,
    bytes_total: u64,
    last: Mutex<Instant>,
}

impl Tracker {
    pub fn new(stage: Stage, cb: ProgressFn, files_total: u64, bytes_total: u64) -> Arc<Self> {
        let t = Arc::new(Self {
            stage,
            cb,
            files_done: AtomicU64::new(0),
            files_total,
            bytes_done: AtomicU64::new(0),
            bytes_total,
            last: Mutex::new(Instant::now() - Duration::from_secs(1)),
        });
        t.emit(None);
        t
    }

    fn emit(&self, message: Option<String>) {
        (self.cb)(Progress {
            stage: self.stage,
            files_done: self.files_done.load(Ordering::Relaxed),
            files_total: self.files_total,
            bytes_done: self.bytes_done.load(Ordering::Relaxed),
            bytes_total: self.bytes_total,
            message,
        });
    }

    pub fn add_bytes(&self, n: u64) {
        self.bytes_done.fetch_add(n, Ordering::Relaxed);
        let mut last = self.last.lock().unwrap();
        if last.elapsed() >= Duration::from_millis(100) {
            *last = Instant::now();
            drop(last);
            self.emit(None);
        }
    }

    /// Undo bytes counted for a failed attempt.
    pub fn sub_bytes(&self, n: u64) {
        self.bytes_done.fetch_sub(n.min(self.bytes_done.load(Ordering::Relaxed)), Ordering::Relaxed);
    }

    pub fn file_done(&self, name: Option<String>) {
        self.files_done.fetch_add(1, Ordering::Relaxed);
        let mut last = self.last.lock().unwrap();
        let finished = self.files_done.load(Ordering::Relaxed) >= self.files_total;
        if finished || last.elapsed() >= Duration::from_millis(100) {
            *last = Instant::now();
            drop(last);
            self.emit(name);
        }
    }
}
