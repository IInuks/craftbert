# cb-mods notes

Modrinth + CurseForge, unified search, dependency resolution, installation with
`mods.lock.toml`, updates, modpacks, building blocks (mod sets) and a crash analyzer.
cb-mods does **not** depend on cb-core: the app builds a `Target` from an `Instance`.

## Wiring (for the app / manager)

```rust
use cb_mods::*;
let mods = Mods::new(ModsConfig { curseforge_key: settings.curseforge_key.clone(), ..Default::default() });
let target = Target::new(paths.instance_dir(&inst.id), &inst.mc_version, loader_kind, inst.loader.version.clone());
// = game dir <instance>/minecraft, lock file <instance>/mods.lock.toml
// other layouts: Target::with_paths(game_dir, lock_path, mc, loader, loader_version)
```

`LoaderKind` = Vanilla | Fabric | Quilt | Forge | NeoForge (serde: lowercase, `neoforge`),
same names as cb-core's loader kind, so the mapping is 1:1.
Every function takes the target (or a path), nothing writes outside it. All types are
`Serialize`/`Deserialize` (for Tauri commands).
Before `apply`/updates the app should take a cb-core time-capsule snapshot (cb-mods does not).

## Public API

### Sources
- `ModsConfig { curseforge_key, user_agent, modrinth_base, curseforge_base }`, `ModsConfig::from_env()`
  (reads `CB_CURSEFORGE_KEY`). User-Agent `craftbert/0.1 (github.com/IInuks/craftbert)`.
- `Mods::new(cfg)`, `mods.curseforge_enabled()`, `mods.source(SourceId) -> &dyn ModSource`, `mods.sources()`.
- `trait ModSource { id, is_enabled, search, project, projects, versions, version, changelog, identify, latest }`
  implemented by `modrinth::Modrinth` (api.modrinth.com/v2) and `curseforge::CurseForge`
  (api.curseforge.com, game 432, classIds mods 6 / resourcepacks 12 / shaders 6552 / modpacks 4471 /
  datapacks 6945). Without a key CurseForge is disabled: `is_enabled() == false`, calls return
  `Error::SourceDisabled`, search just leaves it out.
- HTTP: max 8 concurrent requests, retries on connect errors/429/5xx with backoff, honours
  `Retry-After` / `X-Ratelimit-Reset`, slows down when `X-Ratelimit-Remaining < 5`.

### Search, details, versions
- `mods.search(&SearchQuery { query, filter: SearchFilter { mc_version, loader, kind, categories, sort }, offset, limit }) -> SearchPage { hits, total, max_source_total, offset, limit, errors }`
  (`max_source_total` = biggest total of one source: number of pages for the shared offset)
  - `Kind` = Mod | Resourcepack | Shader | Modpack | Datapack; `Sort` = Relevance | Downloads | Updated | New.
  - Paging: each source is asked for `offset..offset+limit` (limit ≤ 50, default 20); a page can
    hold up to 2×limit hits minus duplicates. `total` = sum of both totals.
  - `Hit { title, slug, author, description, icon_url, downloads, follows, categories, kind, sources: Vec<SourceRef>, updated, created, mc_versions }`.
    Duplicates (same slug or title **and** matching author, normalized) are merged:
    downloads/follows summed, `sources` holds both (Modrinth first).
  - A failing source does not fail the search; its message is in `errors`.
- `mods.project(source, id_or_slug) -> Project` (body markdown/HTML, gallery, links, license, author).
  `GalleryImage { url, full_url, title, description }`: Modrinth `url` is a compressed copy,
  `full_url` its `raw_url`; CurseForge `url` is already the full image (`full_url` None).
- `mods.versions(source, project_id, &VersionFilter { mc_version, loader, kind }) -> Vec<Version>` newest first;
  `target.filter(kind)` builds the right filter (loader only for mods/modpacks; Quilt also accepts Fabric).
- `mods.version(source, project_id, version_id)`, `mods.changelog(source, project_id, version_id)`.
- `pick_best(&versions, &filter)`: newest release, else beta, else alpha.

