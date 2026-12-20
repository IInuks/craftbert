//! Mod commands (cb-mods): search, resolve/apply, installed list, enable/remove,
//! updates, building blocks (sets), modpacks. Every change takes a time-capsule
//! snapshot first.

use crate::backend::Backend;
use crate::error::{ApiError, ApiResult};
use crate::instances::{core_loader, target};
use crate::util;
use cb_core::Instance;
use cb_mods::{Kind, LockEntry, ModSet, ModsLock, ResolveRequest, SetStore, SourceId, Target};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

const LOADER_CATS: &[&str] = &["fabric", "forge", "neoforge", "quilt", "iris", "optifine", "canvas", "vanilla", "datapack", "minecraft"];
const HIT_COLORS: &[&str] = &["#3f8f6b", "#5b4a9c", "#2e6f9e", "#b5832d", "#3a7d44", "#356b8c", "#7a5c99", "#a2573a", "#6b6b8f", "#8f6a3a", "#2f6d8a", "#7d3b3b"];

pub fn kind_str(k: Kind) -> &'static str {
    match k {
        Kind::Mod => "mod",
        Kind::Resourcepack => "resourcepack",
        Kind::Shader => "shader",
        Kind::Modpack => "modpack",
        Kind::Datapack => "datapack",
    }
}

fn parse_kind(s: &str) -> Kind {
    match s {
        "resourcepack" => Kind::Resourcepack,
        "shader" => Kind::Shader,
        "modpack" => Kind::Modpack,
        "datapack" => Kind::Datapack,
        _ => Kind::Mod,
    }
}

fn parse_source(s: &str) -> ApiResult<SourceId> {
    match s {
        "modrinth" => Ok(SourceId::Modrinth),
        "curseforge" => Ok(SourceId::CurseForge),
        o => Err(ApiError::invalid(format!("Unbekannte Quelle: {o}"))),
    }
}

fn source_str(s: SourceId) -> &'static str {
    match s {
        SourceId::Local => "unknown",
        o => o.as_str(),
    }
}

