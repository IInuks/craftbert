//! Instance commands (cb-core): list/create/update/clone/delete, versions, Java.

use crate::backend::Backend;
use crate::error::{ApiError, ApiResult};
use crate::util;
use cb_core::{Instance, Loader, LoaderKind, NewInstance};
use serde::Deserialize;
use serde_json::{json, Value};
use std::path::{Path, PathBuf};
use std::str::FromStr;

#[derive(Debug, Deserialize)]
pub struct LoaderSpec {
    pub kind: String,
    #[serde(default)]
    pub version: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CreateSpec {
    pub name: String,
    pub mc_version: String,
    pub loader: LoaderSpec,
    #[serde(default)]
    pub group: Option<String>,
    #[serde(default)]
    pub icon: Option<String>,
}

pub fn parse_loader(spec: &LoaderSpec) -> ApiResult<Loader> {
    let kind = LoaderKind::from_str(&spec.kind).map_err(|_| ApiError::invalid(format!("Unbekannter Loader: {}", spec.kind)))?;
    let version = if kind == LoaderKind::Vanilla {
        String::new()
    } else {
        spec.version.clone().unwrap_or_default().trim().to_string()
    };
    Ok(Loader::new(kind, version))
}

/// cb-core loader kind → cb-mods loader kind (same names).
pub fn mods_loader(kind: LoaderKind) -> cb_mods::LoaderKind {
    match kind {
        LoaderKind::Vanilla => cb_mods::LoaderKind::Vanilla,
        LoaderKind::Fabric => cb_mods::LoaderKind::Fabric,
        LoaderKind::Quilt => cb_mods::LoaderKind::Quilt,
        LoaderKind::Forge => cb_mods::LoaderKind::Forge,
        LoaderKind::NeoForge => cb_mods::LoaderKind::NeoForge,
    }
}

pub fn core_loader(kind: cb_mods::LoaderKind) -> LoaderKind {
    match kind {
        cb_mods::LoaderKind::Vanilla => LoaderKind::Vanilla,
        cb_mods::LoaderKind::Fabric => LoaderKind::Fabric,
        cb_mods::LoaderKind::Quilt => LoaderKind::Quilt,
        cb_mods::LoaderKind::Forge => LoaderKind::Forge,
        cb_mods::LoaderKind::NeoForge => LoaderKind::NeoForge,
    }
}

/// cb-core Instance → cb-mods Target (game dir `<inst>/minecraft`, lock `<inst>/mods.lock.toml`).
pub fn target(b: &Backend, inst: &Instance) -> cb_mods::Target {
    cb_mods::Target::new(
        b.paths.instance_dir(&inst.id),
        &inst.mc_version,
        mods_loader(inst.loader.kind),
        Some(inst.loader.version.clone()).filter(|v| !v.is_empty()),
    )
}

/// Number of mod jars (enabled + disabled) in mods/.
pub fn mod_count(game_dir: &Path) -> usize {
    std::fs::read_dir(game_dir.join("mods"))
        .map(|rd| {
            rd.flatten()
                .filter(|e| {
                    let n = e.file_name().to_string_lossy().to_lowercase();
                    n.ends_with(".jar") || n.ends_with(".jar.disabled")
                })
                .count()
        })
        .unwrap_or(0)
}

impl Backend {
    pub fn status(&self, inst: &Instance) -> &'static str {
        if self.is_running(&inst.id) {
            return "running";
        }
        if self.launching.lock().unwrap().contains(&inst.id) || self.jobs_preparing(&inst.id) {
            return "preparing";
        }
        if self.crashed.lock().unwrap().contains(&inst.id) {
            return "crashed";
        }
        if inst.loader.kind != LoaderKind::Vanilla && inst.loader.version.is_empty() {
            return "not_installed";
        }
        let vid = cb_core::install::version_id(inst);
        if self.paths.version_json(&vid).is_file() && self.paths.version_jar(&inst.mc_version).is_file() {
            "ready"
        } else {
            "not_installed"
        }
    }

