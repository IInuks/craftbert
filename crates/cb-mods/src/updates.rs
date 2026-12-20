//! Update checks and identification of files of unknown origin.

use crate::error::{IoCtx, Result};
use crate::hash::hash_file;
use crate::lock::{LockDep, LockEntry, ModsLock, DISABLED_SUFFIX};
use crate::mods::Mods;
use crate::resolve::{InstallPlan, ResolveRequest};
use crate::source::{LocalHashes, UpdateQuery};
use crate::types::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Update {
    pub entry: LockEntry,
    pub new_version: Version,
}

/// A file in the game dir that is not in the lock.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Identified {
    pub filename: String,
    pub kind: Kind,
    pub enabled: bool,
    pub hashes: Hashes,
    /// Found on a source (None = unknown).
    pub version: Option<Version>,
    pub title: Option<String>,
}

/// Kinds that are scanned for unknown files.
pub const SCAN_KINDS: [Kind; 3] = [Kind::Mod, Kind::Resourcepack, Kind::Shader];

impl Mods {
    /// Checks all lock entries (Modrinth by sha1 via `version_files/update`,
    /// CurseForge via the project's files) for newer versions for the target.
    pub async fn check_updates(&self, target: &Target) -> Result<Vec<Update>> {
        let lock = ModsLock::load(&target.lock_path)?;
        let mut out = Vec::new();
        for src in [SourceId::Modrinth, SourceId::CurseForge] {
            let Ok(source) = self.source(src) else {
                continue;
            };
            let entries: Vec<&LockEntry> =
                lock.entries.iter().filter(|e| e.source == src).collect();
            if entries.is_empty() {
                continue;
            }
            let queries: Vec<UpdateQuery> = entries
                .iter()
                .map(|e| UpdateQuery {
                    project_id: e.project_id.clone(),
                    version_id: e.version_id.clone(),
                    sha1: e.hashes.sha1.clone(),
                    kind: e.kind,
                })
                .collect();
            let latest = source.latest(&queries, target).await?;
            for (e, v) in entries.into_iter().zip(latest) {
                let Some(v) = v else { continue };
                if v.id != e.version_id && v.primary_file().is_some() {
                    out.push(Update {
                        entry: e.clone(),
                        new_version: v,
                    });
                }
            }
        }
        Ok(out)
    }

    /// Plan for applying updates (also pulls in new required dependencies).
    pub async fn plan_updates(&self, target: &Target, updates: &[Update]) -> Result<InstallPlan> {
        let reqs: Vec<ResolveRequest> = updates
            .iter()
            .map(|u| {
                ResolveRequest::new(u.entry.source, &u.entry.project_id)
                    .with_version(&u.new_version.id)
            })
            .collect();
        self.resolve(target, &reqs).await
    }

    /// Finds files in mods/, resourcepacks/, shaderpacks/ that are not in the lock and
    /// identifies them via Modrinth (sha512) and CurseForge (fingerprint).
    /// With `adopt`, they are added to the lock (`Local` if unknown).
    pub async fn scan_unknown(&self, target: &Target, adopt: bool) -> Result<Vec<Identified>> {
        let mut lock = ModsLock::load(&target.lock_path)?;
        let mut found: Vec<(Identified, LocalHashes)> = Vec::new();
        for kind in SCAN_KINDS {
            let dir = target.folder(kind);
            let rd = match std::fs::read_dir(&dir) {
                Ok(r) => r,
                Err(_) => continue,
            };
            for ent in rd {
                let ent = ent.ctx(&dir)?;
                if !ent.file_type().ctx(ent.path())?.is_file() {
                    continue;
                }
                let name = ent.file_name().to_string_lossy().to_string();
                let (base, enabled) = match name.strip_suffix(DISABLED_SUFFIX) {
                    Some(b) => (b.to_string(), false),
                    None => (name.clone(), true),
                };
                let ok_ext = if kind == Kind::Mod {
                    base.ends_with(".jar")
                } else {
                    base.ends_with(".zip")
                };
                if !ok_ext || lock.find_file(kind, &base).is_some() {
                    continue;
                }
                let h = hash_file(&ent.path())?;
                found.push((
                    Identified {
                        filename: base,
                        kind,
                        enabled,
                        hashes: Hashes {
                            sha1: Some(h.sha1.clone()),
                            sha512: Some(h.sha512.clone()),
                            murmur2: Some(h.murmur2),
                        },
                        version: None,
                        title: None,
                    },
                    h,
                ));
            }
        }
        for src in [SourceId::Modrinth, SourceId::CurseForge] {
            let Ok(source) = self.source(src) else {
                continue;
            };
            let idx: Vec<usize> = (0..found.len())
                .filter(|&i| found[i].0.version.is_none())
                .collect();
            if idx.is_empty() {
                break;
            }
            let hashes: Vec<LocalHashes> = idx.iter().map(|&i| found[i].1.clone()).collect();
            let res = match source.identify(&hashes).await {
                Ok(r) => r,
                Err(e) => {
                    tracing::warn!("identify via {}: {e}", source.name());
                    continue;
                }
            };
            let mut pids = Vec::new();
            for (&i, v) in idx.iter().zip(res) {
                if let Some(v) = &v {
                    pids.push(v.project_id.clone());
                }
                found[i].0.version = v;
            }
            if let Ok(projects) = source.projects(&pids).await {
                for (f, _) in found.iter_mut() {
                    if let Some(v) = &f.version {
                        if v.source == src {
                            if let Some(p) = projects.iter().find(|p| p.id == v.project_id) {
                                f.title = Some(p.title.clone());
                            }
                        }
                    }
                }
                if adopt {
                    for (f, _) in found
                        .iter()
                        .filter(|(f, _)| f.version.as_ref().is_some_and(|v| v.source == src))
                    {
                        let v = f.version.as_ref().unwrap();
                        let slug = projects
                            .iter()
                            .find(|p| p.id == v.project_id)
                            .map(|p| p.slug.clone())
                            .unwrap_or_default();
                        lock.upsert(LockEntry {
                            source: src,
                            project_id: v.project_id.clone(),
                            version_id: v.id.clone(),
                            version_number: v.version_number.clone(),
                            title: f.title.clone().unwrap_or_default(),
                            slug,
                            filename: f.filename.clone(),
                            kind: f.kind,
                            hashes: f.hashes.clone(),
                            url: v
                                .files
                                .iter()
                                .find(|x| x.filename == f.filename)
                                .and_then(|x| x.url.clone()),
                            enabled: f.enabled,
                            set: None,
                            required_by: vec![],
                            dependencies: v
                                .dependencies
                                .iter()
                                .filter(|d| d.kind != DependencyKind::Embedded)
                                .filter_map(|d| {
                                    Some(LockDep {
                                        project_id: d.project_id.clone()?,
                                        kind: d.kind,
                                    })
                                })
                                .collect(),
                        });
                    }
                }
            }
        }
        if adopt {
            for (f, _) in found.iter().filter(|(f, _)| f.version.is_none()) {
                lock.upsert(LockEntry {
                    source: SourceId::Local,
                    project_id: String::new(),
                    version_id: String::new(),
                    version_number: String::new(),
                    title: String::new(),
                    slug: String::new(),
                    filename: f.filename.clone(),
                    kind: f.kind,
                    hashes: f.hashes.clone(),
                    url: None,
                    enabled: f.enabled,
                    set: None,
                    required_by: vec![],
                    dependencies: vec![],
                });
            }
            lock.save(&target.lock_path)?;
        }
        Ok(found.into_iter().map(|(f, _)| f).collect())
    }
}