/// Files in the content folders that the lock does not know: (file name without `.disabled`, kind).
pub fn untracked_files(t: &Target, lock: &ModsLock) -> Vec<(String, Kind)> {
    let mut out = Vec::new();
    for kind in [Kind::Mod, Kind::Resourcepack, Kind::Shader, Kind::Datapack] {
        let Ok(rd) = std::fs::read_dir(t.folder(kind)) else { continue };
        for e in rd.flatten() {
            if !e.path().is_file() {
                continue;
            }
            let name = e.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') || name.ends_with(".part") || name.ends_with(".tmp") {
                continue;
            }
            let base = name.strip_suffix(".disabled").unwrap_or(&name).to_string();
            if kind == Kind::Mod && !base.to_lowercase().ends_with(".jar") {
                continue;
            }
            if lock.find_file(kind, &base).is_none() {
                out.push((base, kind));
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    out
}

fn pretty_name(file: &str) -> String {
    let n = file.strip_suffix(".disabled").unwrap_or(file);
    n.trim_end_matches(".jar").trim_end_matches(".zip").to_string()
}

#[derive(Debug, Deserialize, Default)]
pub struct UiFilter {
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub sort: Option<String>,
    #[serde(default)]
    pub sources: Vec<String>,
    #[serde(default)]
    pub mc_version: Option<String>,
    #[serde(default)]
    pub loader: Option<String>,
    #[serde(default)]
    pub offset: Option<u32>,
    #[serde(default)]
    pub limit: Option<u32>,
}

#[derive(Debug, Deserialize)]
pub struct UiSourceRef {
    pub source: String,
    pub project_id: String,
}

#[derive(Debug, Deserialize)]
pub struct UiProject {
    #[serde(default)]
    pub key: String,
    pub source: UiSourceRef,
}

pub fn hit_json(h: &cb_mods::Hit) -> Value {
    let loaders: Vec<&String> = h.categories.iter().filter(|c| LOADER_CATS.contains(&c.as_str())).collect();
    let cats: Vec<&String> = h.categories.iter().filter(|c| !LOADER_CATS.contains(&c.as_str())).collect();
    let key = if h.slug.is_empty() { h.sources.first().map(|s| s.project_id.clone()).unwrap_or_default() } else { h.slug.clone() };
    let color = HIT_COLORS[key.bytes().fold(7usize, |a, b| a.wrapping_mul(31).wrapping_add(b as usize)) % HIT_COLORS.len()];
    json!({
        "key": key,
        "title": h.title,
        "author": h.author,
        "description": h.description,
        "downloads": h.downloads,
        "updated": h.updated,
        "kinds": [kind_str(h.kind)],
        "loaders": loaders,
        "categories": cats,
        "color": color,
        "icon_url": h.icon_url,
        "sources": h.sources.iter().map(|s| json!({"source": source_str(s.source), "project_id": s.project_id, "url": s.url})).collect::<Vec<_>>(),
    })
}

pub fn project_json(p: &cb_mods::Project) -> Value {
    let mut loaders: Vec<&String> = p.categories.iter().filter(|c| LOADER_CATS.contains(&c.as_str())).chain(p.loaders.iter()).collect();
    loaders.sort();
    loaders.dedup();
    let cats: Vec<&String> = p.categories.iter().filter(|c| !LOADER_CATS.contains(&c.as_str())).collect();
    json!({
        "id": p.id,
        "slug": p.slug,
        "source": source_str(p.source),
        "title": p.title,
        "author": p.author,
        "description": p.description,
        "body": p.body,
        "body_format": match p.body_format { cb_mods::BodyFormat::Markdown => "markdown", cb_mods::BodyFormat::Html => "html" },
        "icon_url": p.icon_url,
        "downloads": p.downloads,
        "follows": p.follows,
        "categories": cats,
        "loaders": loaders,
        "kind": kind_str(p.kind),
        "gallery": p.gallery.iter().map(|g| json!({"url": g.url, "full_url": g.full_url, "title": g.title, "description": g.description})).collect::<Vec<_>>(),
        "url": p.url,
        "source_url": p.source_url,
        "issues_url": p.issues_url,
        "wiki_url": p.wiki_url,
        "license": p.license,
        "mc_versions": p.mc_versions,
        "updated": p.updated,
        "created": p.created,
    })
}

impl Backend {
    fn target_of(&self, id: &str) -> ApiResult<(Instance, Target)> {
        let inst = self.instance_get(id)?;
        let t = target(self, &inst);
        Ok((inst, t))
    }

    // ------------------------------------------------------------ search / resolve / apply

    pub async fn mods_search(&self, query: &str, f: UiFilter) -> ApiResult<Value> {
        let mods = self.mods();
        let sort = match f.sort.as_deref() {
            Some("downloads") => cb_mods::Sort::Downloads,
            Some("updated") => cb_mods::Sort::Updated,
            Some("new") => cb_mods::Sort::New,
            _ => cb_mods::Sort::Relevance,
        };
        let q = cb_mods::SearchQuery {
            query: query.to_string(),
            filter: cb_mods::SearchFilter {
                mc_version: f.mc_version.filter(|v| !v.is_empty()),
                loader: f.loader.as_deref().and_then(cb_mods::LoaderKind::from_name).filter(|l| *l != cb_mods::LoaderKind::Vanilla),
                kind: parse_kind(f.kind.as_deref().unwrap_or("mod")),
                categories: vec![],
                sort,
            },
            offset: f.offset.unwrap_or(0),
            limit: f.limit.unwrap_or(20),
        };
        let page = mods.search(&q).await?;
        if page.hits.is_empty() && !page.errors.is_empty() {
            return Err(ApiError::new("network", format!("Suche fehlgeschlagen: {}", page.errors.join("; "))));
        }
        let hits: Vec<Value> = page
            .hits
            .iter()
            .filter(|h| f.sources.is_empty() || h.sources.iter().any(|s| f.sources.iter().any(|w| w == s.source.as_str())))
            .map(hit_json)
            .collect();
        let disabled: Vec<&str> = if mods.curseforge_enabled() { vec![] } else { vec!["curseforge"] };
        // Every source is asked for the same offset..offset+limit, so the biggest single
        // source decides how many pages there are (CurseForge stops at 10 000 results).
        let limit = page.limit.max(1) as u64;
        let pages = page.max_source_total.min(10_000).div_ceil(limit);
        Ok(json!({
            "hits": hits, "total": page.total, "sources_disabled": disabled,
            "offset": page.offset, "limit": page.limit, "pages": pages,
        }))
    }

    /// Project details for the mod detail view (description, gallery, links).
    pub async fn mods_project(&self, source: &str, project_id: &str) -> ApiResult<Value> {
        let src = parse_source(source)?;
        let p = self.mods().project(src, project_id).await?;
        Ok(project_json(&p))
    }

    pub async fn mods_resolve(&self, instance_id: &str, project: UiProject) -> ApiResult<Value> {
        let (inst, t) = self.target_of(instance_id)?;
        let src = parse_source(&project.source.source)?;
        let pid = project.source.project_id.clone();
        let plan = self.mods().resolve(&t, &[ResolveRequest::new(src, &pid)]).await?;
        let lock = ModsLock::load(&t.lock_path).unwrap_or_default();
        let plan_id = util::random_id("plan");
        let v = plan_json(&plan, &inst, &lock, src, &pid, &project.key, &plan_id);
        let mut plans = self.plans.lock().unwrap();
        if plans.len() > 100 {
            plans.clear();
        }
        plans.insert(plan_id, (instance_id.to_string(), plan));
        Ok(v)
    }

    pub async fn mods_apply(self: &Arc<Self>, instance_id: &str, plan: &Value) -> ApiResult<Value> {
        let (_inst, t) = self.target_of(instance_id)?;
        let stored = plan["plan_id"].as_str().and_then(|id| self.plans.lock().unwrap().remove(id));
        let real = match stored {
            Some((iid, p)) if iid == instance_id => p,
            _ => {
                let src = parse_source(plan["project"]["source"]["source"].as_str().unwrap_or(""))?;
                let pid = plan["project"]["source"]["project_id"].as_str().unwrap_or("").to_string();
                self.mods().resolve(&t, &[ResolveRequest::new(src, &pid)]).await?
            }
        };
        let title = plan["project"]["title"].as_str().unwrap_or("Mod").to_string();
        self.capsule(instance_id, &format!("Vor Installation: {title}"))?;
        let job = self.apply_plan_job(instance_id, t, real, format!("{title} installieren"), true);
        Ok(json!({"job_id": job}))
    }

    /// Runs `mods.apply` as a byte-counting job; emits `mods_changed` when done.
    fn apply_plan_job(self: &Arc<Self>, instance_id: &str, t: Target, plan: cb_mods::InstallPlan, title: String, report_installed: bool) -> String {
        let me = self.clone();
        let iid = instance_id.to_string();
        self.jobs.spawn(title, Some(iid.clone()), "bytes", move |ctx| async move {
            let sizes: HashMap<String, u64> = plan.items.iter().map(|i| (i.file.filename.clone(), i.file.size)).collect();
            let total: u64 = sizes.values().sum::<u64>().max(1);
            let done = std::sync::Mutex::new(0u64);
            ctx.progress("Herunterladen", "bytes", 0.0, total as f64);
            let c2 = ctx.clone();
            let progress = move |p: cb_mods::Progress| {
                let mut d = done.lock().unwrap();
                *d += sizes.get(&p.current).copied().unwrap_or(0);
                c2.progress("Herunterladen + prüfen", "bytes", *d as f64, total as f64);
            };
            let mods = me.mods();
            let plan2 = plan.clone();
            let report = util::run_unsend(move || async move { Ok(mods.apply(&plan2, &t, &progress).await?) }).await?;
            me.updates.lock().unwrap().remove(&iid);
            let mut installed: Vec<String> = plan.items.iter().map(|i| i.title.clone()).collect();
            if installed.is_empty() {
                installed = report.installed.clone();
            }
            if report_installed && !installed.is_empty() {
                me.emit("mods_changed", json!({"instance_id": iid, "installed": installed}));
            } else {
                me.emit("mods_changed", json!({"instance_id": iid}));
            }
            me.instances_changed();
            Ok(())
        })
    }

    // ------------------------------------------------------------ installed list

    pub fn mods_installed(self: &Arc<Self>, instance_id: &str) -> ApiResult<Vec<Value>> {
        let (_inst, t) = self.target_of(instance_id)?;
        let lock = ModsLock::load(&t.lock_path)?;
        let updates = self.updates.lock().unwrap().get(instance_id).cloned().unwrap_or_default();
        let mut out: Vec<(u8, String, Value)> = Vec::new();
        let order = |k: Kind| match k {
            Kind::Mod => 0,
            Kind::Resourcepack => 1,
            Kind::Shader => 2,
            _ => 3,
        };
        for e in &lock.entries {
            let update = updates.iter().find(|u| u.entry.filename == e.filename && u.entry.kind == e.kind).map(|u| {
                json!({
                    "version": u.new_version.version_number,
                    "file": u.new_version.primary_file().map(|f| f.filename.clone()).unwrap_or_default(),
                })
            });
            let name = e.display_name().to_string();
            out.push((order(e.kind), name.to_lowercase(), json!({
                "file": e.filename,
                "name": name,
                "version": e.version_number,
                "source": source_str(e.source),
                "project_id": Some(&e.project_id).filter(|p| !p.is_empty()),
                "kind": kind_str(e.kind),
                "enabled": e.enabled,
                "set": e.set,
                "update": update,
            })));
        }
        let untracked = untracked_files(&t, &lock);
        for (file, kind) in &untracked {
            let enabled = t.folder(*kind).join(file).is_file();
            let name = pretty_name(file);
            out.push((order(*kind), name.to_lowercase(), json!({
                "file": file, "name": name, "version": "?", "source": "unknown", "project_id": null,
                "kind": kind_str(*kind), "enabled": enabled, "set": null, "update": null,
            })));
        }
        out.sort_by(|a, b| (a.0, &a.1).cmp(&(b.0, &b.1)));
        if !untracked.is_empty() && self.scanned.lock().unwrap().insert(instance_id.to_string()) {
            // Identify unknown files in the background (Modrinth/CurseForge hash lookup) and adopt them.
            let me = self.clone();
            let iid = instance_id.to_string();
            tokio::spawn(async move {
                match me.mods().scan_unknown(&t, true).await {
                    Ok(found) if found.iter().any(|f| f.version.is_some()) => {
                        me.emit("mods_changed", json!({"instance_id": iid}));
                    }
                    Ok(_) => {}
                    Err(e) => tracing::warn!("scan_unknown {iid}: {e}"),
                }
            });
        }
        Ok(out.into_iter().map(|(_, _, v)| v).collect())
    }

    /// Lock entry or untracked file by file name.
    fn find_file(&self, t: &Target, file: &str) -> ApiResult<(Option<LockEntry>, Kind)> {
        cb_mods::install::safe_name(file).map_err(|_| ApiError::invalid("Ungültiger Dateiname."))?;
        let lock = ModsLock::load(&t.lock_path)?;
        if let Some(e) = lock.entries.iter().find(|e| e.filename == file) {
            return Ok((Some(e.clone()), e.kind));
        }
        for kind in [Kind::Mod, Kind::Resourcepack, Kind::Shader, Kind::Datapack] {
            let dir = t.folder(kind);
            if dir.join(file).is_file() || dir.join(format!("{file}.disabled")).is_file() {
                return Ok((None, kind));
            }
        }
        Err(ApiError::not_found(format!("{file} gibt es nicht (mehr).")))
    }

    pub fn mods_set_enabled(&self, instance_id: &str, file: &str, enabled: bool) -> ApiResult<()> {
        let (_inst, t) = self.target_of(instance_id)?;
        let (entry, kind) = self.find_file(&t, file)?;
        let name = entry.as_ref().map(|e| e.display_name().to_string()).unwrap_or_else(|| pretty_name(file));
        let verb = if enabled { "Aktivieren" } else { "Deaktivieren" };
        self.capsule(instance_id, &format!("Vor {verb}: {name}"))?;
        if entry.is_some() {
            cb_mods::set_enabled(&t, kind, file, enabled)?;
        } else {
            let dir = t.folder(kind);
            let (on, off) = (dir.join(file), dir.join(format!("{file}.disabled")));
            if enabled && off.is_file() {
                std::fs::rename(&off, &on)?;
            } else if !enabled && on.is_file() {
                std::fs::rename(&on, &off)?;
            }
        }
        self.emit("mods_changed", json!({"instance_id": instance_id}));
        Ok(())
    }

    pub fn mods_remove(&self, instance_id: &str, file: &str) -> ApiResult<()> {
        let (_inst, t) = self.target_of(instance_id)?;
        let (entry, kind) = self.find_file(&t, file)?;
        let name = entry.as_ref().map(|e| e.display_name().to_string()).unwrap_or_else(|| pretty_name(file));
        self.capsule(instance_id, &format!("Vor Entfernen: {name}"))?;
        if entry.is_some() {
            cb_mods::remove(&t, kind, file)?;
        } else {
            let dir = t.folder(kind);
            for p in [dir.join(file), dir.join(format!("{file}.disabled"))] {
                if p.is_file() {
                    std::fs::remove_file(p)?;
                }
            }
        }
        self.updates.lock().unwrap().remove(instance_id);
        self.emit("mods_changed", json!({"instance_id": instance_id}));
        self.instances_changed();
        Ok(())
    }

    // ------------------------------------------------------------ updates

    pub async fn mods_check_updates(&self, instance_id: &str) -> ApiResult<Vec<Value>> {
        let (_inst, t) = self.target_of(instance_id)?;
        let ups = self.mods().check_updates(&t).await?;
        let out = ups
            .iter()
            .map(|u| {
                json!({
                    "file": u.entry.filename,
                    "name": u.entry.display_name(),
                    "from": u.entry.version_number,
                    "to": u.new_version.version_number,
                })
            })
            .collect();
        self.updates.lock().unwrap().insert(instance_id.to_string(), ups);
        Ok(out)
    }

    pub async fn mods_update(self: &Arc<Self>, instance_id: &str, files: &[String]) -> ApiResult<Value> {
        let (_inst, t) = self.target_of(instance_id)?;
        let cached = self.updates.lock().unwrap().get(instance_id).cloned();
        let all = match cached {
            Some(u) => u,
            None => self.mods().check_updates(&t).await?,
        };
        let chosen: Vec<cb_mods::Update> = all.into_iter().filter(|u| files.contains(&u.entry.filename)).collect();
        if chosen.is_empty() {
            return Err(ApiError::not_found("Für diese Dateien gibt es keine Updates."));
        }
        let names: Vec<&str> = chosen.iter().map(|u| u.entry.display_name()).collect();
        self.capsule(instance_id, &format!("Vor Update: {}", names.join(", ")))?;
        let plan = self.mods().plan_updates(&t, &chosen).await?;
        let title = if chosen.len() == 1 { format!("{} aktualisieren", names[0]) } else { format!("{} Mod-Updates", chosen.len()) };
        let job = self.apply_plan_job(instance_id, t, plan, title, false);
        Ok(json!({"job_id": job}))
    }

    // ------------------------------------------------------------ building blocks

    fn set_store(&self) -> SetStore {
        SetStore::open(self.root())
    }

    fn set_json(&self, set: &ModSet, locks: &[(String, ModsLock)]) -> Value {
        let instances: Vec<&String> = locks
            .iter()
            .filter(|(_, l)| cb_mods::sets_in_lock(l).contains(&set.name))
            .map(|(id, _)| id)
            .collect();
        json!({
            "id": set.name,
            "name": set.name,
            "description": set.description,
            "mods": set.items.iter().map(|i| if i.title.is_empty() { i.slug.clone() } else { i.title.clone() }).collect::<Vec<_>>(),
            "items": set.items,
            "instances": instances,
        })
    }

    fn all_locks(&self) -> Vec<(String, ModsLock)> {
        self.store()
            .list()
            .unwrap_or_default()
            .iter()
            .filter_map(|i| Some((i.id.clone(), ModsLock::load(&self.paths.instance_dir(&i.id).join("mods.lock.toml")).ok()?)))
            .collect()
    }

    pub fn sets_list(&self) -> ApiResult<Vec<Value>> {
        let locks = self.all_locks();
        Ok(self.set_store().list()?.iter().map(|s| self.set_json(s, &locks)).collect())
    }

    /// Save a building block. Accepts `{name, items}` (cb-mods SetItems), `{name, instance_id}`
    /// (the user-picked mods of an instance) or `{id, name, mods: titles}` (keeps the members
    /// whose title is listed). Instances using the set follow the change (jobs).
    pub fn sets_save(self: &Arc<Self>, set: &Value) -> ApiResult<Value> {
        let store = self.set_store();
        let old_name = set["id"].as_str().unwrap_or("").to_string();
        let name = set["name"].as_str().or(set["id"].as_str()).map(str::trim).filter(|n| !n.is_empty())
            .ok_or_else(|| ApiError::invalid("Der Baustein braucht einen Namen."))?
            .to_string();
        let existing = store.get(&old_name).or_else(|_| store.get(&name)).ok();
        let items: Vec<cb_mods::SetItem> = if let Some(items) = set.get("items").filter(|v| v.is_array()) {
            serde_json::from_value(items.clone())?
        } else if let Some(iid) = set["instance_id"].as_str() {
            let (_i, t) = self.target_of(iid)?;
            ModSet::from_lock(&name, &ModsLock::load(&t.lock_path)?).items
        } else if let (Some(ex), Some(titles)) = (&existing, set["mods"].as_array()) {
            ex.items.iter().filter(|i| titles.iter().any(|t| t.as_str() == Some(&i.title) || t.as_str() == Some(&i.slug))).cloned().collect()
        } else {
            existing.as_ref().map(|e| e.items.clone()).unwrap_or_default()
        };
        let new = ModSet {
            name: name.clone(),
            description: set["description"].as_str().map(String::from).or(existing.as_ref().map(|e| e.description.clone())).unwrap_or_default(),
            items,
        };
        if !old_name.is_empty() && old_name != name {
            let _ = store.delete(&old_name);
        }
        store.save(new.clone())?;
        // updates follow: re-apply to every instance that uses it
        for (iid, lock) in self.all_locks() {
            if cb_mods::sets_in_lock(&lock).contains(&name) && !self.is_running(&iid) {
                let _ = self.sets_apply(&name, &iid);
            }
        }
        Ok(self.set_json(&new, &self.all_locks()))
    }

    pub fn sets_apply(self: &Arc<Self>, set_id: &str, instance_id: &str) -> ApiResult<Value> {
        let (_inst, t) = self.target_of(instance_id)?;
        let set = self.set_store().get(set_id).map_err(|_| ApiError::not_found(format!("Den Baustein „{set_id}“ gibt es nicht.")))?;
        self.capsule(instance_id, &format!("Vor Baustein: {}", set.name))?;
        let me = self.clone();
        let iid = instance_id.to_string();
        let job = self.jobs.spawn(format!("Baustein „{}“", set.name), Some(iid.clone()), "files", move |ctx| async move {
            ctx.stage("Auflösen");
            let plan = me.mods().plan_set(&t, &set).await?;
            let total = plan.items.len().max(1) as f64;
            let c2 = ctx.clone();
            let progress = move |p: cb_mods::Progress| c2.progress("Herunterladen", "files", p.done as f64, total);
            let mods = me.mods();
            let plan2 = plan.clone();
            util::run_unsend(move || async move { Ok(mods.apply(&plan2, &t, &progress).await?) }).await?;
            let installed: Vec<String> = plan.items.iter().map(|i| i.title.clone()).collect();
            me.emit("mods_changed", json!({"instance_id": iid, "installed": installed}));
            me.instances_changed();
            Ok(())
        });
        Ok(json!({"job_id": job}))
    }

    // ------------------------------------------------------------ modpacks

    pub fn modpack_import(self: &Arc<Self>, source: &Value) -> ApiResult<Value> {
        let path = source["path"].as_str().ok_or_else(|| ApiError::invalid("Modpack-Import braucht einen Dateipfad."))?.to_string();
        let info = cb_mods::inspect_pack(Path::new(&path))?;
        let name = if info.name.trim().is_empty() {
            Path::new(&path).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_else(|| "Modpack".into())
        } else {
            info.name.clone()
        };
        let inst = self.create_instance(crate::instances::CreateSpec {
            name: name.clone(),
            mc_version: info.mc_version.clone(),
            loader: crate::instances::LoaderSpec {
                kind: core_loader(info.loader).as_str().to_string(),
                version: info.loader_version.clone(),
            },
            group: Some("Modpacks".into()),
            icon: None,
        })?;
        self.instances_changed();
        let t = target(self, &inst);
        let me = self.clone();
        let iid = inst.id.clone();
        let job = self.jobs.spawn(format!("Modpack „{name}“ importieren"), Some(iid.clone()), "files", move |ctx| {
            let me2 = me.clone();
            let iid2 = iid.clone();
            ctx.on_cancel(move || {
                let _ = me2.store().delete(&iid2);
                me2.instances_changed();
            });
            async move {
                ctx.progress("Mods laden", "files", 0.0, info.file_count.max(1) as f64);
                let c2 = ctx.clone();
                let progress = move |p: cb_mods::Progress| c2.progress("Mods laden", "files", p.done as f64, p.total.max(1) as f64);
                let mods = me.mods();
                let res = util::run_unsend(move || async move {
                    Ok(mods.import_pack(Path::new(&path), &t, &cb_mods::ImportOptions::default(), &progress).await)
                })
                .await?;
                match res {
                    Ok(report) => {
                        me.capsule(&iid, "Modpack-Import")?;
                        me.emit("mods_changed", json!({"instance_id": iid}));
                        me.instances_changed();
                        if !report.manual.is_empty() {
                            let files: Vec<String> = report.manual.iter().map(|m| format!("{} ({})", m.filename, m.page_url)).collect();
                            return Err(ApiError::new(
                                "manual_download",
                                format!("Importiert, aber {} Datei(en) musst du selbst laden und in den passenden Ordner legen: {}", files.len(), files.join(", ")),
                            ));
                        }
                        Ok(())
                    }
                    Err(e) => {
                        let _ = me.store().delete(&iid);
                        me.instances_changed();
                        Err(e.into())
                    }
                }
            }
        });
        Ok(json!({"job_id": job, "instance": self.instance_json(&inst)}))
    }

    pub async fn modpack_export(&self, instance_id: &str) -> ApiResult<Value> {
        let (inst, t) = self.target_of(instance_id)?;
        let filters = vec![crate::host::FileFilter { name: "Modrinth-Modpack".into(), extensions: vec!["mrpack".into()] }];
        let path = self.ask_save_path(&format!("{}.mrpack", inst.id), filters).await?;
        let include: Vec<String> = ["config"].iter().filter(|d| t.game_dir.join(d).is_dir()).map(|d| d.to_string()).collect();
        cb_mods::export_mrpack(&t, &path, &cb_mods::ExportOptions {
            name: inst.name.clone(),
            version: "1.0.0".into(),
            summary: Some(format!("Exportiert aus craftbert ({})", inst.mc_version)),
            include,
        })?;
        Ok(json!({"path": path.display().to_string()}))
    }
}

/// cb-mods InstallPlan → UI `InstallPlan` (docs/API.md).
pub fn plan_json(plan: &cb_mods::InstallPlan, inst: &Instance, lock: &ModsLock, src: SourceId, pid: &str, key: &str, plan_id: &str) -> Value {
    let main_idx = plan
        .items
        .iter()
        .position(|i| i.source == src && i.project_id == pid)
        .or_else(|| plan.items.iter().position(|i| i.required_by.is_empty()));
    let main = main_idx.map(|i| &plan.items[i]);
    let installed = lock.find(src, pid);
    let title = main.map(|m| m.title.clone()).or_else(|| installed.map(|e| e.display_name().to_string())).unwrap_or_else(|| key.to_string());
    let kind = main.map(|m| m.kind).or(installed.map(|e| e.kind)).unwrap_or(Kind::Mod);
    let version = match (main, installed) {
        (Some(m), _) => json!({
            "id": m.version.id, "name": m.version.name, "file": m.file.filename, "size": m.file.size,
            "mc_version": inst.mc_version, "loader": inst.loader.kind.as_str(),
        }),
        (None, Some(e)) => json!({
            "id": e.version_id, "name": e.version_number, "file": e.filename, "size": 0,
            "mc_version": inst.mc_version, "loader": inst.loader.kind.as_str(),
        }),
        (None, None) => json!({"id": "", "name": "–", "file": "–", "size": 0, "mc_version": inst.mc_version, "loader": inst.loader.kind.as_str()}),
    };
    let mut deps: Vec<Value> = plan
        .items
        .iter()
        .enumerate()
        .filter(|(n, _)| Some(*n) != main_idx)
        .map(|(_, i)| json!({
            "title": i.title, "version": i.version.version_number, "source": source_str(i.source),
            "reason": "required", "already_installed": false, "size": i.file.size,
        }))
        .collect();
    for t in plan.already_installed.iter().filter(|t| **t != title) {
        let e = lock.entries.iter().find(|e| e.display_name() == t.as_str());
        deps.push(json!({
            "title": t, "version": e.map(|e| e.version_number.clone()).unwrap_or_default(),
            "source": e.map(|e| source_str(e.source)).unwrap_or("modrinth"),
            "reason": "required", "already_installed": true, "size": 0,
        }));
    }
    let mut conflicts: Vec<Value> = plan.conflicts.iter().map(|c| json!({"title": c.other, "reason": c.reason})).collect();
    for m in &plan.missing {
        let reason = match &m.required_by {
            None => format!("Keine passende Version für Minecraft {} ({}).", inst.mc_version, inst.loader.kind.as_str()),
            Some(by) => format!("Wird von {by} gebraucht, aber es gibt keine passende Version ({}).", m.reason),
        };
        conflicts.push(json!({"title": m.title, "reason": reason}));
    }
    for m in &plan.manual {
        conflicts.push(json!({"title": m.title, "reason": format!("Der Autor erlaubt keine Launcher-Downloads: Datei {} selbst von {} laden und nach {}/ legen.", m.filename, m.page_url, m.kind.folder())}));
    }
    if kind == Kind::Mod && inst.loader.kind == cb_core::LoaderKind::Vanilla {
        conflicts.push(json!({"title": inst.name, "reason": "Vanilla-Instanzen können keine Mods laden. Lege einen Ableger mit Fabric an."}));
    }
    let total: u64 = plan.items.iter().map(|i| i.file.size).sum();
    json!({
        "plan_id": plan_id,
        "instance_id": inst.id,
        "project": {
            "key": key, "title": title, "kind": kind_str(kind),
            "source": {"source": source_str(src), "project_id": pid, "url": ""},
        },
        "version": version,
        "dependencies": deps,
        "conflicts": conflicts,
        "already_installed": main.is_none() && installed.is_some(),
        "total_size": total,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testutil::backend;

    fn lock_text() -> &'static str {
        r#"
        [[entry]]
        source = "modrinth"
        project_id = "AANobbMI"
        version_id = "v1"
        version_number = "0.6.13"
        title = "Sodium"
        slug = "sodium"
        filename = "sodium.jar"
        kind = "mod"
        "#
    }

    #[tokio::test]
    async fn installed_enable_remove_with_snapshots() {
        let (_d, host, b) = backend();
        let i = b
            .instance_create(serde_json::from_value(json!({"name": "F", "mc_version": "1.21.4", "loader": {"kind": "fabric", "version": "0.16.10"}})).unwrap())
            .unwrap();
        let id = i["id"].as_str().unwrap();
        let dir = b.paths.instance_dir(id);
        std::fs::write(dir.join("mods.lock.toml"), lock_text()).unwrap();
        let mods = dir.join("minecraft/mods");
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::write(mods.join("sodium.jar"), b"s").unwrap();
        std::fs::write(mods.join("mystery.jar"), b"m").unwrap();
        // mark as scanned so the test does not hit the network
        b.scanned.lock().unwrap().insert(id.to_string());

        let list = b.mods_installed(id).unwrap();
        assert_eq!(list.len(), 2);
        assert_eq!(list[0]["name"], "mystery");
        assert_eq!(list[0]["source"], "unknown");
        assert_eq!(list[1]["file"], "sodium.jar");
        assert_eq!(list[1]["source"], "modrinth");
        assert_eq!(list[1]["version"], "0.6.13");

        b.mods_set_enabled(id, "sodium.jar", false).unwrap();
        assert!(mods.join("sodium.jar.disabled").is_file());
        b.mods_set_enabled(id, "mystery.jar", false).unwrap();
        assert!(mods.join("mystery.jar.disabled").is_file());
        let list = b.mods_installed(id).unwrap();
        assert!(list.iter().all(|m| m["enabled"] == false));
        b.mods_remove(id, "mystery.jar").unwrap();
        assert!(!mods.join("mystery.jar.disabled").exists());
        assert!(b.mods_remove(id, "../x").is_err());
        let snaps = b.snapshot_list(id).unwrap();
        let reasons: Vec<&str> = snaps.iter().map(|s| s["reason"].as_str().unwrap()).collect();
        assert_eq!(reasons, ["Vor Entfernen: mystery", "Vor Deaktivieren: mystery", "Vor Deaktivieren: Sodium"]);
        assert_eq!(host.events_named("mods_changed").len(), 3);

        let chk = b.prelaunch_check(id).await.unwrap();
        assert!(chk["issues"].as_array().unwrap().iter().any(|i| i["code"] == "not_prepared" || i["level"] == "info"));
    }

    #[test]
    fn plan_mapping() {
        let inst = Instance::new("v", "V", "1.21.4", cb_core::Loader::vanilla());
        let lock: ModsLock = toml::from_str(lock_text()).unwrap();
        let plan = cb_mods::InstallPlan { already_installed: vec!["Sodium".into()], ..Default::default() };
        let v = plan_json(&plan, &inst, &lock, SourceId::Modrinth, "AANobbMI", "sodium", "p1");
        assert_eq!(v["already_installed"], true);
        assert_eq!(v["project"]["title"], "Sodium");
        assert_eq!(v["version"]["file"], "sodium.jar");
        assert_eq!(v["plan_id"], "p1");
        // vanilla instance → conflict
        assert_eq!(v["conflicts"].as_array().unwrap().len(), 1);
        assert_eq!(v["dependencies"].as_array().unwrap().len(), 0);
    }

    #[test]
    fn hit_mapping() {
        let h: cb_mods::Hit = serde_json::from_value(json!({
            "title": "Sodium", "slug": "sodium", "author": "jelly", "description": "fast", "icon_url": null,
            "downloads": 5, "follows": 1, "categories": ["fabric", "optimization", "quilt"], "kind": "mod",
            "sources": [{"source": "modrinth", "project_id": "AANobbMI", "slug": "sodium", "url": "https://modrinth.com/mod/sodium", "downloads": 5}],
            "updated": "2026-01-01T00:00:00Z", "created": "2020-01-01T00:00:00Z", "mc_versions": []
        }))
        .unwrap();
        let v = hit_json(&h);
        assert_eq!(v["key"], "sodium");
        assert_eq!(v["loaders"], json!(["fabric", "quilt"]));
        assert_eq!(v["categories"], json!(["optimization"]));
        assert_eq!(v["sources"][0], json!({"source": "modrinth", "project_id": "AANobbMI", "url": "https://modrinth.com/mod/sodium"}));
    }

    #[test]
    fn project_mapping() {
        let p: cb_mods::Project = serde_json::from_value(json!({
            "source": "modrinth", "id": "mOgUt4GM", "slug": "modmenu", "title": "Mod Menu", "description": "list",
            "body": "# Mod Menu", "body_format": "markdown", "author": "Prospector",
            "icon_url": "https://cdn.modrinth.com/data/mOgUt4GM/icon.png", "downloads": 9, "follows": 2,
            "categories": ["fabric", "library", "quilt"], "kind": "mod",
            "gallery": [{"url": "https://cdn.modrinth.com/data/mOgUt4GM/images/a.png", "title": "Liste", "description": null}],
            "url": "https://modrinth.com/mod/modmenu", "source_url": null, "issues_url": null, "wiki_url": null,
            "license": "MIT", "mc_versions": ["1.21.4"], "loaders": ["fabric"], "updated": "2026-01-01T00:00:00Z", "created": "2020-01-01T00:00:00Z"
        }))
        .unwrap();
        let v = project_json(&p);
        assert_eq!(v["loaders"], json!(["fabric", "quilt"]));
        assert_eq!(v["categories"], json!(["library"]));
        assert_eq!(v["body_format"], "markdown");
        assert_eq!(v["gallery"][0]["title"], "Liste");
        assert_eq!(v["icon_url"], "https://cdn.modrinth.com/data/mOgUt4GM/icon.png");
    }
}
