//! HTTP + the parallel, sha1-checked, resumable download engine.

use crate::error::{Error, IoCtx, Result};
use crate::progress::{ProgressFn, Stage, Tracker};
use crate::util;
use futures_util::StreamExt;
use serde::de::DeserializeOwned;
use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};
use tokio::io::AsyncWriteExt;

pub const USER_AGENT: &str = concat!("craftbert/", env!("CARGO_PKG_VERSION"));
const PARALLEL: usize = 16;
const ATTEMPTS: usize = 3;

/// Shared HTTP client.
pub fn client() -> &'static reqwest::Client {
    static C: OnceLock<reqwest::Client> = OnceLock::new();
    C.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(USER_AGENT)
            .connect_timeout(std::time::Duration::from_secs(20))
            .read_timeout(std::time::Duration::from_secs(60))
            .build()
            .expect("http client")
    })
}

pub async fn get_json<T: DeserializeOwned>(url: &str) -> Result<T> {
    let resp = client().get(url).send().await?.error_for_status()?;
    Ok(resp.json().await?)
}

pub async fn get_bytes(url: &str) -> Result<Vec<u8>> {
    let resp = client().get(url).send().await?.error_for_status()?;
    Ok(resp.bytes().await?.to_vec())
}

/// One file to fetch.
#[derive(Debug, Clone)]
pub struct DownloadTask {
    pub url: String,
    pub path: PathBuf,
    pub sha1: Option<String>,
    pub size: Option<u64>,
    /// Make the file executable after download (unix).
    pub executable: bool,
}

impl DownloadTask {
    pub fn new(url: impl Into<String>, path: impl Into<PathBuf>) -> Self {
        Self {
            url: url.into(),
            path: path.into(),
            sha1: None,
            size: None,
            executable: false,
        }
    }
    pub fn sha1(mut self, sha1: Option<String>) -> Self {
        self.sha1 = sha1.filter(|s| !s.is_empty());
        self
    }
    pub fn size(mut self, size: Option<u64>) -> Self {
        self.size = size.filter(|s| *s > 0);
        self
    }
}

/// How thoroughly existing files are checked before being skipped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verify {
    /// Existing file with right size (if known) is accepted.
    Size,
    /// Existing file must also match its sha1 (if known).
    Hash,
}

/// Is the file already there and valid?
pub fn is_valid(task: &DownloadTask, verify: Verify) -> bool {
    let Ok(meta) = std::fs::metadata(&task.path) else {
        return false;
    };
    if !meta.is_file() {
        return false;
    }
    if let Some(size) = task.size {
        if meta.len() != size {
            return false;
        }
    }
    if verify == Verify::Hash {
        if let Some(expected) = &task.sha1 {
            return util::sha1_file(&task.path).map(|h| h.eq_ignore_ascii_case(expected)).unwrap_or(false);
        }
    }
    true
}

/// Download all tasks in parallel (bounded), skipping valid existing files.
/// Duplicate target paths are fetched once.
pub async fn download_all(tasks: Vec<DownloadTask>, stage: Stage, verify: Verify, progress: &ProgressFn) -> Result<()> {
    let mut seen = std::collections::HashSet::new();
    let tasks: Vec<_> = tasks.into_iter().filter(|t| seen.insert(t.path.clone())).collect();
    // Check existing files off the async threads (hashing may take a while).
    let (todo, skipped) = tokio::task::spawn_blocking(move || {
        let mut todo = Vec::new();
        let mut skipped = 0u64;
        for t in tasks {
            if is_valid(&t, verify) {
                skipped += 1;
            } else {
                todo.push(t);
            }
        }
        (todo, skipped)
    })
    .await
    .map_err(|e| Error::Other(e.to_string()))?;

    let bytes_total = todo.iter().filter_map(|t| t.size).sum();
    let tracker = Tracker::new(stage, progress.clone(), todo.len() as u64, bytes_total);
    tracing::debug!(?stage, todo = todo.len(), skipped, "download batch");
    let mut results = futures_util::stream::iter(todo.into_iter().map(|t| {
        let tracker = tracker.clone();
        async move { download_one(&t, &tracker).await }
    }))
    .buffer_unordered(PARALLEL);
    let mut first_err = None;
    while let Some(r) = results.next().await {
        if let Err(e) = r {
            tracing::warn!("download failed: {e}");
            first_err.get_or_insert(e);
        }
    }
    match first_err {
        Some(e) => Err(e),
        None => Ok(()),
    }
}

/// Download a single file (with retries, resume and sha1 check).
pub async fn download_file(task: &DownloadTask, progress: &ProgressFn, stage: Stage) -> Result<()> {
    if is_valid(task, Verify::Hash) {
        return Ok(());
    }
    let tracker = Tracker::new(stage, progress.clone(), 1, task.size.unwrap_or(0));
    download_one(task, &tracker).await
}

