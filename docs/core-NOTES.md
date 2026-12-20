# cb-core notes

Status and public API of `crates/cb-core` (for the Tauri wiring in phase 2).
All functions take a `Paths` (data folder root) — never hard-code the real folder in tests.
Async functions need a tokio runtime. Errors: `cb_core::Error` (thiserror), `Result<T>`.

## Status

| Area | State | Tested how |
|---|---|---|
| Paths, instances, store | done | unit tests (tempdir) |
| Mojang manifest, version JSON, rules/features, inheritsFrom | done | unit tests + real downloads |
| Downloads (parallel 16, sha1, resume via `.part` + Range, skip existing, retries) | done | unit tests + real 1.21.4 prepare (~600 MB) |
| Java (Mojang java-runtime manifest, per `javaVersion.component`) | done | real install of java-runtime-delta (21) + gamma (17) |
| Fabric, Quilt | done | real launch 1.21.4 ("Setting user", "Backend library: LWJGL") |
| NeoForge | done | real install (6 processors) + launch 1.21.4 |
| Forge (installer spec ≥ 0 with processors, ≈1.12.2-late and newer) | done | real install + launch 1.20.1 (see below) |
| Forge legacy installer format (≤ 1.12.2 early, `install`/`versionInfo`) | **not supported** | returns `Error::Loader` |
| Launch: new `arguments` + old `minecraftArguments`, `${…}`, classpath, natives, memory, JVM args | done | unit tests + real launches |
| Playtime / last_played | done | `GameProcess::wait` writes instance.toml |
| Time capsule (snapshot create/list/restore/diff/delete/gc) | done | unit tests |
| Pre-launch check | done | unit test + used in the example |

Manual verification: `cargo run -p cb-core --example launch -- <data-dir> 1.21.4 [fabric|quilt|forge|neoforge[:ver]] [--kill-on-ready] [--no-launch]`
(starts the real game with an offline account; `--kill-on-ready` kills it as soon as the log shows it loading).
Network tests: `cargo test -p cb-core --test online -- --ignored --nocapture`.

## Data layout (inside the root)

```
instances/<id>/instance.toml          Instance (TOML)
instances/<id>/minecraft/             game dir
meta/version_manifest_v2.json         cached Mojang manifest (offline fallback)
meta/versions/<vid>/<vid>.json|.jar   vanilla + loader profiles (loader ids below)
meta/libraries/ meta/assets/          shared maven tree / assets (objects, indexes, virtual)
meta/java/<component>/                Mojang JRE (+ .craftbert-runtime.json marker)
meta/natives/<vid>/                   legacy natives + LWJGL extract dir
meta/tmp/                             installer scratch
snapshots/<instance-id>/<snap>.json   time capsule manifests; objects/<aa>/<sha256>
```

Version ids: vanilla `1.21.4`, `fabric-loader-<v>-<mc>`, `quilt-loader-<v>-<mc>`,
`<mc>-forge-<v>`, `neoforge-<v>` (`loaders::version_id`).

## Public API

### Paths (`cb_core::Paths`)
- `Paths::new(root)`, `Paths::default()` (= `$XDG_DATA_HOME/craftbert` or `~/.local/share/craftbert`), `Paths::default_root()`
- `root() instances() instance_dir(id) game_dir(id) meta() versions() version_json(id) version_jar(id) libraries() assets() java() natives(vid) tmp() snapshots(inst) accounts() settings()`

### Instances (`cb_core::instance`)
- `Instance { id, name, mc_version, loader: Loader{kind, version}, java: Option<PathBuf>, memory_mb, jvm_args, game_args, icon, look, created, last_played, playtime_s, group, cloned_from }`
  (all serde; `LoaderKind` serializes as `"vanilla"|"fabric"|"quilt"|"forge"|"neoforge"`;
  `loader.version == ""` means "newest stable", resolved and saved by `prepare`).
  Times are unix seconds. `jvm_args` non-empty replaces the version's `default-user-jvm` args.
- `NewInstance { name, mc_version, loader, group, icon }`
- `InstanceStore::new(paths)`:
  `list() -> Vec<Instance>` (last played first), `get(id)`, `save(&inst)`, `create(NewInstance)`,
  `rename(id, name)` (id stays), `clone_instance(id, new_name)` ("Ableger", mods hard-linked),
  `delete(id)` (also its snapshots), `import_folder(path, NewInstance)` (craftbert instance folder
  or a plain `.minecraft` folder), `add_playtime(id, secs, started_at)`, `touch_last_played(id)`.

### Versions (`cb_core::versions`)
- `manifest() -> VersionManifest` (piston-meta), `manifest_cached(paths)` (writes cache, offline fallback)
- `VersionManifest { latest{release,snapshot}, versions: Vec<ManifestEntry{id, kind, url, time, release_time, sha1}> }`, `find(id)`
- `fetch_version_json(paths, Option<&manifest>, id)`, `load_version(paths, id) -> VersionJson` (merged inheritsFrom chain)
- `rules_allow`, `eval_args`, `Features`, `MavenCoord`, `Library::resolve`

