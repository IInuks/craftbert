//! Recipes: share an instance as one small JSON file (`craftbert-recipe/1`).
//!
//! ```json
//! { "format": "craftbert-recipe/1", "name": "…", "mc_version": "1.21.4",
//!   "loader": {"kind": "fabric", "version": "0.16.10"}, "memory_mb": 4096, "jvm_args": "",
//!   "group": null, "look": null, "exported": "2026-12-20T10:00:00Z", "generator": "craftbert 0.1.0",
//!   "mods": [{ "name", "version", "source": "modrinth|curseforge|unknown", "project_id",
//!              "version_id", "kind", "filename", "enabled", "set", "url", "sha1", "sha512" }],
//!   "files": [{ "path": "config/…", "text": "…" }] }
//! ```
//! Only mods with a source (Modrinth/CurseForge) are rebuilt (exact version ids, dependencies
//! resolved again); `files` holds text files of `config/` (max 256 KB each, 4 MB in total).

use crate::backend::Backend;
use crate::error::{ApiError, ApiResult};
use crate::instances::{target, CreateSpec, LoaderSpec};
use crate::modsapi::kind_str;
use crate::util;
use cb_mods::{ModsLock, ResolveRequest, SourceId};
use serde_json::{json, Value};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

pub const FORMAT: &str = "craftbert-recipe/1";
const MAX_FILE: u64 = 256 * 1024;
const MAX_TOTAL: u64 = 4 * 1024 * 1024;

fn collect_text_files(base: &Path, rel: &str, out: &mut Vec<Value>, total: &mut u64) {
    let dir = base.join(rel);
    let Ok(rd) = std::fs::read_dir(&dir) else { return };
    let mut entries: Vec<_> = rd.flatten().collect();
    entries.sort_by_key(|e| e.file_name());
    for e in entries {
        let name = e.file_name().to_string_lossy().into_owned();
        let r = format!("{rel}/{name}");
        let p = e.path();
        if p.is_dir() {
            collect_text_files(base, &r, out, total);
        } else if let Ok(m) = p.metadata() {
            if m.len() > MAX_FILE || *total + m.len() > MAX_TOTAL {
                continue;
            }
            if let Ok(text) = std::fs::read_to_string(&p) {
                *total += m.len();
                out.push(json!({"path": r, "text": text}));
            }
        }
    }
}

/// Relative path below the game dir, only inside `config/`.
fn safe_config_path(p: &str) -> Option<PathBuf> {
    let path = Path::new(p);
    let ok = path.components().all(|c| matches!(c, Component::Normal(_)))
        && path.components().next().is_some_and(|c| c.as_os_str() == "config")
        && path.components().count() >= 2;
    ok.then(|| path.to_path_buf())
}

impl Backend {
    pub fn build_recipe(&self, instance_id: &str) -> ApiResult<Value> {
        let inst = self.instance_get(instance_id)?;
        let t = target(self, &inst);
        let lock = ModsLock::load(&t.lock_path)?;
        let mods: Vec<Value> = lock
            .entries
            .iter()
            .map(|e| {
                json!({
                    "name": e.display_name(),
                    "version": e.version_number,
                    "source": if e.source == SourceId::Local { "unknown" } else { e.source.as_str() },
                    "project_id": Some(&e.project_id).filter(|p| !p.is_empty()),
                    "version_id": e.version_id,
                    "kind": kind_str(e.kind),
                    "filename": e.filename,
                    "enabled": e.enabled,
                    "set": e.set,
                    "url": e.url,
                    "sha1": e.hashes.sha1,
                    "sha512": e.hashes.sha512,
                })
            })
            .collect();
        let mut files = Vec::new();
        let mut total = 0;
        collect_text_files(&t.game_dir, "config", &mut files, &mut total);
        Ok(json!({
            "format": FORMAT,
            "name": inst.name,
            "mc_version": inst.mc_version,
            "loader": {"kind": inst.loader.kind.as_str(), "version": Some(&inst.loader.version).filter(|v| !v.is_empty())},
            "memory_mb": inst.memory_mb,
            "jvm_args": util::join_args(&inst.jvm_args),
            "group": inst.group,
            "look": inst.look,
            "exported": util::now_iso(),
            "generator": format!("craftbert {}", env!("CARGO_PKG_VERSION")),
            "mods": mods,
            "files": files,
        }))
    }