async fn download_one(task: &DownloadTask, tracker: &Arc<Tracker>) -> Result<()> {
    let mut last_err = None;
    for attempt in 0..ATTEMPTS {
        match try_download(task, tracker, attempt > 0).await {
            Ok(()) => {
                tracker.file_done(task.path.file_name().map(|n| n.to_string_lossy().into_owned()));
                return Ok(());
            }
            Err(e) => {
                tracing::debug!(url = %task.url, attempt, "retry after error: {e}");
                last_err = Some(e);
                tokio::time::sleep(std::time::Duration::from_millis(300 * (attempt as u64 + 1))).await;
            }
        }
    }
    Err(last_err.unwrap())
}

fn part_path(path: &Path) -> PathBuf {
    let mut s = path.as_os_str().to_owned();
    s.push(".part");
    PathBuf::from(s)
}

async fn try_download(task: &DownloadTask, tracker: &Tracker, fresh: bool) -> Result<()> {
    util::ensure_parent(&task.path)?;
    let part = part_path(&task.path);
    if fresh {
        let _ = tokio::fs::remove_file(&part).await;
    }
    // Resume from an existing partial file.
    let mut have = tokio::fs::metadata(&part).await.map(|m| m.len()).unwrap_or(0);
    if let Some(size) = task.size {
        if have > size {
            have = 0;
        }
    }
    let mut req = client().get(&task.url);
    if have > 0 {
        req = req.header(reqwest::header::RANGE, format!("bytes={have}-"));
    }
    let resp = req.send().await.map_err(|e| Error::Download {
        url: task.url.clone(),
        reason: e.to_string(),
    })?;
    let status = resp.status();
    if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
        // Partial file is already complete (or garbage) - verify below / restart.
    } else if !status.is_success() {
        return Err(Error::Download {
            url: task.url.clone(),
            reason: format!("HTTP {status}"),
        });
    }
    let append = have > 0 && status == reqwest::StatusCode::PARTIAL_CONTENT;
    if status != reqwest::StatusCode::RANGE_NOT_SATISFIABLE {
        let mut file = tokio::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .append(append)
            .truncate(!append)
            .open(&part)
            .await
            .at(&part)?;
        if append {
            tracker.add_bytes(have);
        }
        let mut counted = if append { have } else { 0 };
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = match chunk {
                Ok(c) => c,
                Err(e) => {
                    tracker.sub_bytes(counted);
                    return Err(Error::Download {
                        url: task.url.clone(),
                        reason: e.to_string(),
                    });
                }
            };
            file.write_all(&chunk).await.at(&part)?;
            counted += chunk.len() as u64;
            tracker.add_bytes(chunk.len() as u64);
        }
        file.flush().await.at(&part)?;
        drop(file);
        if let Err(e) = verify_part(task, &part).await {
            tracker.sub_bytes(counted);
            return Err(e);
        }
    } else {
        verify_part(task, &part).await?;
    }
    tokio::fs::rename(&part, &task.path).await.at(&task.path)?;
    #[cfg(unix)]
    if task.executable {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&task.path, std::fs::Permissions::from_mode(0o755));
    }
    Ok(())
}

async fn verify_part(task: &DownloadTask, part: &Path) -> Result<()> {
    if let Some(expected) = &task.sha1 {
        let p = part.to_path_buf();
        let actual = tokio::task::spawn_blocking(move || util::sha1_file(&p))
            .await
            .map_err(|e| Error::Other(e.to_string()))??;
        if !actual.eq_ignore_ascii_case(expected) {
            let _ = tokio::fs::remove_file(part).await;
            return Err(Error::HashMismatch {
                path: task.path.clone(),
                expected: expected.clone(),
                actual,
            });
        }
    } else if let Some(size) = task.size {
        let len = tokio::fs::metadata(part).await.at(part)?.len();
        if len != size {
            let _ = tokio::fs::remove_file(part).await;
            return Err(Error::Download {
                url: task.url.clone(),
                reason: format!("size mismatch: expected {size}, got {len}"),
            });
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validity() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("f");
        std::fs::write(&p, b"abc").unwrap();
        let good = DownloadTask::new("x", &p)
            .sha1(Some("a9993e364706816aba3e25717850c26c9cd0d89d".into()))
            .size(Some(3));
        assert!(is_valid(&good, Verify::Hash));
        let bad = DownloadTask::new("x", &p).sha1(Some("00".into()));
        assert!(is_valid(&bad, Verify::Size));
        assert!(!is_valid(&bad, Verify::Hash));
        let wrong_size = DownloadTask::new("x", &p).size(Some(4));
        assert!(!is_valid(&wrong_size, Verify::Size));
        assert!(!is_valid(&DownloadTask::new("x", dir.path().join("missing")), Verify::Size));
    }
}
