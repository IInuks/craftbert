//! Tauri commands: thin wrappers around `Backend` (names/args = docs/API.md).
//! All commands are async so they run on the tokio runtime, not on the GUI thread.
//! JS camelCase args map to the snake_case parameters (`instanceId` → `instance_id`).

use crate::backend::Backend;
use crate::error::ApiResult;
use crate::host::FileFilter;
use crate::instances::CreateSpec;
use crate::modsapi::{UiFilter, UiProject};
use serde_json::Value;
use std::sync::Arc;
use tauri::State;

type B<'a> = State<'a, Arc<Backend>>;

// ---------------------------------------------------------------- app, settings, UI state

#[tauri::command]
pub async fn app_info(b: B<'_>) -> ApiResult<Value> {
    Ok(b.app_info())
}
#[tauri::command]
pub async fn settings_get(b: B<'_>) -> ApiResult<Value> {
    Ok(b.settings_get())
}
#[tauri::command]
pub async fn settings_set(b: B<'_>, settings: Value) -> ApiResult<Value> {
    b.settings_set(&settings)
}
#[tauri::command]
pub async fn ui_state_get(b: B<'_>) -> ApiResult<Value> {
    b.ui_state_get()
}
#[tauri::command]
pub async fn ui_state_set(b: B<'_>, state: Value) -> ApiResult<()> {
    b.ui_state_set(&state)
}
#[tauri::command]
pub async fn open_url(b: B<'_>, url: String) -> ApiResult<()> {
    b.open_url(&url)
}
#[tauri::command]
pub async fn open_path(b: B<'_>, path: String) -> ApiResult<()> {
    b.open_path(&path)
}
#[tauri::command]
pub async fn pick_file(b: B<'_>, filters: Option<Vec<FileFilter>>) -> ApiResult<Option<String>> {
    Ok(b.pick_file(filters.unwrap_or_default()).await)
}
#[tauri::command]
pub async fn save_file(b: B<'_>, name: String, content: String) -> ApiResult<Value> {
    b.save_file(&name, &content).await
}
#[tauri::command]
pub async fn file_read_text(b: B<'_>, path: String) -> ApiResult<String> {
    b.file_read_text(&path)
}

// ---------------------------------------------------------------- instances

#[tauri::command]
pub async fn instance_list(b: B<'_>) -> ApiResult<Vec<Value>> {
    b.instance_list()
}
#[tauri::command]
pub async fn instance_create(b: B<'_>, spec: CreateSpec) -> ApiResult<Value> {
    b.instance_create(spec)
}
#[tauri::command]
pub async fn instance_update(b: B<'_>, id: String, patch: Value) -> ApiResult<Value> {
    b.instance_update(&id, &patch)
}
#[tauri::command]
pub async fn instance_clone(b: B<'_>, id: String, name: String, mods_mode: Option<String>) -> ApiResult<Value> {
    b.instance_clone(&id, &name, mods_mode.as_deref().unwrap_or("link"))
}
#[tauri::command]
pub async fn instance_delete(b: B<'_>, id: String) -> ApiResult<()> {
    b.instance_delete(&id)
}
#[tauri::command]
pub async fn instance_open_folder(b: B<'_>, id: String) -> ApiResult<()> {
    b.instance_open_folder(&id)
}
#[tauri::command]
pub async fn versions_list(b: B<'_>, include_snapshots: Option<bool>) -> ApiResult<Vec<Value>> {
    b.versions_list(include_snapshots.unwrap_or(false)).await
}
#[tauri::command]
pub async fn loader_versions(b: B<'_>, loader: String, mc_version: String) -> ApiResult<Vec<Value>> {
    b.loader_versions(&loader, &mc_version).await
}
#[tauri::command]
pub async fn java_list(b: B<'_>) -> ApiResult<Vec<Value>> {
    b.java_list().await
}

// ---------------------------------------------------------------- launch

