//! Backend state shared by all commands. Independent of Tauri (see `host.rs`),
//! so it can be tested against a tempdir data root.

use crate::error::{ApiError, ApiResult};
use crate::host::Host;
use crate::jobs::Jobs;
use crate::settings::{self, JsonDir, Settings};
use cb_auth::{AccountStore, CancelToken};
use cb_core::{InstanceStore, Paths};
use serde_json::{json, Value};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, RwLock};

/// A game started in this session.
pub struct Running {
    pub kill: cb_core::launch::KillHandle,
}

pub struct Backend {
    pub paths: Paths,
    pub host: Arc<dyn Host>,
    pub jobs: Arc<Jobs>,
    pub settings: RwLock<Settings>,
    pub accounts: tokio::sync::Mutex<AccountStore>,
    pub running: Mutex<HashMap<String, Running>>,
    /// Instances whose last session crashed (status `crashed` until the next start).
    pub crashed: Mutex<HashSet<String>>,
    /// Crash analyses of this session, by instance.
    pub crash_results: Mutex<HashMap<String, Value>>,
    /// Instances currently in `instance_launch` (prepare/refresh before the process runs).
    pub launching: Mutex<HashSet<String>>,
    pub flows: Mutex<HashMap<String, CancelToken>>,
    /// Resolved install plans by plan id (the UI passes its plan object back to `mods_apply`).
    pub plans: Mutex<HashMap<String, (String, cb_mods::InstallPlan)>>,
    /// Last `mods_check_updates` result per instance.
    pub updates: Mutex<HashMap<String, Vec<cb_mods::Update>>>,
    /// Instances whose unknown files were already looked up this session.
    pub scanned: Mutex<HashSet<String>>,
    mods_client: Mutex<Option<(Option<String>, cb_mods::Mods)>>,
    pub news_cache: tokio::sync::Mutex<Option<(std::time::Instant, Value)>>,
}

impl Backend {
    /// Opens (and if needed creates) the data root.
    pub fn new(root: PathBuf, host: Arc<dyn Host>) -> ApiResult<Arc<Backend>> {
        std::fs::create_dir_all(&root)?;
        let paths = Paths::new(&root);
        let settings = Settings::load(&root)?;
        let accounts = AccountStore::load(&root)?;
        let jobs = Jobs::new(host.clone());
        let b = Arc::new(Backend {
            paths,
            host,
            jobs,
            settings: RwLock::new(settings),
            accounts: tokio::sync::Mutex::new(accounts),
            running: Mutex::default(),
            crashed: Mutex::default(),
            crash_results: Mutex::default(),
            launching: Mutex::default(),
            flows: Mutex::default(),
            plans: Mutex::default(),
            updates: Mutex::default(),
            scanned: Mutex::default(),
            mods_client: Mutex::new(None),
            news_cache: tokio::sync::Mutex::new(None),
        });
        crate::plugins::install_examples(b.root())?;
        Ok(b)
    }

    pub fn root(&self) -> &Path {
        self.paths.root()
    }

    pub fn store(&self) -> InstanceStore {
        InstanceStore::new(self.paths.clone())
    }

    pub fn settings(&self) -> Settings {
        self.settings.read().unwrap().clone()
    }

    pub fn emit(&self, event: &str, payload: Value) {
        self.host.emit(event, payload);
    }

    pub fn instances_changed(&self) {
        self.emit("instances_changed", json!({}));
    }

    /// cb-mods client for the current CurseForge key (cached while the key stays the same).
    pub fn mods(&self) -> cb_mods::Mods {
        let key = self.settings().curseforge_key();
        let mut g = self.mods_client.lock().unwrap();
        if let Some((k, m)) = g.as_ref() {
            if *k == key {
                return m.clone();
            }
        }
        let m = cb_mods::Mods::new(cb_mods::ModsConfig {
            curseforge_key: key.clone(),
            ..Default::default()
        });
        *g = Some((key, m.clone()));
        m
    }

    pub fn is_running(&self, id: &str) -> bool {
        self.running.lock().unwrap().contains_key(id)
    }

    pub fn ensure_not_running(&self, id: &str, what: &str) -> ApiResult<()> {
        if self.is_running(id) {
            return Err(ApiError::new(
                "already_running",
                format!("Die Instanz läuft gerade. Beende das Spiel, bevor du {what}."),
            ));
        }
        Ok(())
    }

    // ------------------------------------------------------------ app, settings, UI state

