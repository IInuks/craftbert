# craftbert: plan

A custom Minecraft Java launcher (Linux first) with instances, mods from Modrinth and
CurseForge, a Microsoft login, and a UI you can customize as much as you like.
It launches the **official** game. It is a tool, not a remake of the game.
UI language: German (all strings in `ui/js/strings.js`). Code and comments: English.

## Architecture

```
craftbert/
  Cargo.toml              workspace
  crates/cb-core          data folders, instances, Mojang versions, downloads, Java, loaders, launch
  crates/cb-mods          Modrinth + CurseForge, unified search, dependencies, modpacks, updates
  crates/cb-auth          Microsoft device-code login → Xbox → XSTS → Minecraft, accounts
  app/                    Tauri 2 app: commands/events wiring the crates to the UI
  ui/                     frontend: plain HTML/CSS/JS (ES modules), NO build step, no npm
  docs/                   plan, notes, API.md (contract between app and ui)
```

- Build: `cargo build` (user-level ~/.cargo/bin). Tauri needs webkit2gtk-4.1, which
  only the Arch stratum has → build/start the app with `strat arch cargo …`. Crates without
  a GUI can also be tested normally.
- No tauri-cli: `app/` uses `tauri-build` in build.rs, `frontendDist = "../ui"`.
- Async: tokio. HTTP: reqwest (rustls). Errors: `thiserror` in the crates, `anyhow` in the app.
- Data folder: `$XDG_DATA_HOME/craftbert` (default ~/.local/share/craftbert)
  - `instances/<id>/instance.toml` + `instances/<id>/minecraft/` (= game dir)
  - `meta/` shared: `versions/`, `libraries/`, `assets/`, `java/`
  - `accounts.json` (0600), `settings.toml`, `themes/`, `layouts/`, `plugins/`
  - `snapshots/<instance-id>/` (time capsule, see below)
- Tests must NEVER write to the real data folder: every API takes a `Paths` root,
  tests use tempdirs. The user's official game (Flatpak com.mojang.Minecraft) is never touched.

## Crate contracts (public API, rough draft — owners may refine it, document it in docs/API.md)

cb-core:
- `Paths::new(root)`, `Paths::default()`
- `Instance { id, name, mc_version, loader: Loader{kind: Vanilla|Fabric|Quilt|Forge|NeoForge, version}, java: Option<path>, memory_mb, jvm_args, icon, look: Option<String> (theme id), created, last_played, playtime_s, group }`
- `InstanceStore`: list/create/rename/clone("Ableger")/delete/import folder
- `versions::manifest()` (piston-meta), `loaders::{fabric,quilt,forge,neoforge}::versions(mc)`
- `install::prepare(instance, progress_cb)` → client jar, libraries, natives, assets (sha1-checked,
  parallel, resumable), Java runtime from Mojang's java-runtime manifest, loader install
  (Fabric/Quilt via meta profile; Forge/NeoForge via installer + run processors)
- `launch::launch(instance, LaunchAuth{name, uuid, token, user_type, xuid}, log_cb) -> Child`,
  argument build from version JSON (rules, features, `${…}` substitution, inheritsFrom)
- Time capsule: `snapshot::{create, list, restore, diff}`: captures mods/, config/, instance.toml
  (no worlds by default), automatically before every mod change/update

cb-mods:
- `ModSource` trait: Modrinth (no key), CurseForge (key from settings; without one → source disabled)
- `search(query, filter{mc_version, loader, kind: Mod|Resourcepack|Shader|Modpack|Datapack, sort}) -> Vec<Hit>`
  merged from both sources, duplicates (same mod on both) joined into one hit with 2 sources
- `versions(project)`, `resolve(project, instance) -> InstallPlan` (required dependencies,
  incompatibilities, already installed), `apply(plan, instance)`
- Installed mods: `mods.lock.toml` per instance (source, project id, file id, hash, enabled, set)
- Updates: `check_updates(instance)`, Modrinth hash lookup for files of unknown origin
- Modpacks: import `.mrpack` and CurseForge zip; export `.mrpack`
- "Building blocks" (mod sets): named sets (e.g. performance), added to several instances,
  updates follow
- Crash analyzer: read crash-report/latest.log, name the suspected mod

cb-auth:
- Device-code flow (`login.microsoftonline.com/consumers/oauth2/v2.0/devicecode`), scope
  `XboxLive.signin offline_access`, → XBL → XSTS → `login_with_xbox` → entitlements → profile
- Refresh on start, several accounts, active account
- `msa_client_id` comes from settings.toml (Azure app registration by the user; new apps must be
  approved by Mojang for the Minecraft API). Without an id: clear error message + instructions.
  NEVER use another launcher's client id.
- Offline test account (dev only, for launch tests without a login)

## Frontend: design and customization (detailed by the UI agent with the frontend-design skill)

Customization goals (chosen by the user): **themes & colors, free layout, plugins/scripts**.

Metaphor proposal (the UI agent checks and refines it with the skill process, but must not
fall back to a generic dark launcher with a green accent; Modrinth looks like that and we
want to look different):
- **Pegboard**: the main view is a pegboard. Panels (instance list, news/changelog,
  mod search, log, account, stats, plugin panels…) hang on a peg grid and snap to the
  holes, can be moved, resized, taken down and hung back up from a "drawer".
  Layouts are saved as JSON (`layouts/*.json`) and can be switched.
- Theme = token JSON (colors, fonts, corner radii, peg spacing, background image/pattern,
  blur, motion) + optional extra CSS. Live theme editor in the app.
  Ship several themes that differ clearly from one another (not just recolors).
- Plugins: JS modules in `plugins/<name>/plugin.js` + `plugin.toml`. API object:
  `registerPanel`, `registerCommand`, `registerTheme`, hooks (`beforeLaunch`, `afterExit`,
  `modInstalled`), access only through the API (calls are relayed to Tauri), permissions in plugin.toml.
- Command palette Ctrl+K for everything (start instance, search mod, switch theme/layout).
  Keyboard-first (the user works with a tiling WM).

## Features beyond the usual

- Time capsule: automatic snapshot before every change, restore with one click, diff view.
- "Ableger": clone an instance (link/copy mods), try things out, throw them away.
- Building blocks: reusable mod sets.
- Recipe: share an instance as a small file (mods.lock + config), import = rebuild it.
- Crash analyzer with the suspected mod + "disable and restart".
- Playtime/stats per instance.
- Pre-launch check: incompatibilities, missing dependencies, wrong Java.

## Agents (phase 1, in parallel, each in its own git worktree, each owns ONE area)

| Agent | Owns | Done when |
|---|---|---|
| core | crates/cb-core | vanilla 1.21.x + Fabric can be fully prepared and started with an offline account (test in a tempdir data folder, game window appears / log shows "Setting user") |
| mods | crates/cb-mods | Modrinth search/resolve/install/update/mrpack import tested against the real API; CurseForge implemented, tests skipped without a key |
| auth | crates/cb-auth | flow complete, unit tests with mocked HTTP (wiremock), CLI example `cargo run --example login` |
| ui | ui/ + docs/UI.md | complete UI against `ui/js/api.js` with a mock backend (runs in the browser without Tauri), pegboard, themes, theme editor, layouts, plugin API, palette |

Phase 2 (manager): app/ Tauri wiring, docs/API.md ↔ ui/js/api.js, integration, test with the user.

Rules for all agents: work only in your own area (other crates are off-limits, the workspace
Cargo.toml is touched only to add dependencies of your own crate), commit often in your own
worktree branch, `cargo clippy` + `cargo test` green, notes in `docs/<agent>-NOTES.md`.