### Resolve and install
- `mods.resolve(&target, &[ResolveRequest::new(source, project_id_or_slug).with_version(id)]) -> InstallPlan`
  - `items: Vec<PlanItem { source, project_id, title, slug, kind, version, file, action: Install | Upgrade{from_version, from_filename}, required_by }>`
    (required dependencies recursively; pinned dependency versions are used if they fit the target)
  - `optional: Vec<OptionalDep>`: shown separately; to install, resolve again with them added as requests
  - `conflicts` (declared incompatibilities with installed or planned content, both directions),
    `missing` (no fitting version / project gone), `manual` (CurseForge files without
    third-party download permission: show `page_url`, user puts the file into `kind.folder()`),
    `already_installed`, `warnings`; `plan.is_clean()`.
  - A dependency counts as installed if the lock has it from any source (same slug/title).
- `mods.apply(&plan, &target, &progress) -> ApplyReport { installed, upgraded, removed }`:
  parallel downloads (6), sha512 (else sha1) verified, `.part` + rename, old file removed on
  upgrade, disabled state kept, lock updated atomically. `progress: &dyn Fn(Progress{done,total,current})`,
  `cb_mods::no_progress` for none.
- `set_enabled(&target, kind, filename, bool)` (`.disabled` suffix), `remove(&target, kind, filename) -> RemoveReport { removed, broken_dependents, orphans }`.
- Folders: mods/, resourcepacks/, shaderpacks/, datapacks/ (datapacks/ in the game dir is not
  read by vanilla: needs a global-datapack mod or copying into a world; open point for the UI).

### mods.lock.toml
```toml
version = 1
[[entry]]
source = "modrinth"          # modrinth | curseforge | local
project_id = "AANobbMI"
version_id = "c3YkZvne"      # CF: file id
version_number = "mc1.21.4-0.6.13-fabric"
title = "Sodium"
slug = "sodium"
filename = "sodium-fabric-0.6.13+mc1.21.4.jar"   # without .disabled
kind = "mod"
url = "https://cdn.modrinth.com/…"
enabled = true
set = "performance"          # optional, building block
required_by = ["…"]          # optional, empty = picked by the user
[entry.hashes]
sha1 = "…"
sha512 = "…"
[[entry.dependencies]]       # for pre-launch checks
project_id = "P7dR8mSH"
kind = "required"            # required | optional | incompatible
```
- `ModsLock::load/save/find/find_file/find_similar/upsert/remove_file`, `LockEntry::rel_path()`.
- `lock.problems(&game_dir) -> Vec<LockProblem>`: pre-launch check (missing/disabled required
  dependency, enabled incompatible pair, file missing on disk).

### Updates and unknown files
- `mods.check_updates(&target) -> Vec<Update { entry, new_version }>`: Modrinth in one call via
  `POST /version_files/update` (sha1, loader + game version), CurseForge via the project's files.
- `mods.plan_updates(&target, &updates) -> InstallPlan` (also pulls new required deps) → `apply`.
- `mods.scan_unknown(&target, adopt) -> Vec<Identified { filename, kind, enabled, hashes, version, title }>`:
  jars/zips in mods/, resourcepacks/, shaderpacks/ missing from the lock, identified via
  Modrinth `POST /version_files` (sha512) and CurseForge `POST /fingerprints/432`
  (`hash::cf_fingerprint` = murmur2 seed 1 over the file without bytes 9/10/13/32).
  `adopt = true` writes them into the lock (`local` when unknown).

### Modpacks
- `inspect_pack(path) -> PackInfo { format: Mrpack|CurseForge, name, version, summary, author, mc_version, loader, loader_version, file_count }`
  — read this first, create the instance with it.
- `mods.download_pack(&version, dir) -> PathBuf` for packs picked in the search.
- `mods.import_pack(path, &target, &ImportOptions { include_optional }, &progress) -> ImportReport { info, downloaded, overrides, manual, skipped }`:
  - mrpack: `modrinth.index.json` files (env.client unsupported → skipped, optional → per option,
    duplicate paths deduped, all downloads tried in order, hashes checked), then `overrides/`, then
    `client-overrides/`. Modrinth CDN urls become `modrinth` lock entries (titles fetched),
    other files `local`.
  - CurseForge zip: `manifest.json`, files resolved via `POST /v1/mods/files` + `/v1/mods`
    (classId → folder), files without download permission land in `manual`; overrides folder
    from the manifest. Needs a CurseForge key (`Error::SourceDisabled` otherwise).
  - Archive paths with `..`/absolute paths are rejected (`Error::UnsafePath`).
