//! craftbert desktop app: Tauri 2 shell around cb-core / cb-mods / cb-auth.
//! Contract with the UI: docs/API.md. Notes: docs/app-NOTES.md.

mod accounts;
mod backend;
mod capsule;
mod commands;
mod content;
mod error;
mod game;
mod host;
mod instances;
mod jobs;
mod modsapi;
mod plugins;
mod recipe;
mod settings;
mod util;

use backend::Backend;
use futures::future::BoxFuture;
use host::{FileFilter, Host};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_opener::OpenerExt;

/// Data root: `$CRAFTBERT_DATA` (tests, dev runs) or `~/.local/share/craftbert`.
fn data_root() -> PathBuf {
    match std::env::var_os("CRAFTBERT_DATA").filter(|v| !v.is_empty()) {
        Some(p) => PathBuf::from(p),
        None => cb_core::Paths::default_root(),
    }
}

fn downloads_dir() -> Option<PathBuf> {
    if let Some(d) = std::env::var_os("XDG_DOWNLOAD_DIR").filter(|v| !v.is_empty()) {
        return Some(PathBuf::from(d));
    }
    let home = PathBuf::from(std::env::var_os("HOME")?);
    ["Downloads", "Download"].iter().map(|d| home.join(d)).find(|p| p.is_dir()).or(Some(home))
}

struct TauriHost {
    app: AppHandle,
}

impl TauriHost {
    fn file_dialog(&self, filters: &[FileFilter]) -> tauri_plugin_dialog::FileDialogBuilder<tauri::Wry> {
        let mut d = self.app.dialog().file();
        if let Some(w) = self.app.get_webview_window("main") {
            d = d.set_parent(&w);
        }
        for f in filters.iter().filter(|f| !f.extensions.is_empty()) {
            let exts: Vec<&str> = f.extensions.iter().map(String::as_str).collect();
            d = d.add_filter(&f.name, &exts);
        }
        d
    }
}

impl Host for TauriHost {
    fn emit(&self, event: &str, payload: Value) {
        if let Err(e) = self.app.emit(event, payload) {
            tracing::warn!("emit {event}: {e}");
        }
    }
    fn open_url(&self, url: &str) -> Result<(), String> {
        self.app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
    }
    fn open_path(&self, path: &Path) -> Result<(), String> {
        self.app
            .opener()
            .open_path(path.display().to_string(), None::<&str>)
            .map_err(|e| e.to_string())
    }
    fn pick_file(&self, filters: Vec<FileFilter>) -> BoxFuture<'static, Option<PathBuf>> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.file_dialog(&filters).pick_file(move |p| {
            let _ = tx.send(p.and_then(|p| p.into_path().ok()));
        });
        Box::pin(async move { rx.await.ok().flatten() })
    }
    fn save_dialog(&self, default_name: String, filters: Vec<FileFilter>) -> BoxFuture<'static, Option<PathBuf>> {
        let (tx, rx) = tokio::sync::oneshot::channel();
        let mut d = self.file_dialog(&filters).set_file_name(&default_name);
        if let Some(dir) = downloads_dir() {
            d = d.set_directory(dir);
        }
        d.save_file(move |p| {
            let _ = tx.send(p.and_then(|p| p.into_path().ok()));
        });
        Box::pin(async move { rx.await.ok().flatten() })
    }
    fn set_main_visible(&self, visible: bool) {
        if let Some(w) = self.app.get_webview_window("main") {
            let _ = if visible { w.show().and_then(|_| w.set_focus()) } else { w.hide() };
        }
    }
}

