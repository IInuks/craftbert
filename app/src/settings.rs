//! settings.toml (+ the UI-owned files: ui-state.json, themes/, layouts/).

use crate::error::{ApiError, ApiResult};
use crate::util;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::{Path, PathBuf};

pub const SETTINGS_FILE: &str = "settings.toml";
pub const UI_STATE_FILE: &str = "ui-state.json";

fn default_memory() -> u32 {
    4096
}
fn default_lang() -> String {
    "de".into()
}
fn default_motion() -> String {
    "system".into()
}
fn yes() -> bool {
    true
}

/// settings.toml. `data_dir` is not stored: it is the data root the app runs on
/// (`CRAFTBERT_DATA` or `~/.local/share/craftbert`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub curseforge_key: String,
    #[serde(default)]
    pub msa_client_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_java: Option<String>,
    #[serde(default = "default_memory")]
    pub default_memory_mb: u32,
    #[serde(default)]
    pub default_jvm_args: String,
    #[serde(default = "default_lang")]
    pub language: String,
    #[serde(default = "yes")]
    pub instance_looks: bool,
    #[serde(default = "default_motion")]
    pub motion: String,
    #[serde(default)]
    pub close_on_launch: bool,
    /// Command prefix for the game's java process, e.g. `strat void` on Bedrock Linux
    /// (the GPU driver lives in another stratum than webkit2gtk). Empty → env
    /// `CRAFTBERT_GAME_WRAPPER`, else none.
    #[serde(default)]
    pub game_wrapper: String,
    /// Plugin ids switched off in the settings dialog.
    #[serde(default)]
    pub plugins_disabled: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        toml::from_str("").expect("defaults")
    }
}

impl Settings {
    pub fn load(root: &Path) -> ApiResult<Settings> {
        match std::fs::read_to_string(root.join(SETTINGS_FILE)) {
            Ok(s) => Ok(toml::from_str(&s)?),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Settings::default()),
            Err(e) => Err(e.into()),
        }
    }

    pub fn save(&self, root: &Path) -> ApiResult<()> {
        util::write_atomic(&root.join(SETTINGS_FILE), toml::to_string_pretty(self)?.as_bytes())
    }

    /// JSON for the UI (`Settings` in docs/API.md).
    pub fn to_ui(&self, root: &Path) -> Value {
        let mut v = serde_json::to_value(self).unwrap_or_default();
        if let Some(o) = v.as_object_mut() {
            o.insert("data_dir".into(), Value::String(root.display().to_string()));
            o.remove("plugins_disabled");
            o.entry("default_java").or_insert(Value::Null);
        }
        v
    }

    /// Merge a partial settings object from the UI. `data_dir` is ignored (it is
    /// chosen by `CRAFTBERT_DATA` at start), unknown keys are ignored.
    pub fn merged(&self, patch: &Value) -> ApiResult<Settings> {
        let mut v = serde_json::to_value(self)?;
        let mut p = patch.clone();
        if let Some(o) = p.as_object_mut() {
            o.remove("data_dir");
            o.remove("plugins_disabled");
            // null → field default
            o.retain(|k, v| !(v.is_null() && k != "default_java"));
            if o.get("default_java").is_some_and(|j| j.as_str() == Some("")) {
                o.insert("default_java".into(), Value::Null);
            }
        } else {
            return Err(ApiError::invalid("Einstellungen müssen ein Objekt sein."));
        }
        util::merge(&mut v, &p);
        let s: Settings = serde_json::from_value(v)
            .map_err(|e| ApiError::invalid(format!("Ungültige Einstellung: {e}")))?;
        if !(512..=262_144).contains(&s.default_memory_mb) {
            return Err(ApiError::invalid("Arbeitsspeicher: 512 bis 262144 MB."));
        }
        Ok(s)
    }

    pub fn curseforge_key(&self) -> Option<String> {
        Some(self.curseforge_key.trim().to_string()).filter(|k| !k.is_empty())
    }
    pub fn game_wrapper(&self) -> Option<String> {
        Some(self.game_wrapper.trim().to_string())
            .filter(|w| !w.is_empty())
            .or_else(|| std::env::var("CRAFTBERT_GAME_WRAPPER").ok().map(|w| w.trim().to_string()).filter(|w| !w.is_empty()))
    }
    pub fn client_id(&self) -> Option<String> {
        Some(self.msa_client_id.trim().to_string()).filter(|k| !k.is_empty())
    }
}

