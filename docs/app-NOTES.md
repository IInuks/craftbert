# app notes (Tauri 2 shell)

`app/` (crate `craftbert`) wires cb-core, cb-mods and cb-auth to the UI in `ui/` along
docs/API.md. Logic lives in a Tauri-free `Backend` (app/src/backend.rs + modules), commands
in app/src/commands.rs are thin async wrappers, so the backend is unit-tested against
tempdir data roots with a recording `TestHost`.

## Build / run (Bedrock Linux)

webkit2gtk-4.1 only exists in the Arch stratum. Use a separate target dir so Arch-built
build scripts never mix with Void-built ones:

```sh
CARGO_TARGET_DIR=$PWD/target/arch strat arch ~/.cargo/bin/cargo build -p craftbert          # debug
CARGO_TARGET_DIR=$PWD/target/arch strat arch ~/.cargo/bin/cargo test --workspace
CARGO_TARGET_DIR=$PWD/target/arch strat arch ~/.cargo/bin/cargo clippy --workspace --all-targets
scripts/craftbert.sh                                   # builds release on first use, then starts
CRAFTBERT_DATA=/tmp/cb CRAFTBERT_PROFILE=debug scripts/craftbert.sh   # scratch data root, debug build
```

The workspace now includes `app`, so `cargo test --workspace` outside `strat arch` fails at
webkit2gtk's pkg-config check. No tauri-cli: `build.rs` = `tauri_build::build()`,
`frontendDist = "../ui"`, `bundle.active = false` (no installer).

Environment (all set by `scripts/craftbert.sh`):

| Variable | Why |
|---|---|
| `CRAFTBERT_DATA` | data root override (tests/dev); default `~/.local/share/craftbert` (`Paths::default_root`) |
| `CRAFTBERT_GAME_WRAPPER=strat void` | **needed**: the app runs in Arch, but the NVIDIA GL/EGL libs only exist in Void. Without it the game dies right after "Setting user" with `failed to load driver: nvidia-drm … GLXBadCurrentWindow`. The app writes `meta/wrappers/java-<hash>.sh` (`exec strat void <java> "$@"`) and starts that. A non-empty `game_wrapper` in settings.toml wins over the env var. |
| `WEBKIT_DISABLE_DMABUF_RENDERER=1` | precaution for WebKitGTK on Wayland + NVIDIA. The webview also rendered fine without it here (only harmless `MESA-EGL … driver (null)` warnings). |
| `DRI_PRIME` unset | an inherited DRI_PRIME broke EGL for other Arch-stratum apps (see Flatpak note in memory) |
| `CRAFTBERT_E2E=<file.js>` | test hook: the file is evaluated in the page 3 s after start; `dev_log` writes into the app log |

`scripts/craftbert.desktop` is a ready menu entry (not installed; it points to
`/home/vifim/craftbert/scripts/craftbert.sh` and `app/icons/icon.png`).

## Data root layout added by the app

```
settings.toml          Settings (+ game_wrapper, plugins_disabled)
ui-state.json          UI state (layout/theme/selected …)
themes/<id>.json       user themes        layouts/<id>.json   user layouts
plugins/<id>/          plugin.toml, plugin.js, data.json (plugin storage); .examples-installed
sets.toml              building blocks (cb-mods SetStore)
sessions.json          play sessions {instance_id, start, seconds} for stats (last 5000)
meta/news.json         last Mojang patch notes (offline fallback)
meta/wrappers/         java wrapper scripts (game_wrapper)
instances/<id>/minecraft/logs/launcher-output.log   raw stdout/stderr of the last session
```

## How things map

- Instance ↔ UI: unix times → ISO, `jvm_args` Vec ↔ string (small shell split), loader version
  `""` ↔ `null`. `status`: running (process map) > preparing (launch in progress / prepare job) >
  crashed (last exit this session) > ready (version JSON + client jar present) > not_installed.
  `mod_count` = jars in mods/.