#[tauri::command]
pub async fn prelaunch_check(b: B<'_>, id: String) -> ApiResult<Value> {
    b.prelaunch_check(&id).await
}
#[tauri::command]
pub async fn instance_launch(b: B<'_>, id: String, account_id: Option<String>) -> ApiResult<Value> {
    b.inner().instance_launch(&id, account_id.as_deref()).await
}
#[tauri::command]
pub async fn instance_kill(b: B<'_>, id: String) -> ApiResult<()> {
    b.instance_kill(&id)
}
#[tauri::command]
pub async fn log_read(b: B<'_>, id: String) -> ApiResult<Vec<Value>> {
    b.log_read(&id)
}
#[tauri::command]
pub async fn crash_analyze(b: B<'_>, id: String) -> ApiResult<Value> {
    b.crash_analyze(&id)
}

// ---------------------------------------------------------------- time capsule

#[tauri::command]
pub async fn snapshot_list(b: B<'_>, id: String) -> ApiResult<Vec<Value>> {
    b.snapshot_list(&id)
}
#[tauri::command]
pub async fn snapshot_create(b: B<'_>, id: String, label: Option<String>) -> ApiResult<Value> {
    b.snapshot_create(&id, label.as_deref())
}
#[tauri::command]
pub async fn snapshot_restore(b: B<'_>, id: String, snapshot_id: String) -> ApiResult<()> {
    b.snapshot_restore(&id, &snapshot_id)
}
#[tauri::command]
pub async fn snapshot_diff(b: B<'_>, id: String, from: String, to: Option<String>) -> ApiResult<Value> {
    b.snapshot_diff(&id, &from, to.as_deref())
}

// ---------------------------------------------------------------- mods

#[tauri::command]
pub async fn mods_search(b: B<'_>, query: Option<String>, filter: Option<UiFilter>) -> ApiResult<Value> {
    b.mods_search(query.as_deref().unwrap_or(""), filter.unwrap_or_default()).await
}
#[tauri::command]
pub async fn mods_project(b: B<'_>, source: String, project_id: String) -> ApiResult<Value> {
    b.mods_project(&source, &project_id).await
}
#[tauri::command]
pub async fn mods_resolve(b: B<'_>, instance_id: String, project: UiProject) -> ApiResult<Value> {
    b.mods_resolve(&instance_id, project).await
}
#[tauri::command]
pub async fn mods_apply(b: B<'_>, instance_id: String, plan: Value) -> ApiResult<Value> {
    b.inner().mods_apply(&instance_id, &plan).await
}
#[tauri::command]
pub async fn mods_installed(b: B<'_>, instance_id: String) -> ApiResult<Vec<Value>> {
    b.inner().mods_installed(&instance_id)
}
#[tauri::command]
pub async fn mods_set_enabled(b: B<'_>, instance_id: String, file: String, enabled: bool) -> ApiResult<()> {
    b.mods_set_enabled(&instance_id, &file, enabled)
}
#[tauri::command]
pub async fn mods_remove(b: B<'_>, instance_id: String, file: String) -> ApiResult<()> {
    b.mods_remove(&instance_id, &file)
}
#[tauri::command]
pub async fn mods_check_updates(b: B<'_>, instance_id: String) -> ApiResult<Vec<Value>> {
    b.mods_check_updates(&instance_id).await
}
#[tauri::command]
pub async fn mods_update(b: B<'_>, instance_id: String, files: Vec<String>) -> ApiResult<Value> {
    b.inner().mods_update(&instance_id, &files).await
}
#[tauri::command]
pub async fn sets_list(b: B<'_>) -> ApiResult<Vec<Value>> {
    b.sets_list()
}
#[tauri::command]
pub async fn sets_save(b: B<'_>, set: Value) -> ApiResult<Value> {
    b.inner().sets_save(&set)
}
#[tauri::command]
pub async fn sets_apply(b: B<'_>, set_id: String, instance_id: String) -> ApiResult<Value> {
    b.inner().sets_apply(&set_id, &instance_id)
}
#[tauri::command]
pub async fn modpack_import(b: B<'_>, source: Value) -> ApiResult<Value> {
    b.inner().modpack_import(&source)
}
#[tauri::command]
pub async fn modpack_export(b: B<'_>, instance_id: String) -> ApiResult<Value> {
    b.modpack_export(&instance_id).await
}
#[tauri::command]
pub async fn recipe_export(b: B<'_>, instance_id: String) -> ApiResult<Value> {
    b.recipe_export(&instance_id).await
}
#[tauri::command]
pub async fn recipe_import(b: B<'_>, source: Value) -> ApiResult<Value> {
    b.inner().recipe_import(&source)
}

