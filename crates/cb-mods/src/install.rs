//! Applying plans: download (hash-checked) into the game dir, keep the lock file,
//! enable/disable/remove.

use crate::error::{Error, IoCtx, Result};
use crate::http::Http;
use crate::lock::{LockEntry, ModsLock, DISABLED_SUFFIX};
use crate::mods::Mods;
use crate::resolve::{InstallPlan, PlanAction};
use crate::types::*;
use futures::{StreamExt, TryStreamExt};
use serde::{Deserialize, Serialize};
use sha1::Digest;
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Progress {
    pub done: usize,
    pub total: usize,
    /// File that just finished.
    pub current: String,
}

pub type ProgressFn<'a> = &'a (dyn Fn(Progress) + Send + Sync);

/// No-op progress callback.
pub fn no_progress(_: Progress) {}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ApplyReport {
    pub installed: Vec<String>,
    pub upgraded: Vec<String>,
    pub removed: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct RemoveReport {
    pub removed: Option<LockEntry>,
    /// Installed entries that required the removed project.
    pub broken_dependents: Vec<String>,
    /// Entries that were only installed as dependency of the removed project.
    pub orphans: Vec<String>,
}

/// Rejects names that would escape the target folder.
pub fn safe_name(name: &str) -> Result<&str> {
    if name.is_empty() || name.contains('/') || name.contains('\\') || name == "." || name == ".." {
        return Err(Error::UnsafePath(name.to_string()));
    }
    Ok(name)
}

/// Downloads `url` to `dest` (via `<dest>.part`), checking sha512 or sha1 if given.
pub async fn download_verified(http: &Http, url: &str, dest: &Path, hashes: &Hashes) -> Result<()> {
    if let Some(dir) = dest.parent() {
        tokio::fs::create_dir_all(dir).await.ctx(dir)?;
    }
    static COUNTER: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let n = COUNTER.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let part = PathBuf::from(format!(
        "{}.{}-{n}.part",
        dest.display(),
        std::process::id()
    ));
    let resp = http.send("download", |c| c.get(url)).await?;
    let mut file = tokio::fs::File::create(&part).await.ctx(&part)?;
    let mut s1 = sha1::Sha1::new();
    let mut s512 = sha2::Sha512::new();
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.try_next().await? {
        s1.update(&chunk);
        s512.update(&chunk);
        file.write_all(&chunk).await.ctx(&part)?;
    }
    file.flush().await.ctx(&part)?;
    drop(file);
    let check = |expected: &Option<String>, actual: String| -> Result<()> {
        match expected {
            Some(e) if !e.eq_ignore_ascii_case(&actual) => Err(Error::HashMismatch {
                file: dest.display().to_string(),
                expected: e.clone(),
                actual,
            }),
            _ => Ok(()),
        }
    };
    let res = if hashes.sha512.is_some() {
        check(&hashes.sha512, hex::encode(s512.finalize()))
    } else {
        check(&hashes.sha1, hex::encode(s1.finalize()))
    };
    if let Err(e) = res {
        let _ = tokio::fs::remove_file(&part).await;
        return Err(e);
    }
    tokio::fs::rename(&part, dest).await.ctx(dest)
}

impl Mods {
    /// Executes a plan: downloads all items (parallel, hash-checked), replaces upgraded
    /// files, removes `plan.remove`, updates `mods.lock.toml`.
    /// Conflicts/missing entries are not checked here — the UI decides (see `InstallPlan::is_clean`).
    pub async fn apply(
        &self,
        plan: &InstallPlan,
        target: &Target,
        progress: ProgressFn<'_>,
    ) -> Result<ApplyReport> {
        let mut lock = ModsLock::load(&target.lock_path)?;
        let total = plan.items.len();
        let mut report = ApplyReport::default();

        // Keep the disabled state of upgraded entries.
        let downloads = plan.items.iter().map(|item| {
            let old = lock
                .find(item.source, &item.project_id)
                .cloned()
                .or_else(|| match &item.action {
                    PlanAction::Upgrade { from_filename, .. } => {
                        lock.find_file(item.kind, from_filename).cloned()
                    }
                    PlanAction::Install => None,
                });
            let enabled = old.as_ref().is_none_or(|o| o.enabled);
            let http = self.http.clone();
            async move {
                let name = safe_name(&item.file.filename)?;
                let folder = target.folder(item.kind);
                let mut dest = folder.join(name);
                if !enabled {
                    dest = folder.join(format!("{name}{DISABLED_SUFFIX}"));
                }
                let url = item.file.url.as_deref().ok_or_else(|| {
                    Error::Other(format!("{} needs a manual download", item.title))
                })?;
                download_verified(&http, url, &dest, &item.file.hashes).await?;
                Ok::<_, Error>((item, old, enabled))
            }
        });
        let mut stream = futures::stream::iter(downloads).buffer_unordered(6);
        let mut done = 0;
        let mut results = Vec::new();
        while let Some(r) = stream.next().await {
            let (item, old, enabled) = r?;
            done += 1;
            progress(Progress {
                done,
                total,
                current: item.file.filename.clone(),
            });
            results.push((item, old, enabled));
        }
        drop(stream);

        for (item, old, enabled) in results {
            let mut required_by = item.required_by.clone();
            // only directly requested items belong to the set, not their dependencies
            let mut set = if item.required_by.is_empty() {
                plan.set.clone()
            } else {
                None
            };
            if let Some(old) = &old {
                // remove the old file if the name changed
                if old.filename != item.file.filename || old.kind != item.kind {
                    let p = target.game_dir.join(old.rel_path());
                    let _ = std::fs::remove_file(&p);
                    lock.remove_file(old.kind, &old.filename);
                }
                for r in &old.required_by {
                    if !required_by.contains(r) {
                        required_by.push(r.clone());
                    }
                }
                // a user pick stays a user pick
                if old.required_by.is_empty() && old.source == item.source {
                    required_by.clear();
                }
                if set.is_none() {
                    set = old.set.clone();
                }
                report.upgraded.push(item.title.clone());
            } else {
                report.installed.push(item.title.clone());
            }
            lock.upsert(LockEntry {
                source: item.source,
                project_id: item.project_id.clone(),
                version_id: item.version.id.clone(),
                version_number: item.version.version_number.clone(),
                title: item.title.clone(),
                slug: item.slug.clone(),
                filename: item.file.filename.clone(),
                kind: item.kind,
                hashes: item.file.hashes.clone(),
                url: item.file.url.clone(),
                enabled,
                set,
                required_by,
                dependencies: item.lock_deps(),
            });
        }

        for e in &plan.remove {
            let p = target.game_dir.join(e.rel_path());
            if p.exists() {
                std::fs::remove_file(&p).ctx(&p)?;
            }
            lock.remove_file(e.kind, &e.filename);
            report.removed.push(e.display_name().to_string());
        }
        lock.save(&target.lock_path)?;
        Ok(report)
    }
}

/// Enables/disables a file by renaming it (`.disabled` suffix) and updates the lock.
/// Works for files not in the lock too.
pub fn set_enabled(target: &Target, kind: Kind, filename: &str, enabled: bool) -> Result<()> {
    let base = filename.strip_suffix(DISABLED_SUFFIX).unwrap_or(filename);
    safe_name(base)?;
    let folder = target.folder(kind);
    let on = folder.join(base);
    let off = folder.join(format!("{base}{DISABLED_SUFFIX}"));
    let (from, to) = if enabled { (&off, &on) } else { (&on, &off) };
    if from.exists() {
        std::fs::rename(from, to).ctx(from)?;
    } else if !to.exists() {
        return Err(Error::NotFound(format!("{}", on.display())));
    }
    let mut lock = ModsLock::load(&target.lock_path)?;
    if let Some(e) = lock
        .entries
        .iter_mut()
        .find(|e| e.kind == kind && e.filename == base)
    {
        e.enabled = enabled;
        lock.save(&target.lock_path)?;
    }
    Ok(())
}

/// Deletes a file and its lock entry; reports dependents and orphaned dependencies.
pub fn remove(target: &Target, kind: Kind, filename: &str) -> Result<RemoveReport> {
    let base = filename.strip_suffix(DISABLED_SUFFIX).unwrap_or(filename);
    safe_name(base)?;
    let folder = target.folder(kind);
    for p in [
        folder.join(base),
        folder.join(format!("{base}{DISABLED_SUFFIX}")),
    ] {
        if p.exists() {
            std::fs::remove_file(&p).ctx(&p)?;
        }
    }
    let mut lock = ModsLock::load(&target.lock_path)?;
    let mut report = RemoveReport {
        removed: lock.remove_file(kind, base),
        ..Default::default()
    };
    if let Some(r) = &report.removed {
        if r.source != SourceId::Local {
            for e in &mut lock.entries {
                if e.dependencies
                    .iter()
                    .any(|d| d.kind == DependencyKind::Required && d.project_id == r.project_id)
                {
                    report.broken_dependents.push(e.display_name().to_string());
                }
                if e.required_by.contains(&r.project_id) {
                    if e.required_by.len() == 1 {
                        // keep the marker so it is not mistaken for a user pick
                        report.orphans.push(e.display_name().to_string());
                    } else {
                        e.required_by.retain(|p| p != &r.project_id);
                    }
                }
            }
        }
        lock.save(&target.lock_path)?;
    }
    Ok(report)
}