- Instance → cb-mods `Target::new(instance_dir, mc, loader, version)` (`instances::target`).
- cb-auth `LaunchAuth` → cb-core `LaunchAuth` (`game::core_launch_auth`). Launch refreshes an expired
  MSA token via `AccountStore::ensure_fresh` (errors → `auth_expired`, network → `network`).
- `instance_launch`: `launching` guard → account → prepare as job "<name> vorbereiten" (always;
  ~1 s when everything is there; cancel → `cancelled`) → launch → `{pid}`. A watcher task waits,
  records the session, decides crashed (`!killed && (new crash report || exit code ≠ 0)`; a
  signal kill counts as a normal end), runs the crash analyzer and emits
  `instance_state` + `instance_exit` (+ `analysis`) + `instances_changed`.
- Crash analysis: cb-mods `analyze_instance` → UI shape (suspect = top suspect with lock file name,
  confidence from score: ≥60 and clearly ahead → high, ≥30 → medium). If no mod is suspected, the
  last error lines of `launcher-output.log` are shown (GL/driver problems get a hint).
- Time capsule: a cb-core snapshot before every mods_apply / mods_update / mods_set_enabled /
  mods_remove / sets_apply ("Vor Installation: Sodium", "Vor Update: …", "Vor Deaktivieren: …",
  "Vor Entfernen: …", "Vor Baustein: …"), after modpack/recipe import, for each Ableger, and
  "Vor Wiederherstellung (…)" before a restore. Restore/delete refuse while the game runs.
- Untracked jars in mods/ etc. are listed as `source: "unknown"`; the first `mods_installed` per
  session starts a background `scan_unknown(adopt)` (Modrinth/CurseForge hash lookup) and emits
  `mods_changed` when it identified something.
- Jobs: tokio tasks; progress ≤ 5 events/s per job + every stage change; `job_cancel` aborts the
  task and runs a cleanup (modpack import: the half-created instance is deleted).
- Recipes: JSON `craftbert-recipe/1` (instance settings, mods with source/project/version ids,
  text files of `config/` ≤ 256 KB each / 4 MB total). Import creates "<name> (Rezept)", writes
  config, resolves the exact versions again (deps included), restores enabled flags + set names.
- Plugins: `cbplugin://localhost/<id>/<file>` custom protocol (path-checked, no dotfiles, CORS `*`,
  CSP `script-src 'self' cbplugin:`). The two UI example plugins are bundled (`include_str!`) and
  copied once on first start (deleted examples stay deleted, marker file).
- News: `launchercontent.mojang.com/v2/javaPatchNotes.json` (15 newest, cached 30 min + on disk);
  releases link to the Minecraft wiki page.
- Stats: `playtime_s` from instance.toml, `sessions` + 14-day histogram (local dates) from sessions.json.

## UI changes (only what the real backend needed; mock path unchanged)

- `main.js` drop handler: Tauri delivers every file drop as paths (HTML5 drops never reach the
  page), so drops are handled even while a dialog is open, and dropped `.json` files are read via
  the new `file_read_text` command (layouts + recipes).
- `util.downloadText`: inside Tauri uses `save_file` (native save dialog); the webview has no
  download manager.
- `api.js`: `fileReadText` wrapper.
- Mock checked in headless Chromium after the change (instances render, no start error).

## Tested

- `cargo test --workspace` (under strat arch): app has 30 unit tests (settings merge, JSON dirs,
  jobs lifecycle/cancel/failure, instance create/update/clone(copy)/delete, snapshots create/diff/
  restore, installed list + enable/disable/remove of locked and untracked files with snapshot
  labels, plan/hit mapping, crash mapping, raw-output crash fallback, java wrapper script, log4j
  parsing, sessions + stats, news mapping, accounts (offline add/active/remove, `no_client_id`),
  recipe export→import incl. config files and the `manual_download` error, plugins
  list/enable/storage/protocol path checks, example install).
