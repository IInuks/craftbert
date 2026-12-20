//! Dependency resolution: project/version → `InstallPlan`.

use crate::error::{Error, Result};
use crate::lock::{LockDep, LockEntry, ModsLock};
use crate::mods::Mods;
use crate::types::*;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};

/// What the user wants installed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResolveRequest {
    pub source: SourceId,
    pub project_id: String,
    /// A specific version / file; None = best version for the target.
    pub version_id: Option<String>,
}

impl ResolveRequest {
    pub fn new(source: SourceId, project_id: impl Into<String>) -> Self {
        ResolveRequest {
            source,
            project_id: project_id.into(),
            version_id: None,
        }
    }
    pub fn with_version(mut self, v: impl Into<String>) -> Self {
        self.version_id = Some(v.into());
        self
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "lowercase")]
pub enum PlanAction {
    Install,
    /// Replaces an installed version.
    Upgrade {
        from_version: String,
        from_filename: String,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanItem {
    pub source: SourceId,
    pub project_id: String,
    pub title: String,
    pub slug: String,
    pub kind: Kind,
    pub version: Version,
    pub file: VersionFile,
    pub action: PlanAction,
    /// Empty = requested by the user; otherwise the projects that need it.
    pub required_by: Vec<String>,
}

impl PlanItem {
    pub(crate) fn lock_deps(&self) -> Vec<LockDep> {
        self.version
            .dependencies
            .iter()
            .filter(|d| d.kind != DependencyKind::Embedded)
            .filter_map(|d| {
                Some(LockDep {
                    project_id: d.project_id.clone()?,
                    kind: d.kind,
                })
            })
            .collect()
    }
}

/// An optional dependency, shown separately; add it as a request to install it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OptionalDep {
    pub source: SourceId,
    pub project_id: String,
    pub title: String,
    pub wanted_by: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Conflict {
    pub project: String,
    pub other: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Missing {
    pub source: SourceId,
    pub project_id: String,
    pub title: String,
    pub required_by: Option<String>,
    pub reason: String,
}

/// File that the author does not allow to be downloaded by launchers (CurseForge).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManualDownload {
    pub source: SourceId,
    pub project_id: String,
    pub title: String,
    pub filename: String,
    pub kind: Kind,
    /// Project page where the user can download it; put the file into `kind.folder()`.
    pub page_url: String,
}

#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct InstallPlan {
    pub items: Vec<PlanItem>,
    pub optional: Vec<OptionalDep>,
    pub conflicts: Vec<Conflict>,
    pub missing: Vec<Missing>,
    pub manual: Vec<ManualDownload>,
    /// Titles of requested/required projects that are already installed in the chosen version.
    pub already_installed: Vec<String>,
    /// Lock entries to remove (mod sets: entries no longer in the set).
    pub remove: Vec<LockEntry>,
    /// Building block the new entries belong to.
    pub set: Option<String>,
    pub warnings: Vec<String>,
}

impl InstallPlan {
    /// No conflicts and nothing missing.
    pub fn is_clean(&self) -> bool {
        self.conflicts.is_empty() && self.missing.is_empty()
    }
    pub fn is_empty(&self) -> bool {
        self.items.is_empty() && self.remove.is_empty()
    }
}

struct Job {
    source: SourceId,
    project_id: String,
    version_id: Option<String>,
    required_by: Option<String>,
}

impl Mods {
    /// Resolves the requested projects for `target` including required dependencies
    /// (recursively), incompatibilities and already installed content.
    pub async fn resolve(
        &self,
        target: &Target,
        requests: &[ResolveRequest],
    ) -> Result<InstallPlan> {
        let lock = ModsLock::load(&target.lock_path)?;
        self.resolve_with_lock(target, &lock, requests).await
    }

