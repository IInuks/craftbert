# craftbert

A personal Minecraft: Java Edition launcher for Linux, written in Rust (Tauri 2) with a
plain HTML/CSS/JS interface. It launches the **official** game.

- Instances with Vanilla, Fabric, Quilt, Forge and NeoForge (Java runtime downloaded from Mojang)
- Mods, resource packs, shaders and modpacks from Modrinth (CurseForge with your own API key),
  required dependencies installed automatically, updates, `.mrpack` import/export
- Microsoft account sign-in via the OAuth device code flow (your own Azure client id)
- Time capsule: automatic snapshots before every mod change, one-click restore
- Crash analyzer that names the suspected mod
- Customizable pegboard UI: movable panels, layouts, themes with a live editor, JS plugins

## Layout

| Path | Contents |
|---|---|
| `crates/cb-core` | data folders, instances, versions, downloads, Java, loaders, launch, snapshots |
| `crates/cb-mods` | Modrinth + CurseForge, dependency resolution, modpacks, crash analysis |
| `crates/cb-auth` | Microsoft → Xbox → Minecraft sign-in, accounts |
| `app/` | Tauri app wiring the crates to the UI |
| `ui/` | interface (no build step) |
| `docs/` | plan, API contract, notes |

## Build & run

Needs Rust and webkit2gtk-4.1.

```sh
cargo build --release -p craftbert
./scripts/craftbert.sh
```

`CRAFTBERT_DATA=<dir>` uses a different data folder (default `~/.local/share/craftbert`).
Sign-in needs `msa_client_id` (Settings → MSA client id); see `docs/auth-NOTES.md`.

Not affiliated with Mojang or Microsoft.
