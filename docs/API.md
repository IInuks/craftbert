# craftbert: app ↔ ui contract (draft by the ui agent)

The UI calls the backend **only** through `ui/js/api.js`. Inside Tauri that is
`window.__TAURI__.core.invoke(cmd, args)` and `window.__TAURI__.event.listen(event, cb)`
(`app.withGlobalTauri = true` in `tauri.conf.json`). In a browser `ui/js/mock.js` implements
this exact contract, so the mock is the executable reference: when in doubt, read the mock.

Conventions

- **Command names** snake_case. **Argument names** camelCase on the JS side (Tauri 2 maps them to
  the snake_case Rust parameter names by default, e.g. `instanceId` → `instance_id`).
- **Payload/return fields** snake_case (serde default), timestamps ISO-8601 UTC strings,
  sizes in bytes, durations in seconds.
- **Errors**: reject with a serialized object `{ "code": string, "message": string }`
  (message is German and shown to the user as is). Codes the UI reacts to:
  `no_account`, `auth_expired`, `no_client_id`, `already_running`, `not_found`, `invalid`,
  `cancelled`. Anything else is shown as a generic error toast.
- Long work (install, mods, modpacks) returns a `job_id` at once and reports through
  `job_progress` events. Commands never block for more than a few seconds, except
  `instance_launch` (see there).

## Types

```ts
Loader      = { kind: "vanilla"|"fabric"|"quilt"|"forge"|"neoforge", version: string|null }
Instance    = { id, name, mc_version, loader: Loader, java: string|null, memory_mb: number,
                jvm_args: string, icon: string|null, look: string|null /* theme id */,
                group: string|null, created, last_played: string|null, playtime_s: number,
                status: "not_installed"|"ready"|"preparing"|"running"|"crashed",
                mod_count: number }
Version     = { id, kind: "release"|"snapshot"|"old_beta"|"old_alpha", released }
LoaderVer   = { version, stable: boolean }
Java        = { path, version, vendor, managed: boolean }
Settings    = { data_dir, curseforge_key, msa_client_id, default_java: string|null,
                default_memory_mb, default_jvm_args, language: "de",
                instance_looks: boolean, motion: "system"|"full"|"none", close_on_launch: boolean }
Job         = { id, title, instance_id: string|null, stage: string, done: number, total: number,
                unit: "bytes"|"files", speed_bps: number|null,
                state: "running"|"done"|"failed"|"cancelled", error: string|null, started }
LogLine     = { instance_id, ts, level: "DEBUG"|"INFO"|"WARN"|"ERROR"|"FATAL", thread, text }
Snapshot    = { id, created, reason: string, mods_count, size }
Diff        = { from, to: string|null, added: string[], removed: string[],
                changed: { path, summary }[] }            // paths relative to the game dir
InstalledMod= { file, name, version, source: "modrinth"|"curseforge"|"unknown",
                project_id: string|null, kind: "mod"|"resourcepack"|"shader"|"datapack",
                enabled: boolean, set: string|null /* building block name */,
                update: { version, file } | null }
SourceRef   = { source: "modrinth"|"curseforge", project_id, url }
Hit         = { key /* stable merge key */, title, author, description, downloads, updated,
                kinds: string[], loaders: string[], categories: string[], color?: string,
                icon_url?: string, sources: SourceRef[] /* 2 entries when found on both */ }
SearchFilter= { kind: "mod"|"resourcepack"|"shader"|"modpack"|"datapack",
                sort: "downloads"|"relevance"|"updated", sources: string[] /* empty = all */,
                mc_version: string|null, loader: string|null, offset: number, limit: number }
ProjectInfo = { id, slug, source, title, author, description, body, body_format: "markdown"|"html",
                icon_url|null, downloads, follows, categories, loaders, kind,
                gallery: { url, full_url|null /* original upload, Modrinth */, title|null, description|null }[],
                url, source_url|null, issues_url|null, wiki_url|null, license|null, mc_versions, updated, created }
InstallPlan = { instance_id, project: { key, title, source: SourceRef, kind },
                version: { id, name, file, size, mc_version, loader },
                dependencies: { title, version, source, reason: "required", already_installed, size }[],
                conflicts: { title, reason }[], already_installed: boolean, total_size }
CrashAnalysis = { suspect: { file, name, version } | null, confidence: "high"|"medium"|"low",
                  reason: string, excerpt: string, report_path: string|null }
Account     = { id, name, uuid, kind: "msa"|"offline", state: "ok"|"expired", expires: string|null }
Accounts    = { active: string|null, accounts: Account[] }
DeviceFlow  = { flow_id, user_code, verification_uri, expires_in, interval }
Theme       = see docs/UI.md "Theme tokens" (stored as JSON in themes/<id>.json)
Layout      = see docs/UI.md "Layouts" (stored as JSON in layouts/<id>.json)
PluginInfo  = { id, manifest: { id, name, version, author, description, entry, api,
                permissions: string[] }, entry_url: string, enabled: boolean }
```

## Commands

### App, settings, UI state