    pub fn app_info(&self) -> Value {
        json!({
            "name": "craftbert",
            "version": env!("CARGO_PKG_VERSION"),
            "backend": "tauri",
            "data_dir": self.root().display().to_string(),
        })
    }

    pub fn settings_get(&self) -> Value {
        self.settings().to_ui(self.root())
    }

    pub fn settings_set(&self, patch: &Value) -> ApiResult<Value> {
        let new = self.settings().merged(patch)?;
        new.save(self.root())?;
        *self.settings.write().unwrap() = new;
        Ok(self.settings_get())
    }

    pub fn ui_state_get(&self) -> ApiResult<Value> {
        settings::ui_state_get(self.root())
    }

    pub fn ui_state_set(&self, state: &Value) -> ApiResult<()> {
        settings::ui_state_set(self.root(), state)
    }

    pub fn themes(&self) -> JsonDir {
        JsonDir(self.root().join("themes"))
    }

    pub fn layouts(&self) -> JsonDir {
        JsonDir(self.root().join("layouts"))
    }

    pub fn open_url(&self, url: &str) -> ApiResult<()> {
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            return Err(ApiError::invalid("Nur http(s)-Links lassen sich öffnen."));
        }
        self.host.open_url(url).map_err(ApiError::internal)
    }

    /// Opens a file or folder inside the data root (crash reports, instance folders).
    pub fn open_path(&self, path: &str) -> ApiResult<()> {
        let p = PathBuf::from(path);
        let canon = p.canonicalize().map_err(|_| ApiError::not_found(format!("{path} gibt es nicht.")))?;
        let root = self.root().canonicalize()?;
        if !canon.starts_with(&root) {
            return Err(ApiError::invalid("Nur Dateien im craftbert-Datenordner lassen sich öffnen."));
        }
        self.host.open_path(&canon).map_err(ApiError::internal)
    }

    pub async fn pick_file(&self, filters: Vec<crate::host::FileFilter>) -> Option<String> {
        self.host.pick_file(filters).await.map(|p| p.display().to_string())
    }

    /// Save dialog, then write `content`. Cancel → `cancelled`.
    pub async fn save_file(&self, name: &str, content: &str) -> ApiResult<Value> {
        let path = self.ask_save_path(name, vec![]).await?;
        crate::util::write_atomic(&path, content.as_bytes())?;
        Ok(json!({ "path": path.display().to_string() }))
    }

    pub async fn ask_save_path(&self, name: &str, filters: Vec<crate::host::FileFilter>) -> ApiResult<PathBuf> {
        let clean: String = name.chars().map(|c| if c == '/' || c == '\\' { '_' } else { c }).collect();
        self.host.save_dialog(clean, filters).await.ok_or_else(ApiError::cancelled)
    }

    /// Read a dropped text file (layouts/recipes dropped on the window). Only small `.json` files.
    pub fn file_read_text(&self, path: &str) -> ApiResult<String> {
        let p = Path::new(path);
        if p.extension().is_none_or(|e| !e.eq_ignore_ascii_case("json")) {
            return Err(ApiError::invalid("Nur .json-Dateien."));
        }
        let meta = std::fs::metadata(p).map_err(|_| ApiError::not_found(format!("{path} gibt es nicht.")))?;
        if meta.len() > 4 * 1024 * 1024 {
            return Err(ApiError::invalid("Die Datei ist zu groß."));
        }
        Ok(std::fs::read_to_string(p)?)
    }
}

#[cfg(test)]
pub mod testutil {
    use super::*;
    use crate::host::TestHost;

    pub fn backend() -> (tempfile::TempDir, Arc<TestHost>, Arc<Backend>) {
        let d = tempfile::tempdir().unwrap();
        let host = Arc::new(TestHost::default());
        let b = Backend::new(d.path().join("data"), host.clone()).unwrap();
        (d, host, b)
    }
}

#[cfg(test)]
mod tests {
    use super::testutil::backend;
    use serde_json::json;

    #[test]
    fn settings_and_files() {
        let (_d, _h, b) = backend();
        assert_eq!(b.app_info()["backend"], "tauri");
        let s = b.settings_set(&json!({"motion": "none"})).unwrap();
        assert_eq!(s["motion"], "none");
        assert!(b.root().join("settings.toml").is_file());
        assert!(b.open_url("file:///etc/passwd").is_err());
        assert!(b.open_path("/etc/passwd").is_err());
        b.open_path(b.root().to_str().unwrap()).unwrap();
        assert!(b.file_read_text("/etc/passwd").is_err());
    }
}