    pub async fn recipe_export(&self, instance_id: &str) -> ApiResult<Value> {
        let recipe = self.build_recipe(instance_id)?;
        let name = format!("{instance_id}.craftbert-rezept.json");
        let filters = vec![crate::host::FileFilter { name: "craftbert-Rezept".into(), extensions: vec!["json".into()] }];
        let path = self.ask_save_path(&name, filters).await?;
        util::write_atomic(&path, &serde_json::to_vec_pretty(&recipe)?)?;
        Ok(json!({"name": name, "path": path.display().to_string()}))
    }

    /// Rebuild an instance from a recipe (`{path}` or `{content, name}`).
    pub fn recipe_import(self: &Arc<Self>, source: &Value) -> ApiResult<Value> {
        let text = if let Some(c) = source["content"].as_str() {
            c.to_string()
        } else if let Some(p) = source["path"].as_str() {
            self.file_read_text(p)?
        } else {
            return Err(ApiError::invalid("Rezept fehlt."));
        };
        let r: Value = serde_json::from_str(&text).map_err(|e| ApiError::invalid(format!("Kein gültiges Rezept: {e}")))?;
        if !r["format"].as_str().is_some_and(|f| f.starts_with("craftbert-recipe/")) {
            return Err(ApiError::invalid("Das ist kein craftbert-Rezept (format fehlt)."));
        }
        let name = r["name"].as_str().unwrap_or("Rezept").to_string();
        let mc = r["mc_version"].as_str().ok_or_else(|| ApiError::invalid("Im Rezept fehlt mc_version."))?;
        let mut inst = self.create_instance(CreateSpec {
            name: format!("{name} (Rezept)"),
            mc_version: mc.to_string(),
            loader: LoaderSpec {
                kind: r["loader"]["kind"].as_str().unwrap_or("vanilla").to_string(),
                version: r["loader"]["version"].as_str().map(String::from),
            },
            group: r["group"].as_str().map(String::from),
            icon: None,
        })?;
        if let Some(m) = r["memory_mb"].as_u64().filter(|m| (512..=262_144).contains(m)) {
            inst.memory_mb = m as u32;
        }
        if let Some(a) = r["jvm_args"].as_str() {
            inst.jvm_args = util::split_args(a);
        }
        inst.look = r["look"].as_str().map(String::from);
        self.store().save(&inst)?;
        self.instances_changed();

        let t = target(self, &inst);
        let me = self.clone();
        let iid = inst.id.clone();
        let mods = r["mods"].as_array().cloned().unwrap_or_default();
        let files = r["files"].as_array().cloned().unwrap_or_default();
        let job = self.jobs.spawn(format!("Rezept „{name}“ nachbauen"), Some(iid.clone()), "files", move |ctx| async move {
            ctx.stage("Konfiguration schreiben");
            for f in &files {
                let (Some(p), Some(text)) = (f["path"].as_str(), f["text"].as_str()) else { continue };
                let Some(rel) = safe_config_path(p) else { continue };
                util::write_atomic(&t.game_dir.join(rel), text.as_bytes())?;
            }
            let mut reqs = Vec::new();
            let mut skipped = Vec::new();
            for m in &mods {
                let src = match m["source"].as_str() {
                    Some("modrinth") => SourceId::Modrinth,
                    Some("curseforge") => SourceId::CurseForge,
                    _ => {
                        skipped.push(m["filename"].as_str().or(m["name"].as_str()).unwrap_or("?").to_string());
                        continue;
                    }
                };
                let Some(pid) = m["project_id"].as_str() else { continue };
                let mut req = ResolveRequest::new(src, pid);
                if let Some(v) = m["version_id"].as_str().filter(|v| !v.is_empty()) {
                    req = req.with_version(v);
                }
                reqs.push(req);
            }
            let mut installed = Vec::new();
            if !reqs.is_empty() {
                ctx.stage("Auflösen");
                let plan = me.mods().resolve(&t, &reqs).await?;
                let total = plan.items.len().max(1) as f64;
                let c2 = ctx.clone();
                let progress = move |p: cb_mods::Progress| c2.progress("Mods laden", "files", p.done as f64, total);
                let mods2 = me.mods();
                let (plan2, t2) = (plan.clone(), t.clone());
                util::run_unsend(move || async move { Ok(mods2.apply(&plan2, &t2, &progress).await?) }).await?;
                installed = plan.items.iter().map(|i| i.title.clone()).collect::<Vec<_>>();
                // enabled flags + building block names from the recipe
                let mut lock = ModsLock::load(&t.lock_path)?;
                let mut disable = Vec::new();
                for m in &mods {
                    let (Some(src), Some(pid)) = (m["source"].as_str(), m["project_id"].as_str()) else { continue };
                    let src = if src == "curseforge" { SourceId::CurseForge } else { SourceId::Modrinth };
                    if let Some(e) = lock.find_mut(src, pid) {
                        e.set = m["set"].as_str().map(String::from);
                        if m["enabled"] == false {
                            disable.push((e.kind, e.filename.clone()));
                        }
                    }
                }
                lock.save(&t.lock_path)?;
                for (kind, file) in disable {
                    cb_mods::set_enabled(&t, kind, &file, false)?;
                }
            }
            me.capsule(&iid, "Rezept-Import")?;
            me.emit("mods_changed", json!({"instance_id": iid, "installed": installed}));
            me.instances_changed();
            if !skipped.is_empty() {
                return Err(ApiError::new(
                    "manual_download",
                    format!("Nachgebaut, aber {} Datei(en) ohne Quelle fehlen: {}", skipped.len(), skipped.join(", ")),
                ));
            }
            Ok(())
        });
        Ok(json!({"job_id": job, "instance": self.instance_json(&inst)}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testutil::backend;

    #[tokio::test]
    async fn export_then_import_without_mods() {
        let (d, host, b) = backend();
        let i = b
            .instance_create(serde_json::from_value(json!({"name": "Basis", "mc_version": "1.21.4", "loader": {"kind": "fabric", "version": "0.16.10"}})).unwrap())
            .unwrap();
        let id = i["id"].as_str().unwrap();
        let cfg = b.paths.game_dir(id).join("config");
        std::fs::create_dir_all(cfg.join("sub")).unwrap();
        std::fs::write(cfg.join("sodium-options.json"), "{\"a\":1}").unwrap();
        std::fs::write(cfg.join("sub/x.toml"), "y = 2").unwrap();
        std::fs::write(b.paths.instance_dir(id).join("mods.lock.toml"), r#"
            [[entry]]
            source = "local"
            filename = "own.jar"
            kind = "mod"
        "#).unwrap();

        *host.save_dir.lock().unwrap() = Some(d.path().to_path_buf());
        let out = b.recipe_export(id).await.unwrap();
        let text = std::fs::read_to_string(out["path"].as_str().unwrap()).unwrap();
        let r: Value = serde_json::from_str(&text).unwrap();
        assert_eq!(r["format"], FORMAT);
        assert_eq!(r["files"].as_array().unwrap().len(), 2);
        assert_eq!(r["mods"][0]["source"], "unknown");

        let res = b.recipe_import(&json!({"content": text, "name": "x.json"})).unwrap();
        let nid = res["instance"]["id"].as_str().unwrap().to_string();
        assert_eq!(res["instance"]["name"], "Basis (Rezept)");
        tokio::time::sleep(std::time::Duration::from_millis(300)).await;
        let job = b.jobs.get(res["job_id"].as_str().unwrap()).unwrap();
        assert_eq!(job.state, "failed"); // the local jar cannot be rebuilt
        assert!(job.error.unwrap().contains("own.jar"));
        assert_eq!(std::fs::read_to_string(b.paths.game_dir(&nid).join("config/sub/x.toml")).unwrap(), "y = 2");

        assert!(b.recipe_import(&json!({"content": "{}"})).is_err());
        assert!(safe_config_path("config/../x").is_none());
        assert!(safe_config_path("/etc/x").is_none());
        assert!(safe_config_path("mods/a.jar").is_none());
    }
}