### Loaders (`cb_core::loaders`)
- `versions(kind, mc) -> Vec<LoaderVersion{version, stable}>` (newest first), `latest(kind, mc)`, `version_id(mc, &loader)`
- Forge versions are the part after `<mc>-` (e.g. `47.4.10`); NeoForge full version (`21.4.161`).

### Install (`cb_core::install`)
- `prepare(paths, &mut Instance, &ProgressFn) -> Prepared{version_id, version, java}` — does
  everything: manifest, version JSON, Java, client jar, libraries, natives, assets, loader install
  (Forge/NeoForge processors). Idempotent; second run takes ~1 s (sizes/hashes checked).
- Building blocks: `ensure_java`, `download_version_files`, `download_libraries`, `download_assets`, `extract_natives`, `resolve_loader_version`, `version_id(&inst)`.

### Progress (`cb_core::progress`)
- `ProgressFn = Arc<dyn Fn(Progress) + Send + Sync>`; `no_progress()`, `progress_channel() -> (ProgressFn, UnboundedReceiver<Progress>)`
- `Progress { stage, files_done, files_total, bytes_done, bytes_total, message? }` serializes to e.g.
  `{"stage":"assets","files_done":120,"files_total":4041,"bytes_done":123,"bytes_total":425726680}`.
  Stages: `metadata, java, client, libraries, natives, assets, loader, processors, done`.
  Counters are per stage and cover only files that actually need downloading. Byte updates are throttled (~10/s).

### Java (`cb_core::java`)
- `requirement(&VersionJson) -> (component, major)`, `install_runtime(paths, component, &progress) -> java exe`,
  `installed_runtime(paths, component)`, `java_major_version(path)`, `detect_system_javas()`.
- A custom Java per instance: `Instance.java = Some(path)`.

### Launch (`cb_core::launch`)
- `LaunchAuth { name, uuid, access_token, user_type ("msa"|"legacy"), xuid, client_id }`, `LaunchAuth::offline(name)` (vanilla offline UUID)
- `LaunchOptions { resolution, demo, quick_play_singleplayer, quick_play_multiplayer }`
- `build_command(paths, &inst, &prepared, &auth, &opts) -> LaunchCommand{java, args, cwd}` (pure; `redacted_args` hides the token)
- `launch(paths, &inst, &prepared, &auth, &opts, log: LogFn) -> GameProcess`
  - `LogFn = Arc<dyn Fn(LogLine) + Send + Sync>`, `LogLine { stream: "stdout"|"stderr", line }`
  - `GameProcess::pid()`, `kill_handle() -> KillHandle` (clone, `.kill()` from any task),
    `wait() -> ExitInfo { code, playtime_s, killed }` (adds playtime + last_played to instance.toml).
  - Logs are plain text (we do not pass Mojang's log4j XML config); `-Dlog4j2.formatMsgNoLookups=true` is always set.

### Time capsule (`cb_core::snapshot`)
- Captures `instance.toml`, `mods.lock.toml`, `minecraft/mods.lock.toml`, `minecraft/mods/`, `minecraft/config/` (no worlds).
- `create(paths, inst_id, label) -> SnapshotInfo{id, created, label, file_count, total_size}`
- `list(paths, inst_id)` (newest first), `load(paths, inst_id, snap_id) -> Snapshot`
- `restore(paths, inst_id, snap_id)` (exact state of the captured areas; playtime is kept)
- `diff(paths, inst_id, from, to: Option<&str>) -> Vec<DiffEntry{path, change: added|removed|changed, old_size, new_size}>` (`None` = current state)
- `delete(paths, inst_id, snap_id)`, `gc(paths, inst_id)`
- Calling `create` before mod changes is the caller's job (cb-mods / app).

### Pre-launch check (`cb_core::check`)
- `check(paths, &inst) -> Vec<Problem{kind, severity: error|warning|info, message}>`, `ready(&problems)`.
  `info` = `prepare` will fix it. Kinds: `not_prepared, java_missing, java_broken, java_wrong_version,
  client_jar_missing, libraries_missing, assets_missing, loader_version_unset, game_dir_missing, low_memory`.
  Mod incompatibilities are cb-mods' job.

## Notes / open points
- Forge/NeoForge: the client jar is hard-linked as `meta/versions/<vid>/<vid>.jar` because Forge's
  `-DignoreList` refers to `${version_name}.jar`.
- Quilt "stable" = no beta/alpha/pre/rc in the version string (the API has no stable flag); all loader lists are sorted with `util::compare_versions` (Quilt meta is unsorted).
- `KillHandle::kill` sends SIGKILL (hard stop).
- OS `version`/`versionRange` rule conditions are ignored (always match).
- Asset objects of existing files are checked by size only (sha1 on download); libraries/jars by sha1.
- Not done: legacy Forge installers, MultiMC/Prism instance import (only plain folders), lzma java downloads (raw only).