- `export_mrpack(&target, out, &ExportOptions { name, version, summary, include }) -> ExportReport { linked, embedded, warnings }`:
  enabled lock entries with an allowed download url (cdn.modrinth.com, github.com,
  raw.githubusercontent.com, gitlab.com) are linked, everything else is embedded under
  `overrides/` (CurseForge jars: check licences before sharing). `include` = extra paths
  relative to the game dir (e.g. `config`, `options.txt`).

### Building blocks (mod sets)
- `SetStore::open(dir)` → `<dir>/sets.toml`; `list/get/save/delete`.
- `ModSet { name, description, items: Vec<SetItem { source, project_id, title, slug, kind }> }`,
  `ModSet::from_lock(name, &lock)` (user-picked entries).
- `mods.plan_set(&target, &set) -> InstallPlan`: installs missing members (tagged `set = name`,
  dependencies are not tagged) and puts entries of this set that left the set into `plan.remove`.
  "Updates follow": after editing a set, for every instance with `sets_in_lock(&lock)` containing
  it, run `plan_set` + `apply`. Version updates of members go through `check_updates`.

### Crash analyzer
- `analyze(text, &ModIndex, &ModsLock) -> CrashAnalysis { suspects, summary, hints }`
- `analyze_instance(&target, include_crash_report)`: newest `crash-reports/*.txt` + `logs/latest.log`,
  jars of mods/ indexed, lock loaded.
- `ModIndex::scan(mods_dir)` reads fabric.mod.json / quilt.mod.json / (neoforge.)mods.toml
  (mod id, name, mixin configs incl. Forge `MixinConfigs`) and class packages per jar.
- `Suspect { mod_id, name, filename, entry: Option<LockEntry>, score, reasons: Vec<Reason { kind, detail }> }`,
  sorted by score. `entry` lets the UI offer "disable and restart" (`set_enabled`).
- Evidence (`ReasonKind`): MissingDependency, WrongVersion, Incompatible (Fabric resolution
  errors, Forge/NeoForge "Mod ID: … Requested by …", FML "Mod x requires y"), MixinFailed
  ("Mixin apply for mod x failed", mixin config names), NamedByLoader (Forge "Suspected Mods",
  "-- MOD x --" failure sections, Fabric "Replace mod"), StackFrame (mixin handler names
  `handler$xxx000$modid$…`, `TRANSFORMER/modid@ver/` frames, jar names in frames, packages
  mapped via the index / lock slugs / package guess), MixinConflict ("merged by <class>").
  Forge's `{re:mixin,pl:mixin:APP:…}` trailers are ignored (they list every applied mixin).
  Hints: missing class, out of memory, missing dependency names.
- Fixtures: `crates/cb-mods/tests/fixtures/crash/*` are real logs/crash reports from public
  GitHub issues (source url in the first line).

## Tests

- `cargo test -p cb-mods`: unit tests (parsing fixtures, merge, murmur2 against the C reference,
  lock, modpack import/export/zip-slip, sets, crash analyzer on 11 real crash logs).
- `CB_NET_TESTS=1 cargo test -p cb-mods --test net`: real Modrinth API — search "sodium" 1.21.4
  fabric + paging + all kinds, project/versions/changelog, resolve Mod Menu (pulls Fabric API) →
  install into a tempdir → re-resolve is a no-op → disable/enable → remove reports broken
  dependents → unknown-jar identification, old Sodium → check_updates → upgrade, import of the
  public "Additive" mrpack (46 files) + export, mod set applied to two instances and following a
  set change. CurseForge test additionally needs `CB_CURSEFORGE_KEY` (skipped otherwise).
- `cargo run -p cb-mods --example search -- sodium 1.21.4 fabric [mod|resourcepack|shader|modpack|datapack]`

## Open points

- CurseForge code is written against the documented API but **untested live** (no key here);
  fixtures for it are hand-written from the documented schema. CF "relevance" sort uses
  popularity (CF has no relevance sort field). CF categories are matched by name/slug.
- Duplicate detection is by slug/title + author only; file-hash matching across sources is not done.
- Updates re-resolve dependencies but do not remove dependencies the new version dropped.
- Cross-source dependencies (CF dep vs Modrinth install) are matched by slug/title only.
- Datapacks go to `<game_dir>/datapacks`; per-world installation is up to the UI.
- `Cargo.lock` is not committed from this branch (the manager generates it on merge).