    pub(crate) async fn resolve_with_lock(
        &self,
        target: &Target,
        lock: &ModsLock,
        requests: &[ResolveRequest],
    ) -> Result<InstallPlan> {
        let mut plan = InstallPlan::default();
        let mut queue: VecDeque<Job> = requests
            .iter()
            .map(|r| Job {
                source: r.source,
                project_id: r.project_id.clone(),
                version_id: r.version_id.clone(),
                required_by: None,
            })
            .collect();
        // (source, project id) → index in plan.items (None if handled otherwise)
        let mut seen: HashMap<(SourceId, String), Option<usize>> = HashMap::new();
        let mut optional: Vec<(SourceId, String, String)> = vec![];
        let mut incompatible: Vec<(String, SourceId, String)> = vec![]; // (who, source, pid)
        let mut titles: HashMap<(SourceId, String), String> = HashMap::new();

        while let Some(mut job) = queue.pop_front() {
            let source = self.source(job.source)?;
            // Dependency given only by version id.
            if job.project_id.is_empty() {
                let Some(vid) = job.version_id.clone() else {
                    continue;
                };
                match source.version("", &vid).await {
                    Ok(v) => job.project_id = v.project_id,
                    Err(e) => {
                        plan.warnings.push(format!("dependency version {vid}: {e}"));
                        continue;
                    }
                }
            }
            let key = (job.source, job.project_id.clone());
            if let Some(idx) = seen.get(&key) {
                if let (Some(i), Some(by)) = (idx, &job.required_by) {
                    if !plan.items[*i].required_by.contains(by) {
                        plan.items[*i].required_by.push(by.clone());
                    }
                }
                continue;
            }
            seen.insert(key.clone(), None);
            let is_dep = job.required_by.is_some();
            let parent_title = job
                .required_by
                .as_ref()
                .and_then(|p| titles.get(&(job.source, p.clone())).cloned())
                .or(job.required_by.clone());

            let project = match source.project(&job.project_id).await {
                Ok(p) => p,
                Err(Error::NotFound(_)) => {
                    plan.missing.push(Missing {
                        source: job.source,
                        project_id: job.project_id.clone(),
                        title: job.project_id.clone(),
                        required_by: parent_title,
                        reason: "project not found".into(),
                    });
                    continue;
                }
                Err(e) => return Err(e),
            };
            // Use the canonical id (requests may use slugs).
            let pid = project.id.clone();
            seen.insert((job.source, pid.clone()), None);
            titles.insert((job.source, pid.clone()), project.title.clone());
            if project.kind == Kind::Modpack {
                plan.warnings.push(format!(
                    "{} is a modpack; import it as a new instance instead",
                    project.title
                ));
                continue;
            }
            let installed = lock.find(job.source, &pid).or_else(|| {
                if is_dep {
                    lock.find_similar(&project.slug, &project.title)
                } else {
                    None
                }
            });

            // A dependency that is installed in any version is good enough.
            if is_dep && job.version_id.is_none() && installed.is_some() {
                plan.already_installed.push(project.title.clone());
                continue;
            }

            let filter = target.filter(project.kind);
            let mut version = None;
            if let Some(vid) = &job.version_id {
                match source.version(&pid, vid).await {
                    Ok(v) if v.matches(&filter) => version = Some(v),
                    Ok(v) if !is_dep => {
                        plan.warnings.push(format!(
                            "{} {} is not made for {} {:?}",
                            project.title, v.version_number, target.mc_version, target.loader
                        ));
                        version = Some(v);
                    }
                    // pinned dependency version does not fit → pick the best one instead
                    Ok(_) | Err(Error::NotFound(_)) => {}
                    Err(e) => return Err(e),
                }
            }
            if version.is_none() {
                let vs = source.versions(&pid, &filter).await?;
                version = pick_best(&vs, &filter).cloned();
            }
            let Some(version) = version else {
                if is_dep && installed.is_some() {
                    continue;
                }
                plan.missing.push(Missing {
                    source: job.source,
                    project_id: pid,
                    title: project.title.clone(),
                    required_by: parent_title,
                    reason: format!(
                        "no version for Minecraft {}{}",
                        target.mc_version,
                        if project.kind.uses_loader() {
                            format!(" / {:?}", target.loader)
                        } else {
                            String::new()
                        }
                    ),
                });
                continue;
            };

            // dependencies
            for d in &version.dependencies {
                match d.kind {
                    DependencyKind::Required => queue.push_back(Job {
                        source: job.source,
                        project_id: d.project_id.clone().unwrap_or_default(),
                        version_id: d.version_id.clone(),
                        required_by: Some(pid.clone()),
                    }),
                    DependencyKind::Optional => {
                        if let Some(dp) = &d.project_id {
                            optional.push((job.source, dp.clone(), project.title.clone()));
                        }
                    }
                    DependencyKind::Incompatible => {
                        if let Some(dp) = &d.project_id {
                            incompatible.push((project.title.clone(), job.source, dp.clone()));
                        }
                    }
                    DependencyKind::Embedded => {}
                }
            }

            let action = match installed {
                Some(e) if e.source == job.source && e.version_id == version.id => {
                    plan.already_installed.push(project.title.clone());
                    continue;
                }
                Some(e) => PlanAction::Upgrade {
                    from_version: e.version_id.clone(),
                    from_filename: e.filename.clone(),
                },
                None => PlanAction::Install,
            };
            let Some(file) = version.primary_file().cloned() else {
                continue;
            };
            if file.url.is_none() {
                plan.manual.push(ManualDownload {
                    source: job.source,
                    project_id: pid.clone(),
                    title: project.title.clone(),
                    filename: file.filename.clone(),
                    kind: project.kind,
                    page_url: project.url.clone(),
                });
                continue;
            }
            seen.insert((job.source, pid.clone()), Some(plan.items.len()));
            plan.items.push(PlanItem {
                source: job.source,
                project_id: pid,
                title: project.title,
                slug: project.slug,
                kind: project.kind,
                version,
                file,
                action,
                required_by: job.required_by.into_iter().collect(),
            });
        }

        // incompatibilities: new item vs installed/planned
        let planned: HashSet<(SourceId, &str)> = plan
            .items
            .iter()
            .map(|i| (i.source, i.project_id.as_str()))
            .collect();
        for (who, src, pid) in &incompatible {
            let hit = lock
                .find(*src, pid)
                .filter(|e| e.enabled)
                .map(|e| e.display_name().to_string())
                .or_else(|| {
                    plan.items
                        .iter()
                        .find(|i| i.source == *src && &i.project_id == pid)
                        .map(|i| i.title.clone())
                });
            if let Some(other) = hit {
                plan.conflicts.push(Conflict {
                    project: who.clone(),
                    other,
                    reason: format!("{who} is incompatible with it"),
                });
            }
        }
        // installed entries that declared incompatibility with a planned project
        for e in lock.entries.iter().filter(|e| e.enabled) {
            for d in e
                .dependencies
                .iter()
                .filter(|d| d.kind == DependencyKind::Incompatible)
            {
                if let Some(item) = plan
                    .items
                    .iter()
                    .find(|i| i.source == e.source && i.project_id == d.project_id)
                {
                    plan.conflicts.push(Conflict {
                        project: e.display_name().to_string(),
                        other: item.title.clone(),
                        reason: format!("installed {} is incompatible with it", e.display_name()),
                    });
                }
            }
        }

        // optional deps not installed/planned
        let mut seen_opt = HashSet::new();
        let wanted: Vec<_> = optional
            .into_iter()
            .filter(|(s, p, _)| {
                !planned.contains(&(*s, p.as_str()))
                    && lock.find(*s, p).is_none()
                    && seen_opt.insert((*s, p.clone()))
            })
            .collect();
        for src in [SourceId::Modrinth, SourceId::CurseForge] {
            let ids: Vec<String> = wanted
                .iter()
                .filter(|w| w.0 == src)
                .map(|w| w.1.clone())
                .collect();
            if ids.is_empty() {
                continue;
            }
            let projects = self.source(src)?.projects(&ids).await.unwrap_or_default();
            for (s, p, by) in wanted.iter().filter(|w| w.0 == src) {
                let Some(proj) = projects.iter().find(|x| &x.id == p) else {
                    continue;
                };
                if lock.find_similar(&proj.slug, &proj.title).is_some() {
                    continue;
                }
                plan.optional.push(OptionalDep {
                    source: *s,
                    project_id: p.clone(),
                    title: proj.title.clone(),
                    wanted_by: by.clone(),
                });
            }
        }
        Ok(plan)
    }
}