| Command | Args | Returns | Notes |
|---|---|---|---|
| `app_info` | – | `{ name, version, backend, data_dir }` | |
| `settings_get` | – | `Settings` | settings.toml |
| `settings_set` | `settings: Partial<Settings>` | `Settings` | merge + write |
| `ui_state_get` | – | `{ layout?, theme?, selected? }` | small JSON (ui-state.json) |
| `ui_state_set` | `state: object` | `null` | merge |
| `open_url` | `url` | `null` | system browser (tauri-plugin-opener) |
| `open_path` | `path` | `null` | file manager / editor |
| `pick_file` | `filters: {name, extensions[]}[]` | `string\|null` | native file dialog |
| `save_file` | `name, content` | `{ path }` | save dialog, writes text (cancel → `cancelled`) |
| `file_read_text` | `path` | `string` | Tauri only: text of a dropped `.json` file (≤ 4 MB), for layout/recipe drops |

### Instances (cb-core)

| Command | Args | Returns |
|---|---|---|
| `instance_list` | – | `Instance[]` |
| `instance_create` | `spec: { name, mc_version, loader: Loader, group?, icon? }` | `Instance` (status `not_installed`) |
| `instance_update` | `id, patch: Partial<{name, group, java, memory_mb, jvm_args, look, icon}>` | `Instance` |
| `instance_clone` | `id, name, modsMode: "link"\|"copy"` | `Instance` ("Ableger"; takes a first snapshot) |
| `instance_delete` | `id` | `null` |
| `instance_open_folder` | `id` | `null` |
| `versions_list` | `includeSnapshots: boolean` | `Version[]` newest first |
| `loader_versions` | `loader, mcVersion` | `LoaderVer[]` newest first |
| `java_list` | – | `Java[]` (managed runtimes + found on the system) |

### Launch

| Command | Args | Returns | Notes |
|---|---|---|---|
| `prelaunch_check` | `id` | `{ ok, issues: { level: "error"\|"warn"\|"info", code, text, mod? }[] }` | incompatibilities, missing deps, wrong Java, memory |
| `instance_launch` | `id, accountId` | `{ pid }` | prepares first if needed (emits `job_progress` + `instance_state: preparing`), refreshes the token, then starts. Resolves once the process runs. Errors: `no_account`, `auth_expired`, `already_running` |
| `instance_kill` | `id` | `null` | |
| `log_read` | `id` | `LogLine[]` | tail of latest.log (for instances not started in this session) |
| `crash_analyze` | `id` | `CrashAnalysis\|null` | newest crash report / latest.log |

### Time capsule (cb-core snapshot)

| Command | Args | Returns |
|---|---|---|
| `snapshot_list` | `id` | `Snapshot[]` newest first |
| `snapshot_create` | `id, label: string\|null` | `Snapshot` |
| `snapshot_restore` | `id, snapshotId` | `null` (creates a "Vor Wiederherstellung" snapshot first, emits `mods_changed`) |
| `snapshot_diff` | `id, from, to: string\|null` | `Diff` (`to = null` → current state) |

### Mods (cb-mods)

Every command that changes files takes an automatic snapshot first (reason text in German,
e.g. "Vor Installation: Iris Shaders").

| Command | Args | Returns |
|---|---|---|
| `mods_search` | `query, filter: SearchFilter` | `{ hits: Hit[], total, offset, limit, pages, sources_disabled: string[] }` (`["curseforge"]` without key). Empty `query` = browse (UI sorts by downloads). `pages` = ceil(biggest single-source total / limit), capped at 10 000 results; every source is asked for the same `offset..offset+limit` (limit ≤ 50) |
| `mods_project` | `source, projectId` | `ProjectInfo` (detail view) |
| `mods_resolve` | `instanceId, project: { key, source: SourceRef }` | `InstallPlan` |
| `mods_apply` | `instanceId, plan: InstallPlan` | `{ job_id }` → `mods_changed` with `installed` when done |
| `mods_installed` | `instanceId` | `InstalledMod[]` (from mods.lock.toml + hash lookup) |
| `mods_set_enabled` | `instanceId, file, enabled` | `null` |
| `mods_remove` | `instanceId, file` | `null` |
| `mods_check_updates` | `instanceId` | `{ file, name, from, to }[]` |
| `mods_update` | `instanceId, files: string[]` | `{ job_id }` |
| `sets_list` | – | `{ id, name, mods: string[], instances: string[] }[]` (building blocks) |
| `sets_save` | `set` | `set` |
| `sets_apply` | `setId, instanceId` | `{ job_id }` |
| `modpack_import` | `source: { path }` (Tauri) / `{ name }` (mock) | `{ job_id, instance: Instance }` |
| `modpack_export` | `instanceId` | `{ path }` (.mrpack) |
| `recipe_export` | `instanceId` | `{ name, content }` or `{ path }` (recipe JSON: `format: "craftbert-recipe/1"`) |
| `recipe_import` | `source: { path } \| { content, name }` | `{ job_id, instance }` |

Recipe format `craftbert-recipe/1`: see the module doc of `app/src/recipe.rs` (instance settings,
mods with source/project/version ids, text files of `config/`). Only mods with a source are rebuilt;
the job ends with error code `manual_download` listing the files without source.