    fn jobs_preparing(&self, id: &str) -> bool {
        self.jobs
            .list()
            .iter()
            .any(|j| j.state == "running" && j.instance_id.as_deref() == Some(id) && j.title.ends_with("vorbereiten"))
    }

    /// `Instance` as the UI sees it (docs/API.md).
    pub fn instance_json(&self, inst: &Instance) -> Value {
        json!({
            "id": inst.id,
            "name": inst.name,
            "mc_version": inst.mc_version,
            "loader": {
                "kind": inst.loader.kind.as_str(),
                "version": Some(&inst.loader.version).filter(|v| !v.is_empty()),
            },
            "java": inst.java.as_ref().map(|p| p.display().to_string()),
            "memory_mb": inst.memory_mb,
            "jvm_args": util::join_args(&inst.jvm_args),
            "icon": inst.icon,
            "look": inst.look,
            "group": inst.group,
            "created": util::iso(inst.created),
            "last_played": inst.last_played.map(util::iso),
            "playtime_s": inst.playtime_s,
            "status": self.status(inst),
            "mod_count": mod_count(&self.paths.game_dir(&inst.id)),
            "cloned_from": inst.cloned_from,
        })
    }

    pub fn instance_get(&self, id: &str) -> ApiResult<Instance> {
        Ok(self.store().get(id)?)
    }

    pub fn instance_list(&self) -> ApiResult<Vec<Value>> {
        Ok(self.store().list()?.iter().map(|i| self.instance_json(i)).collect())
    }

    pub fn instance_create(&self, spec: CreateSpec) -> ApiResult<Value> {
        let inst = self.create_instance(spec)?;
        self.instances_changed();
        Ok(self.instance_json(&inst))
    }

    /// Create with the defaults from the settings (memory, JVM args, Java).
    pub fn create_instance(&self, spec: CreateSpec) -> ApiResult<Instance> {
        let name = spec.name.trim();
        if name.is_empty() {
            return Err(ApiError::invalid("Der Name fehlt."));
        }
        if spec.mc_version.trim().is_empty() {
            return Err(ApiError::invalid("Die Minecraft-Version fehlt."));
        }
        let loader = parse_loader(&spec.loader)?;
        let store = self.store();
        let mut inst = store.create(NewInstance {
            name: name.to_string(),
            mc_version: spec.mc_version.trim().to_string(),
            loader,
            group: spec.group.filter(|g| !g.trim().is_empty()),
            icon: spec.icon,
        })?;
        let s = self.settings();
        inst.memory_mb = s.default_memory_mb;
        inst.jvm_args = util::split_args(&s.default_jvm_args);
        inst.java = s.default_java.filter(|j| !j.is_empty()).map(PathBuf::from);
        store.save(&inst)?;
        Ok(inst)
    }

    pub fn instance_update(&self, id: &str, patch: &Value) -> ApiResult<Value> {
        let store = self.store();
        let mut inst = store.get(id)?;
        let p = patch.as_object().ok_or_else(|| ApiError::invalid("Änderungen müssen ein Objekt sein."))?;
        let opt_str = |v: &Value| v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(String::from);
        for (k, v) in p {
            match k.as_str() {
                "name" => {
                    let n = opt_str(v).ok_or_else(|| ApiError::invalid("Der Name darf nicht leer sein."))?;
                    inst.name = n;
                }
                "group" => inst.group = opt_str(v),
                "icon" => inst.icon = opt_str(v),
                "look" => inst.look = opt_str(v),
                "java" => inst.java = opt_str(v).map(PathBuf::from),
                "memory_mb" => {
                    let m = v.as_u64().ok_or_else(|| ApiError::invalid("Arbeitsspeicher muss eine Zahl sein."))?;
                    if !(512..=262_144).contains(&m) {
                        return Err(ApiError::invalid("Arbeitsspeicher: 512 bis 262144 MB."));
                    }
                    inst.memory_mb = m as u32;
                }
                "jvm_args" => inst.jvm_args = util::split_args(v.as_str().unwrap_or("")),
                _ => {}
            }
        }
        store.save(&inst)?;
        self.instances_changed();
        Ok(self.instance_json(&inst))
    }