// ---------------------------------------------------------------- UI files

pub fn ui_state_get(root: &Path) -> ApiResult<Value> {
    Ok(util::read_json(&root.join(UI_STATE_FILE))?.unwrap_or_else(|| serde_json::json!({})))
}

pub fn ui_state_set(root: &Path, patch: &Value) -> ApiResult<()> {
    let mut cur = ui_state_get(root)?;
    util::merge(&mut cur, patch);
    util::write_json(&root.join(UI_STATE_FILE), &cur)
}

/// A folder of `<id>.json` documents (themes/, layouts/).
pub struct JsonDir(pub PathBuf);

impl JsonDir {
    pub fn list(&self) -> ApiResult<Vec<Value>> {
        let mut out = Vec::new();
        let rd = match std::fs::read_dir(&self.0) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
            Err(e) => return Err(e.into()),
        };
        let mut files: Vec<PathBuf> = rd
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.extension().is_some_and(|x| x == "json"))
            .collect();
        files.sort();
        for p in files {
            match util::read_json(&p) {
                Ok(Some(v)) if v.is_object() => out.push(v),
                Ok(_) => {}
                Err(e) => tracing::warn!("skipping {}: {}", p.display(), e.message),
            }
        }
        Ok(out)
    }

    pub fn save(&self, doc: &Value) -> ApiResult<Value> {
        let id = doc
            .get("id")
            .and_then(|v| v.as_str())
            .ok_or_else(|| ApiError::invalid("Es fehlt eine „id“."))?;
        let id = util::safe_id(id)?;
        util::write_json(&self.0.join(format!("{id}.json")), doc)?;
        Ok(doc.clone())
    }

    pub fn delete(&self, id: &str) -> ApiResult<()> {
        let id = util::safe_id(id)?;
        match std::fs::remove_file(self.0.join(format!("{id}.json"))) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn defaults_and_merge() {
        let d = tempfile::tempdir().unwrap();
        let s = Settings::load(d.path()).unwrap();
        assert_eq!(s.default_memory_mb, 4096);
        assert_eq!(s.motion, "system");
        let ui = s.to_ui(d.path());
        assert_eq!(ui["data_dir"], json!(d.path().display().to_string()));
        assert_eq!(ui["default_java"], Value::Null);
        assert!(ui.get("plugins_disabled").is_none());

        let s2 = s
            .merged(&json!({"curseforge_key": "k", "default_memory_mb": 6144, "data_dir": "/elsewhere", "default_java": ""}))
            .unwrap();
        assert_eq!(s2.curseforge_key(), Some("k".into()));
        assert_eq!(s2.default_memory_mb, 6144);
        assert_eq!(s2.default_java, None);
        s2.save(d.path()).unwrap();
        assert_eq!(Settings::load(d.path()).unwrap(), s2);
        assert!(s.merged(&json!({"default_memory_mb": 1})).is_err());
    }

    #[test]
    fn json_dir_roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let dir = JsonDir(d.path().join("themes"));
        assert!(dir.list().unwrap().is_empty());
        dir.save(&json!({"id": "glut", "name": "Glut"})).unwrap();
        assert_eq!(dir.list().unwrap().len(), 1);
        assert!(dir.save(&json!({"id": "../evil"})).is_err());
        dir.delete("glut").unwrap();
        assert!(dir.list().unwrap().is_empty());
    }

    #[test]
    fn ui_state_merges() {
        let d = tempfile::tempdir().unwrap();
        ui_state_set(d.path(), &json!({"theme": "kork"})).unwrap();
        ui_state_set(d.path(), &json!({"selected": "x"})).unwrap();
        assert_eq!(ui_state_get(d.path()).unwrap(), json!({"theme": "kork", "selected": "x"}));
    }
}