- End-to-end in the real app (Tauri IPC, scratch data root, `scripts/e2e.js` + `e2e-launch.js`):
  app starts and shows the UI; both example plugins load through `cbplugin://`; news from Mojang;
  create "E2E Fabric" 1.21.4 (loader version empty → newest stable 0.20.1 resolved by prepare);
  search "sodium" (Modrinth, `sources_disabled: ["curseforge"]`) → resolve → apply job done →
  `sodium-fabric-0.6.13+mc1.21.4.jar` installed, snapshot "Vor Installation: Sodium" exists;
  offline account "Dev"; launch → prepare job (Java 21 runtime, client, libraries, assets,
  Fabric) → game window, log shows `Setting user: Dev` (with `game_wrapper = strat void`);
  killed by PID (SIGKILL) → `instance_exit {crashed:false, session_s:29}`, status ready,
  playtime 36 s in instance.toml, sessions.json + stats updated. Without the wrapper the game
  exited with code 1 after "Setting user" (GL driver, see above) and was reported as crashed.

- Mod browser in the real app (`CRAFTBERT_E2E=scripts/e2e-mods.js`, 2026-12-20): new Fabric 1.21.4
  instance; empty search lists popular mods ("Seite 1 von 500", 20 rows, 20/20 icons from
  cdn.modrinth.com loaded), page 2 has 20 other mods, back; one click on Mod Menu → no dialog,
  button "Prüfe … → 0 % → 37 % → Installiert", toast "Mod Menu installiert (+ Text Placeholder
  API, Fabric API)", lock has all three, snapshot "Vor Installation: Mod Menu". Plan for Inventory
  Profiles Next lists Fabric Language Kotlin + libIPN (transitive) and Fabric API as present.
  Detail dialog of Mod Menu / Sodium: 5 / 7 gallery images loaded. The script logs `SHOT <name>`
  and waits 3 s so an outside `grim` can take screenshots.

## Theme switch froze the window (fixed 2026-12-20)

Cause: `theme.js` cross-faded themes with `document.startViewTransition`. In WebKitGTK 2.54
with `WEBKIT_DISABLE_DMABUF_RENDERER=1` (our default, see above) any view transition – even one
with an empty callback – crashes the WebKitWebProcess. The UI process keeps the last frame, so
the window looks hung and only a restart helped (with the DMA-BUF renderer on, the same
transition works). Reproduced in the real app: first theme switch → WebKitWebProcess gone, no
more JS.

Fix: (1) the UI no longer uses View Transitions; `crossFade()` fades a fixed veil in the old
board color in, applies the theme, fades it out (latest switch wins while a fade runs).
(2) Safety net in `main.rs`: on `web-process-terminated` the page is reloaded (≤ 3 times per
minute) and an error is logged, so a renderer crash never leaves a dead window again.
Also: the theme follows a change of the selected instance's `look` without reselecting.

Checked in the real app (debug build, scratch data root, headless `wirbel --headless`):
switching via palette, Lackierer chips (incl. rapid clicks + live draft edits), per-instance
looks, then 60 mixed switches 25–145 ms apart: web process alive, no veil left, CPU back to 0 %.
Headless Chromium `--screenshot --virtual-time-budget` now also finishes for Lochblech.

## Open points

- Not tested live: Microsoft login (no client id yet), CurseForge (no key), modpack import/export
  and recipe import with real mods through the UI (the cb-mods parts are tested in cb-mods),
  update flow, building blocks UI (the UI has no "create set" dialog yet; `sets_save` supports it),
  native file dialogs (pick/save), close_on_launch (hides + shows the window), drag & drop.
- Cancelling a mod-apply/import job stops progress reporting but the cb-mods download keeps
  running to its end on a blocking thread (`util::run_unsend`: cb-mods' futures are not provably
  `Send`, rustc limitation). Prepare jobs cancel properly.
- `data_dir` from the settings dialog is ignored (the root is chosen by `CRAFTBERT_DATA` at start).
- Detail panel playtime is not refreshed after `instance_exit` (UI only re-renders the list) – UI side.
- Snapshot diff summaries are size-based ("1,2 MB → 1,3 MB"), no content diff.
- The prepare job is shown on every launch (~1 s when nothing is missing).
- No `sets_delete` command (not in API.md).
