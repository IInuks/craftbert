//! What the backend needs from the GUI shell. The Tauri implementation lives in
//! `main.rs`; tests use [`TestHost`], so the backend runs without a webview.

use futures::future::BoxFuture;
use serde::Deserialize;
use serde_json::Value;
use std::path::PathBuf;

#[derive(Debug, Clone, Deserialize, Default)]
pub struct FileFilter {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub extensions: Vec<String>,
}

pub trait Host: Send + Sync + 'static {
    /// Send an event to the UI.
    fn emit(&self, event: &str, payload: Value);
    fn open_url(&self, url: &str) -> Result<(), String>;
    fn open_path(&self, path: &std::path::Path) -> Result<(), String>;
    /// Native "open file" dialog.
    fn pick_file(&self, filters: Vec<FileFilter>) -> BoxFuture<'static, Option<PathBuf>>;
    /// Native "save as" dialog with a suggested file name.
    fn save_dialog(&self, default_name: String, filters: Vec<FileFilter>) -> BoxFuture<'static, Option<PathBuf>>;
    /// Hide / show the launcher window (setting `close_on_launch`).
    fn set_main_visible(&self, visible: bool);
}

/// Host for tests: records events, dialogs return preset paths.
#[cfg(test)]
#[derive(Default)]
pub struct TestHost {
    pub events: std::sync::Mutex<Vec<(String, Value)>>,
    pub save_dir: std::sync::Mutex<Option<PathBuf>>,
    pub pick: std::sync::Mutex<Option<PathBuf>>,
}

#[cfg(test)]
impl TestHost {
    pub fn events_named(&self, name: &str) -> Vec<Value> {
        self.events
            .lock()
            .unwrap()
            .iter()
            .filter(|(n, _)| n == name)
            .map(|(_, v)| v.clone())
            .collect()
    }
}

#[cfg(test)]
impl Host for TestHost {
    fn emit(&self, event: &str, payload: Value) {
        self.events.lock().unwrap().push((event.to_string(), payload));
    }
    fn open_url(&self, _url: &str) -> Result<(), String> {
        Ok(())
    }
    fn open_path(&self, _path: &std::path::Path) -> Result<(), String> {
        Ok(())
    }
    fn pick_file(&self, _filters: Vec<FileFilter>) -> BoxFuture<'static, Option<PathBuf>> {
        let p = self.pick.lock().unwrap().clone();
        Box::pin(async move { p })
    }
    fn save_dialog(&self, default_name: String, _filters: Vec<FileFilter>) -> BoxFuture<'static, Option<PathBuf>> {
        let d = self.save_dir.lock().unwrap().clone();
        Box::pin(async move { d.map(|d| d.join(default_name)) })
    }
    fn set_main_visible(&self, _visible: bool) {}
}