### Jobs

| Command | Args | Returns |
|---|---|---|
| `jobs_list` | – | `Job[]` (running + recent) |
| `job_cancel` | `jobId` | `null` |

### Accounts (cb-auth)

| Command | Args | Returns | Notes |
|---|---|---|---|
| `auth_accounts` | – | `Accounts` | |
| `auth_login_start` | – | `DeviceFlow` | error `no_client_id` when settings has none. Progress via `auth_status` |
| `auth_login_cancel` | `flowId` | `null` | |
| `auth_set_active` | `accountId` | `Accounts` | |
| `auth_remove` | `accountId` | `Accounts` | |
| `auth_add_offline` | `name` | `Account` | dev only; `invalid` for bad names |

### Content

| Command | Args | Returns |
|---|---|---|
| `news_list` | – | `{ id, kind: "release"\|"snapshot"\|"launcher", version, title, date, body, url\|null }[]` |
| `stats_get` | – | `{ total_playtime_s, instances: { id, name, playtime_s, sessions, last_played }[], days: { date, seconds }[14] }` |

### UI storage (files in the data folder, content owned by the UI)

| Command | Args | Returns |
|---|---|---|
| `themes_list` | – | `Theme[]` (user themes in `themes/*.json`; bundled ones ship in `ui/themes/`) |
| `theme_save` | `theme` | `Theme` |
| `theme_delete` | `id` | `null` |
| `layouts_list` | – | `Layout[]` (`layouts/*.json`) |
| `layout_save` | `layout` | `Layout` |
| `layout_delete` | `id` | `null` |

### Plugins

| Command | Args | Returns | Notes |
|---|---|---|---|
| `plugin_list` | – | `PluginInfo[]` | scans `plugins/<id>/plugin.toml`, parses TOML, `entry_url` must be importable by the webview (asset protocol: `convertFileSrc(path)`; enable `assetProtocol` scope for `$DATA/craftbert/plugins/**`) |
| `plugin_set_enabled` | `id, enabled` | `null` | stored in settings |
| `plugin_storage_get` | `id` | `object` | `plugins/<id>/data.json` |
| `plugin_storage_set` | `id, data` | `null` | |

## Events (backend → UI)

| Event | Payload |
|---|---|
| `job_progress` | `Job` (emit at most ~5×/s per job, and once on every state change) |
| `instance_state` | `{ id, status }` |
| `instance_exit` | `{ id, code, crashed: boolean, session_s, analysis: CrashAnalysis\|null }` (playtime already added; `analysis` set when crashed) |
| `instances_changed` | `{}` (list changed: create/clone/delete/import/update) |
| `log_line` | `LogLine` (stdout/stderr of the game, parsed log4j level/thread when possible) |
| `mods_changed` | `{ instance_id, installed?: string[] }` (`installed` = titles, triggers plugin hook `modInstalled`) |
| `auth_status` | `{ flow_id, state: "pending"\|"done"\|"error", step?: "waiting"\|"xbox"\|"xsts"\|"minecraft"\|"profile", account?: Account, message? }` |
| `accounts_changed` | `{}` |
| `tauri://drag-drop` | Tauri built-in, `{ paths: string[] }`: modpacks (.mrpack/.zip), layouts and recipes (.json) |

## Implementation notes (app/)

- `mods_resolve` adds `plan_id` to the plan; pass the plan object back unchanged to `mods_apply`
  (unknown/expired ids are resolved again). The plan already contains every *required* dependency,
  transitively (cb-mods resolve); optional ones are left out. The UI installs without a
  confirmation dialog: resolve → (conflicts non-empty? toast, stop) → apply right away. `conflicts`
  also carries missing required dependencies and CurseForge files that need a manual download.
- `sets_save` accepts `{ name, items: SetItem[] }`, `{ name, instance_id }` (the user-picked mods of
  an instance) or `{ id, name, mods: titles }` (keeps the listed members). Instances that use the
  set get an apply job ("updates follow"). `sets_list` items also carry `items` and `description`.
- Job `error` codes besides the generic ones: `manual_download` (modpack/recipe imported, but some
  files must be fetched by hand; the message lists them).
- Settings also hold `game_wrapper` (command prefix for the game's java, e.g. `strat void`) and
  `plugins_disabled` (not sent to the UI).
- Plugins: `entry_url` = `cbplugin://localhost/<id>/<entry>` (custom protocol, served from
  `<data>/plugins/`, `Content-Type: text/javascript`, CORS `*`).

## Notes for the Tauri wiring

- `tauri.conf.json`: `app.withGlobalTauri: true`, `build.frontendDist: "../ui"`, CSP must allow
  `data:` images (board textures are generated SVG data URIs) and `style-src 'unsafe-inline'`
  (theme tokens are set as inline custom properties, extra theme CSS lives in a `<style>`).
- Plugins are ES modules loaded with `import(entry_url)`; the asset protocol (or a custom
  `craftbert-plugin://` protocol) must serve `plugins/**` with `Content-Type: text/javascript`.
- No command may touch the user's official game (Flatpak `com.mojang.Minecraft`).