    pub fn instance_clone(&self, id: &str, name: &str, mods_mode: &str) -> ApiResult<Value> {
        let store = self.store();
        let src = store.get(id)?;
        let name = Some(name.trim()).filter(|n| !n.is_empty()).map(String::from).unwrap_or_else(|| format!("{} (Ableger)", src.name));
        let inst = store.clone_instance(id, &name)?;
        if mods_mode == "copy" {
            unlink_dir(&self.paths.game_dir(&inst.id).join("mods"))?;
        }
        cb_core::snapshot::create(&self.paths, &inst.id, &format!("Ableger von {}", src.name))?;
        self.instances_changed();
        Ok(self.instance_json(&inst))
    }

    pub fn instance_delete(&self, id: &str) -> ApiResult<()> {
        self.ensure_not_running(id, "sie löschst")?;
        self.store().delete(id)?;
        self.crashed.lock().unwrap().remove(id);
        self.instances_changed();
        Ok(())
    }

    pub fn instance_open_folder(&self, id: &str) -> ApiResult<()> {
        let inst = self.instance_get(id)?;
        let dir = self.paths.game_dir(&inst.id);
        std::fs::create_dir_all(&dir)?;
        self.host.open_path(&dir).map_err(ApiError::internal)
    }

    pub async fn versions_list(&self, include_snapshots: bool) -> ApiResult<Vec<Value>> {
        let m = cb_core::versions::manifest_cached(&self.paths).await?;
        Ok(m.versions
            .iter()
            .filter(|v| include_snapshots || v.kind == "release")
            .map(|v| json!({"id": v.id, "kind": v.kind, "released": v.release_time}))
            .collect())
    }

    pub async fn loader_versions(&self, loader: &str, mc: &str) -> ApiResult<Vec<Value>> {
        let kind = LoaderKind::from_str(loader).map_err(|_| ApiError::invalid(format!("Unbekannter Loader: {loader}")))?;
        let list = cb_core::loaders::versions(kind, mc).await?;
        Ok(list.into_iter().map(|v| json!({"version": v.version, "stable": v.stable})).collect())
    }

    /// Managed Mojang runtimes + Javas found on the system.
    pub async fn java_list(&self) -> ApiResult<Vec<Value>> {
        let mut candidates: Vec<(PathBuf, bool)> = Vec::new();
        if let Ok(rd) = std::fs::read_dir(self.paths.java()) {
            let mut comps: Vec<String> = rd.flatten().map(|e| e.file_name().to_string_lossy().into_owned()).collect();
            comps.sort();
            comps.reverse();
            for c in comps {
                if let Some(p) = cb_core::java::installed_runtime(&self.paths, &c) {
                    candidates.push((p, true));
                }
            }
        }
        let mut seen = std::collections::HashSet::new();
        for p in cb_core::java::detect_system_javas() {
            let canon = p.canonicalize().unwrap_or(p.clone());
            if seen.insert(canon) {
                candidates.push((p, false));
            }
        }
        let futs = candidates.into_iter().map(|(p, managed)| async move {
            let (version, vendor) = java_info(&p).await?;
            Some(json!({
                "path": p.display().to_string(),
                "version": version,
                "vendor": if managed { "Mojang (Microsoft)".to_string() } else { vendor },
                "managed": managed,
            }))
        });
        Ok(futures::future::join_all(futs).await.into_iter().flatten().collect())
    }
}

/// `java -version` → (version, vendor).
async fn java_info(java: &Path) -> Option<(String, String)> {
    let out = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        tokio::process::Command::new(java).arg("-version").output(),
    )
    .await
    .ok()?
    .ok()?;
    let text = String::from_utf8_lossy(&out.stderr).into_owned() + &String::from_utf8_lossy(&out.stdout);
    parse_java_info(&text)
}

