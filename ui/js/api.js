// The ONLY door to the backend. Contract: docs/API.md.
// Inside Tauri: window.__TAURI__.core.invoke / event.listen.
// In a plain browser: the mock backend in mock.js.

const TAURI = window.__TAURI__;
export const isTauri = !!(TAURI && TAURI.core);

let mockP = null;
function mock() {
  mockP ??= import('./mock.js').then((m) => m.createMock());
  return mockP;
}

/** Raw command call. Rejects with {code, message} objects (see API.md "Errors"). */
export async function call(cmd, args = {}) {
  try {
    if (isTauri) return await TAURI.core.invoke(cmd, args);
    return await (await mock()).invoke(cmd, args);
  } catch (e) {
    throw normalizeError(e);
  }
}

function normalizeError(e) {
  if (e && typeof e === 'object' && 'code' in e) return e;
  if (typeof e === 'string') {
    try { const j = JSON.parse(e); if (j.code) return j; } catch { /* plain string */ }
    return { code: 'error', message: e };
  }
  return { code: 'error', message: String(e?.message || e) };
}

/** Subscribe to a backend event. Returns an unsubscribe function (sync). */
export function on(event, cb) {
  let un = null, dead = false;
  const p = isTauri
    ? TAURI.event.listen(event, (e) => cb(e.payload))
    : mock().then((m) => m.listen(event, cb));
  p.then((u) => { if (dead) u(); else un = u; });
  return () => { dead = true; if (un) un(); };
}

/** Files dropped on the window. cb({paths?: string[], files?: File[]}) */
export function onFileDrop(cb) {
  if (isTauri) return on('tauri://drag-drop', (p) => cb({ paths: p.paths || [] }));
  const over = (e) => { if (e.dataTransfer?.types?.includes('Files')) e.preventDefault(); };
  const drop = (e) => {
    if (!e.dataTransfer?.files?.length) return;
    e.preventDefault();
    cb({ files: [...e.dataTransfer.files] });
  };
  window.addEventListener('dragover', over);
  window.addEventListener('drop', drop);
  return () => { window.removeEventListener('dragover', over); window.removeEventListener('drop', drop); };
}

// ---------- typed wrappers (names match docs/API.md) ----------

export const api = {
  // app + settings
  appInfo: () => call('app_info'),
  settingsGet: () => call('settings_get'),
  settingsSet: (settings) => call('settings_set', { settings }),
  uiStateGet: () => call('ui_state_get'),
  uiStateSet: (state) => call('ui_state_set', { state }),
  openUrl: (url) => call('open_url', { url }),
  openPath: (path) => call('open_path', { path }),
  pickFile: (filters) => call('pick_file', { filters }),
  saveFile: (name, content) => call('save_file', { name, content }),
  fileReadText: (path) => call('file_read_text', { path }), // Tauri only: dropped .json files

  // instances
  instanceList: () => call('instance_list'),
  instanceCreate: (spec) => call('instance_create', { spec }),
  instanceUpdate: (id, patch) => call('instance_update', { id, patch }),
  instanceClone: (id, name, modsMode) => call('instance_clone', { id, name, modsMode }),
  instanceDelete: (id) => call('instance_delete', { id }),
  instanceOpenFolder: (id) => call('instance_open_folder', { id }),
  versionsList: (includeSnapshots) => call('versions_list', { includeSnapshots }),
  loaderVersions: (loader, mcVersion) => call('loader_versions', { loader, mcVersion }),
  javaList: () => call('java_list'),

  // launch
  prelaunchCheck: (id) => call('prelaunch_check', { id }),
  instanceLaunch: (id, accountId) => call('instance_launch', { id, accountId }),
  instanceKill: (id) => call('instance_kill', { id }),
  logRead: (id) => call('log_read', { id }),
  crashAnalyze: (id) => call('crash_analyze', { id }),

  // time capsule
  snapshotList: (id) => call('snapshot_list', { id }),
  snapshotCreate: (id, label) => call('snapshot_create', { id, label }),
  snapshotRestore: (id, snapshotId) => call('snapshot_restore', { id, snapshotId }),
  snapshotDiff: (id, from, to) => call('snapshot_diff', { id, from, to: to ?? null }),

  // mods
  modsSearch: (query, filter) => call('mods_search', { query, filter }),
  modsProject: (source, projectId) => call('mods_project', { source, projectId }),
  modsResolve: (instanceId, project) => call('mods_resolve', { instanceId, project }),
  modsApply: (instanceId, plan) => call('mods_apply', { instanceId, plan }),
  modsInstalled: (instanceId) => call('mods_installed', { instanceId }),
  modsSetEnabled: (instanceId, file, enabled) => call('mods_set_enabled', { instanceId, file, enabled }),
  modsRemove: (instanceId, file) => call('mods_remove', { instanceId, file }),
  modsCheckUpdates: (instanceId) => call('mods_check_updates', { instanceId }),
  modsUpdate: (instanceId, files) => call('mods_update', { instanceId, files }),
  setsList: () => call('sets_list'),
  setsApply: (setId, instanceId) => call('sets_apply', { setId, instanceId }),
  setsSave: (set) => call('sets_save', { set }),
  modpackImport: (source) => call('modpack_import', { source }),
  modpackExport: (instanceId) => call('modpack_export', { instanceId }),
  recipeExport: (instanceId) => call('recipe_export', { instanceId }),
  recipeImport: (source) => call('recipe_import', { source }),

  // jobs
  jobsList: () => call('jobs_list'),
  jobCancel: (jobId) => call('job_cancel', { jobId }),

  // auth
  authAccounts: () => call('auth_accounts'),
  authLoginStart: () => call('auth_login_start'),
  authLoginCancel: (flowId) => call('auth_login_cancel', { flowId }),
  authSetActive: (accountId) => call('auth_set_active', { accountId }),
  authRemove: (accountId) => call('auth_remove', { accountId }),
  authAddOffline: (name) => call('auth_add_offline', { name }),

  // content
  newsList: () => call('news_list'),
  statsGet: () => call('stats_get'),

  // ui storage
  themesList: () => call('themes_list'),
  themeSave: (theme) => call('theme_save', { theme }),
  themeDelete: (id) => call('theme_delete', { id }),
  layoutsList: () => call('layouts_list'),
  layoutSave: (layout) => call('layout_save', { layout }),
  layoutDelete: (id) => call('layout_delete', { id }),

  // plugins
  pluginList: () => call('plugin_list'),
  pluginSetEnabled: (id, enabled) => call('plugin_set_enabled', { id, enabled }),
  pluginStorageGet: (id) => call('plugin_storage_get', { id }),
  pluginStorageSet: (id, data) => call('plugin_storage_set', { id, data }),
};
