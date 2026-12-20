//! Plugins in `<data>/plugins/<id>/` (plugin.toml + ES module), served to the webview
//! through the custom `cbplugin://` protocol. The two example plugins of the UI are
//! copied into the data root on first start.

use crate::backend::Backend;
use crate::error::{ApiError, ApiResult};
use crate::util;
use serde_json::{json, Value};
use std::path::{Component, Path, PathBuf};

pub const SCHEME: &str = "cbplugin";
const MARKER: &str = ".examples-installed";

const EXAMPLES: &[(&str, &str, &str)] = &[
    (
        "lagerfeuer",
        include_str!("../../ui/plugins/lagerfeuer/plugin.toml"),
        include_str!("../../ui/plugins/lagerfeuer/plugin.js"),
    ),
    (
        "startcheck",
        include_str!("../../ui/plugins/startcheck/plugin.toml"),
        include_str!("../../ui/plugins/startcheck/plugin.js"),
    ),
];

/// Base URL of the plugin protocol as the webview sees it (WebKitGTK/macOS: `scheme://localhost`,
/// Windows/Android: `http://scheme.localhost`).
pub fn base_url() -> String {
    if cfg!(any(windows, target_os = "android")) {
        format!("http://{SCHEME}.localhost")
    } else {
        format!("{SCHEME}://localhost")
    }
}

pub fn plugins_dir(root: &Path) -> PathBuf {
    root.join("plugins")
}

/// First start: copy the example plugins (once; deleted examples stay deleted).
pub fn install_examples(root: &Path) -> ApiResult<()> {
    let dir = plugins_dir(root);
    if dir.join(MARKER).exists() {
        return Ok(());
    }
    for (id, toml_text, js) in EXAMPLES {
        let d = dir.join(id);
        if d.exists() {
            continue;
        }
        std::fs::create_dir_all(&d)?;
        std::fs::write(d.join("plugin.toml"), toml_text)?;
        std::fs::write(d.join("plugin.js"), js)?;
    }
    std::fs::write(dir.join(MARKER), "Beispiel-Plugins wurden einmal angelegt.\n")?;
    Ok(())
}