pub fn parse_java_info(text: &str) -> Option<(String, String)> {
    let re = regex::Regex::new(r#"version "([^"]+)""#).ok()?;
    let version = re.captures(text)?.get(1)?.as_str().to_string();
    let second = text.lines().nth(1).unwrap_or("");
    let vendor = second
        .split(" Runtime Environment")
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("Java")
        .to_string();
    Some((version, vendor))
}

/// Replace hard links in a folder by real copies ("Ableger" with copied mods).
fn unlink_dir(dir: &Path) -> ApiResult<()> {
    let Ok(rd) = std::fs::read_dir(dir) else { return Ok(()) };
    for e in rd.flatten() {
        let p = e.path();
        if p.is_file() {
            let tmp = p.with_extension("cbcopy");
            std::fs::copy(&p, &tmp)?;
            std::fs::rename(&tmp, &p)?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testutil::backend;

    fn spec(name: &str, kind: &str, v: Option<&str>) -> CreateSpec {
        serde_json::from_value(json!({"name": name, "mc_version": "1.21.4", "loader": {"kind": kind, "version": v}, "group": "Alltag"})).unwrap()
    }

    #[test]
    fn create_update_clone_delete() {
        let (_d, host, b) = backend();
        b.settings_set(&json!({"default_memory_mb": 6144, "default_jvm_args": "-XX:+UseG1GC"})).unwrap();
        let i = b.instance_create(spec("Fabric Basis", "fabric", Some("0.16.10"))).unwrap();
        assert_eq!(i["id"], "fabric-basis");
        assert_eq!(i["loader"], json!({"kind": "fabric", "version": "0.16.10"}));
        assert_eq!(i["status"], "not_installed");
        assert_eq!(i["memory_mb"], 6144);
        assert_eq!(i["jvm_args"], "-XX:+UseG1GC");
        assert_eq!(i["mod_count"], 0);
        assert!(i["created"].as_str().unwrap().ends_with('Z'));
        assert_eq!(host.events_named("instances_changed").len(), 1);

        let v = b.instance_create(spec("Vanilla", "vanilla", Some("x"))).unwrap();
        assert_eq!(v["loader"]["version"], Value::Null);
        assert!(b.instance_create(spec("  ", "fabric", None)).is_err());
        assert!(b.instance_create(spec("x", "optifine", None)).is_err());

        let u = b
            .instance_update("fabric-basis", &json!({"name": "Basis", "memory_mb": 3072, "jvm_args": "-Xss2M -Da=1", "group": null, "look": "kork"}))
            .unwrap();
        assert_eq!(u["name"], "Basis");
        assert_eq!(u["memory_mb"], 3072);
        assert_eq!(u["jvm_args"], "-Xss2M -Da=1");
        assert_eq!(u["group"], Value::Null);
        assert_eq!(u["look"], "kork");
        assert!(b.instance_update("fabric-basis", &json!({"memory_mb": 10})).is_err());

        let mods = b.paths.game_dir("fabric-basis").join("mods");
        std::fs::create_dir_all(&mods).unwrap();
        std::fs::write(mods.join("a.jar"), b"a").unwrap();
        std::fs::write(mods.join("b.jar.disabled"), b"b").unwrap();
        let c = b.instance_clone("fabric-basis", "Versuch", "copy").unwrap();
        assert_eq!(c["mod_count"], 2);
        assert_eq!(c["playtime_s"], 0);
        assert_eq!(c["cloned_from"], "fabric-basis");
        let snaps = cb_core::snapshot::list(&b.paths, c["id"].as_str().unwrap()).unwrap();
        assert_eq!(snaps.len(), 1);
        assert!(snaps[0].label.starts_with("Ableger von"));

        assert_eq!(b.instance_list().unwrap().len(), 3);
        b.instance_delete(c["id"].as_str().unwrap()).unwrap();
        assert_eq!(b.instance_list().unwrap().len(), 2);
        assert_eq!(b.instance_delete("nope").unwrap_err().code, "not_found");
    }

    #[test]
    fn java_version_parsing() {
        let t = "openjdk version \"21.0.5\" 2024-10-15 LTS\nOpenJDK Runtime Environment Microsoft-10377968 (build 21.0.5+11-LTS)\n";
        assert_eq!(parse_java_info(t), Some(("21.0.5".into(), "OpenJDK".into())));
    }
}