// ---------------------------------------------------------------- jobs

#[tauri::command]
pub async fn jobs_list(b: B<'_>) -> ApiResult<Vec<crate::jobs::Job>> {
    Ok(b.jobs.list())
}
#[tauri::command]
pub async fn job_cancel(b: B<'_>, job_id: String) -> ApiResult<()> {
    b.jobs.cancel(&job_id)
}

// ---------------------------------------------------------------- accounts

#[tauri::command]
pub async fn auth_accounts(b: B<'_>) -> ApiResult<Value> {
    Ok(b.auth_accounts().await)
}
#[tauri::command]
pub async fn auth_login_start(b: B<'_>) -> ApiResult<Value> {
    b.inner().auth_login_start().await
}
#[tauri::command]
pub async fn auth_login_cancel(b: B<'_>, flow_id: String) -> ApiResult<()> {
    b.auth_login_cancel(&flow_id);
    Ok(())
}
#[tauri::command]
pub async fn auth_set_active(b: B<'_>, account_id: String) -> ApiResult<Value> {
    b.auth_set_active(&account_id).await
}
#[tauri::command]
pub async fn auth_remove(b: B<'_>, account_id: String) -> ApiResult<Value> {
    b.auth_remove(&account_id).await
}
#[tauri::command]
pub async fn auth_add_offline(b: B<'_>, name: String) -> ApiResult<Value> {
    b.auth_add_offline(&name).await
}

// ---------------------------------------------------------------- content

#[tauri::command]
pub async fn news_list(b: B<'_>) -> ApiResult<Value> {
    b.news_list().await
}
#[tauri::command]
pub async fn stats_get(b: B<'_>) -> ApiResult<Value> {
    b.stats_get()
}

// ---------------------------------------------------------------- UI storage

#[tauri::command]
pub async fn themes_list(b: B<'_>) -> ApiResult<Vec<Value>> {
    b.themes().list()
}
#[tauri::command]
pub async fn theme_save(b: B<'_>, theme: Value) -> ApiResult<Value> {
    b.themes().save(&theme)
}
#[tauri::command]
pub async fn theme_delete(b: B<'_>, id: String) -> ApiResult<()> {
    b.themes().delete(&id)
}
#[tauri::command]
pub async fn layouts_list(b: B<'_>) -> ApiResult<Vec<Value>> {
    b.layouts().list()
}
#[tauri::command]
pub async fn layout_save(b: B<'_>, layout: Value) -> ApiResult<Value> {
    b.layouts().save(&layout)
}
#[tauri::command]
pub async fn layout_delete(b: B<'_>, id: String) -> ApiResult<()> {
    b.layouts().delete(&id)
}

// ---------------------------------------------------------------- dev

/// Writes a line from the page into the app log (used by the CRAFTBERT_E2E test hook).
#[tauri::command]
pub async fn dev_log(msg: String) -> ApiResult<()> {
    tracing::info!(target: "craftbert::page", "{msg}");
    Ok(())
}

// ---------------------------------------------------------------- plugins

#[tauri::command]
pub async fn plugin_list(b: B<'_>) -> ApiResult<Vec<Value>> {
    b.plugin_list()
}
#[tauri::command]
pub async fn plugin_set_enabled(b: B<'_>, id: String, enabled: bool) -> ApiResult<()> {
    b.plugin_set_enabled(&id, enabled)
}
#[tauri::command]
pub async fn plugin_storage_get(b: B<'_>, id: String) -> ApiResult<Value> {
    b.plugin_storage_get(&id)
}
#[tauri::command]
pub async fn plugin_storage_set(b: B<'_>, id: String, data: Value) -> ApiResult<()> {
    b.plugin_storage_set(&id, &data)
}