/// WebKitGTK runs the page in a separate WebKitWebProcess. If that process dies (renderer
/// bug, OOM) the window keeps its last frame and never repaints – it looks frozen and only a
/// restart helped. Reload the page instead (at most 3 times a minute, so a page that crashes
/// on load does not loop forever). The UI restores its state from ui-state.json.
#[cfg(target_os = "linux")]
fn reload_on_web_process_crash(w: &tauri::WebviewWindow) {
    let _ = w.with_webview(|wv| {
        use std::cell::RefCell;
        use std::time::{Duration, Instant};
        use webkit2gtk::WebViewExt;
        let recent: RefCell<Vec<Instant>> = RefCell::new(Vec::new());
        wv.inner().connect_web_process_terminated(move |view, reason| {
            let mut r = recent.borrow_mut();
            r.retain(|t| t.elapsed() < Duration::from_secs(60));
            r.push(Instant::now());
            if r.len() <= 3 {
                tracing::error!("WebKit web process terminated ({reason:?}), reloading the page");
                view.reload();
            } else {
                tracing::error!("WebKit web process terminated ({reason:?}) again, giving up reloading");
            }
        });
    });
}

fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info,tao=warn,wry=warn".into()),
        )
        .init();
    let root = data_root();
    tracing::info!("craftbert data root: {}", root.display());
    let proto_root = root.clone();

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .register_uri_scheme_protocol(plugins::SCHEME, move |_ctx, request| {
            let (status, ctype, body) = plugins::serve(&proto_root, request.uri().path());
            tauri::http::Response::builder()
                .status(status)
                .header("Content-Type", ctype)
                .header("Access-Control-Allow-Origin", "*")
                .header("Cache-Control", "no-cache")
                .body(body)
                .unwrap()
        })
        .setup(move |app| {
            let host = Arc::new(TauriHost { app: app.handle().clone() });
            let backend = Backend::new(root.clone(), host).map_err(|e| e.message)?;
            app.manage(backend);
            #[cfg(target_os = "linux")]
            if let Some(w) = app.get_webview_window("main") {
                reload_on_web_process_crash(&w);
            }
            // Dev/test hook: CRAFTBERT_E2E=<file.js> is evaluated in the page after start
            // (end-to-end tests drive the real UI modules + IPC; see scripts/e2e.js).
            if let Some(script) = std::env::var_os("CRAFTBERT_E2E").and_then(|p| std::fs::read_to_string(p).ok()) {
                let handle = app.handle().clone();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(3));
                    if let Some(w) = handle.get_webview_window("main") {
                        let _ = w.eval(&script);
                    }
                });
            }
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            commands::app_info,
            commands::settings_get,
            commands::settings_set,
            commands::ui_state_get,
            commands::ui_state_set,
            commands::open_url,
            commands::open_path,
            commands::pick_file,
            commands::save_file,
            commands::file_read_text,
            commands::instance_list,
            commands::instance_create,
            commands::instance_update,
            commands::instance_clone,
            commands::instance_delete,
            commands::instance_open_folder,
            commands::versions_list,
            commands::loader_versions,
            commands::java_list,
            commands::prelaunch_check,
            commands::instance_launch,
            commands::instance_kill,
            commands::log_read,
            commands::crash_analyze,
            commands::snapshot_list,
            commands::snapshot_create,
            commands::snapshot_restore,
            commands::snapshot_diff,
            commands::mods_search,
            commands::mods_project,
            commands::mods_resolve,
            commands::mods_apply,
            commands::mods_installed,
            commands::mods_set_enabled,
            commands::mods_remove,
            commands::mods_check_updates,
            commands::mods_update,
            commands::sets_list,
            commands::sets_save,
            commands::sets_apply,
            commands::modpack_import,
            commands::modpack_export,
            commands::recipe_export,
            commands::recipe_import,
            commands::jobs_list,
            commands::job_cancel,
            commands::auth_accounts,
            commands::auth_login_start,
            commands::auth_login_cancel,
            commands::auth_set_active,
            commands::auth_remove,
            commands::auth_add_offline,
            commands::news_list,
            commands::stats_get,
            commands::themes_list,
            commands::theme_save,
            commands::theme_delete,
            commands::layouts_list,
            commands::layout_save,
            commands::layout_delete,
            commands::plugin_list,
            commands::plugin_set_enabled,
            commands::plugin_storage_get,
            commands::plugin_storage_set,
            commands::dev_log,
        ])
        .run(tauri::generate_context!())
        .expect("error while running craftbert");
}