fn content_type(path: &Path) -> &'static str {
    match path.extension().and_then(|e| e.to_str()).unwrap_or("") {
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "json" => "application/json",
        "css" => "text/css; charset=utf-8",
        "png" => "image/png",
        "svg" => "image/svg+xml",
        "webp" => "image/webp",
        "woff2" => "font/woff2",
        "txt" | "toml" | "md" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

/// Serve `cbplugin://localhost/<id>/<file…>`. Returns (status, content type, body).
pub fn serve(root: &Path, uri_path: &str) -> (u16, &'static str, Vec<u8>) {
    let decoded = percent_decode(uri_path);
    let rel = Path::new(decoded.trim_start_matches('/'));
    if rel.as_os_str().is_empty() || !rel.components().all(|c| matches!(c, Component::Normal(_))) {
        return (400, "text/plain", b"bad path".to_vec());
    }
    if rel.components().any(|c| c.as_os_str().to_string_lossy().starts_with('.')) {
        return (404, "text/plain", b"not found".to_vec());
    }
    let p = plugins_dir(root).join(rel);
    match std::fs::read(&p) {
        Ok(b) => (200, content_type(&p), b),
        Err(_) => (404, "text/plain", b"not found".to_vec()),
    }
}

fn percent_decode(s: &str) -> String {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            let hex = |c: u8| (c as char).to_digit(16);
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

impl Backend {
    pub fn plugin_list(&self) -> ApiResult<Vec<Value>> {
        let dir = plugins_dir(self.root());
        let disabled = self.settings().plugins_disabled;
        let mut out = Vec::new();
        let Ok(rd) = std::fs::read_dir(&dir) else { return Ok(out) };
        let mut ids: Vec<String> = rd
            .flatten()
            .filter(|e| e.path().join("plugin.toml").is_file())
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .filter(|id| util::safe_id(id).is_ok())
            .collect();
        ids.sort();
        for id in ids {
            let text = std::fs::read_to_string(dir.join(&id).join("plugin.toml"))?;
            let manifest: Value = match toml::from_str::<toml::Value>(&text) {
                Ok(t) => serde_json::to_value(t)?,
                Err(e) => {
                    tracing::warn!("plugin {id}: bad plugin.toml: {e}");
                    continue;
                }
            };
            let entry = manifest["entry"].as_str().unwrap_or("plugin.js").to_string();
            out.push(json!({
                "id": id,
                "manifest": manifest,
                "entry_url": format!("{}/{}/{}", base_url(), id, entry.trim_start_matches("./")),
                "enabled": !disabled.contains(&id),
            }));
        }
        Ok(out)
    }

    pub fn plugin_set_enabled(&self, id: &str, enabled: bool) -> ApiResult<()> {
        let id = util::safe_id(id)?;
        let mut s = self.settings();
        s.plugins_disabled.retain(|x| *x != id);
        if !enabled {
            s.plugins_disabled.push(id);
        }
        s.save(self.root())?;
        *self.settings.write().unwrap() = s;
        Ok(())
    }

    fn plugin_data_path(&self, id: &str) -> ApiResult<PathBuf> {
        let id = util::safe_id(id)?;
        let d = plugins_dir(self.root()).join(&id);
        if !d.is_dir() {
            return Err(ApiError::not_found(format!("Das Plugin „{id}“ gibt es nicht.")));
        }
        Ok(d.join("data.json"))
    }

    pub fn plugin_storage_get(&self, id: &str) -> ApiResult<Value> {
        Ok(util::read_json(&self.plugin_data_path(id)?)?.unwrap_or_else(|| json!({})))
    }

    pub fn plugin_storage_set(&self, id: &str, data: &Value) -> ApiResult<()> {
        let bytes = serde_json::to_vec_pretty(data)?;
        if bytes.len() > 1024 * 1024 {
            return Err(ApiError::invalid("Plugin-Daten sind zu groß (max. 1 MB)."));
        }
        util::write_atomic(&self.plugin_data_path(id)?, &bytes)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backend::testutil::backend;

    #[test]
    fn examples_list_storage_and_protocol() {
        let (_d, _h, b) = backend();
        let list = b.plugin_list().unwrap();
        let ids: Vec<&str> = list.iter().map(|p| p["id"].as_str().unwrap()).collect();
        assert_eq!(ids, ["lagerfeuer", "startcheck"]);
        assert_eq!(list[0]["manifest"]["name"], "Lagerfeuer");
        assert_eq!(list[0]["entry_url"], format!("{}/lagerfeuer/plugin.js", base_url()));
        assert_eq!(list[0]["enabled"], true);

        b.plugin_set_enabled("lagerfeuer", false).unwrap();
        assert_eq!(b.plugin_list().unwrap()[0]["enabled"], false);
        assert_eq!(b.settings_get().get("plugins_disabled"), None);

        b.plugin_storage_set("startcheck", &json!({"n": 1})).unwrap();
        assert_eq!(b.plugin_storage_get("startcheck").unwrap(), json!({"n": 1}));
        assert!(b.plugin_storage_get("nope").is_err());

        let (st, ct, body) = serve(b.root(), "/lagerfeuer/plugin.js");
        assert_eq!(st, 200);
        assert!(ct.starts_with("text/javascript"));
        assert!(!body.is_empty());
        assert_eq!(serve(b.root(), "/../settings.toml").0, 400);
        assert_eq!(serve(b.root(), "/%2e%2e/settings.toml").0, 400);
        assert_eq!(serve(b.root(), "/.examples-installed").0, 404);

        // deleted examples are not re-created
        std::fs::remove_dir_all(plugins_dir(b.root()).join("lagerfeuer")).unwrap();
        install_examples(b.root()).unwrap();
        assert_eq!(b.plugin_list().unwrap().len(), 1);
    }
}
