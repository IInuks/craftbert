# craftbert UI: design and frontend notes

Owner: ui agent. Frontend lives in `ui/` (plain HTML/CSS/JS ES modules, no build step).
Backend contract: `docs/API.md`. Everything the UI needs from Rust goes through `ui/js/api.js`.

Run it in a browser without Tauri:

```
cd ui && python3 -m http.server 8765    # then open http://localhost:8765
```

`api.js` notices that `window.__TAURI__` is missing and uses `ui/js/mock.js`.

---

## 1. Design process (frontend-design skill)

### Subject, audience, job

- **Subject:** a launcher for the official Minecraft Java game: instances, mods from two
  sources, accounts, logs. It is a *tool shed* for the game, not the game.
- **Audience:** one person who tinkers: many instances, many mods, a tiling window
  manager, keyboard first, wants to rearrange and repaint everything.
- **Primary job:** get the right instance running with the right mods, and fix it fast when
  it crashes. Everything else (layout, themes, plugins) serves that job.

### Pass 1: first plan

- Metaphor from PLAN: pegboard, panels hang on pegs, drawer for panels not in use.
- Color: dark board `#1c1f22`, panels `#262a2e`, text `#e6e6e6`, accent `#f2b900`.
- Type: Inter for everything, JetBrains Mono for logs.
- Layout: top bar with tabs (Spielen / Mods / Konten), board below, dot grid background,
  drawer as a sidebar on the right.
- Principles: clean, modern, customizable.

### Review of pass 1 against the brief (what was generic, what changed)

| Pass 1 | Problem | Revision |
|---|---|---|
| Dark board with one bright accent | Exactly AI default #2 and "generic dark launcher" from PLAN | Default theme is a **hardboard pegboard** in its real material color (brown fibre board), panels are pale enamel plates. Dark only appears where it means something: the log screen. |
| Dot grid background | Reads as Figma/Miro canvas, not as a pegboard | Holes are real holes: 25 % of peg spacing (¼" hole at 1" spacing), shaded inside, the board has fibre texture, and every panel shows its two **hooks** sitting in holes. While dragging, the holes under the target light up. |
| Drawer as sidebar | Generic, and it hides where a panel belonged | **Shadow board** (Schattenbrett, the 5S workshop practice): a panel you take down leaves its painted outline with its icon on the board. Click the outline (or Enter) and it hangs back up exactly there. The drawer still exists for everything else (plugin panels, panels without a shadow). |
| Tabs in a top bar | Tabs fight the "everything is on the board" idea | No navigation at all. The top strip only names the board (layout switch), opens the palette, the drawer and the paint shop. Everything else is a panel or a command (Ctrl+K). |
| Identical rounded cards with one soft shadow | SaaS-card kit, AI default #4 | Panels are hung plates with a hard directional shadow (light from top left, offset grows with "distance from the wall"), radius from the theme. Every panel type has its own **label tape color** (workshop color coding); the same color marks its outline on the shadow board and its entry in the drawer, so color is information. |
| Inter + JetBrains Mono | The fonts any project gets | Default theme: **Archivo**, one variable family, the width axis is the type treatment: panel titles run expanded (wdth 125) on label tape, body text normal width, numbers condensed. Logs: **Martian Mono**. Each theme has its own type (see themes). |
| "Clean, modern, customizable" | Says nothing | Principles below. |
| Uppercase tracked labels, `A · B · C` meta strings | Template chrome #5 | Titles in sentence case; meta info is laid out in small definition rows, not dot-joined strings. |

### Pass 2: final plan

**Color (theme "Werkstatt", the default)**

| Name | Hex | Role |
|---|---|---|
| Hartfaser | `#8a6a48` | the board (hardboard brown) |
| Lochschatten | `#2b1e12` | inside of holes, hard shadows |
| Emaille | `#e9ecea` | panel plates (cool white enamel, not cream) |
| Graphit | `#22303a` | ink, blue-grey graphite, not a tinted black |
| Signalgelb | `#f4b400` | the only loud color: the start button and focus ring |
| Bandrot / Bandblau / … | `#c0392b`, `#1f5fa8`, `#2e7d4f`, `#e0812a`, `#5b4a9c`, `#1f1f1f` | label tapes, one per panel type |

**Type**

- Werkstatt: Archivo (variable, wdth 62–125, wght 100–900). Titles wdth 125 wght 700 on tape,
  body wdth 100 wght 400 at 14 px / 1.45, numbers wdth 80 with tabular figures.
- Logs in every theme: Martian Mono 12.5 px.
- Scale (modular 1.2): 12 / 14 / 16.8 / 20 / 24 / 29. Line length in text panels ≤ 70 ch.
- All text left aligned. Numbers right aligned in tables.

**Layout**

```
┌ craftbert  [Brett: Alltag ▾]          [Strg+K  Befehl oder Suche…]      [Lack] [Schublade 2] ┐
│ ∘   ∘   ∘   ∘   ∘   ∘   ∘   ∘   ∘   ∘   ∘   ∘   ∘   ∘   ∘   ∘   ∘   ∘   ∘   ∘   ∘   ∘   ∘ │
│   ●─────────────────●   ●───────────────────────────────●   ●───────────────●             │
│   │▇Instanzen        │   │▇Instanz: Fabric-Basis          │   │▇Konto          │             │
│   │ ▣ Fabric-Basis ▶ │   │ Mods  Zeitkapsel  Einstellungen │   │ Steve (aktiv)  │             │
│   │ ▣ Vanilla 1.21   │   │ [x] Sodium 0.6  ⬆               │   └────────────────┘             │
│   │ ▣ ATM-Ableger    │   │ [ ] Iris  …                     │   ╭┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄╮             │
│   └──────────────────┘   └─────────────────────────────────┘   ┆  ☰ Neuigkeiten ┆ ← shadow   │
│   ●──────────────────────────────────●   ●─────────────────●   ╰┄┄┄┄┄┄┄┄┄┄┄┄┄┄┄╯             │
│   │▇Konsole   [Fabric-Basis ▾] Filter │   │▇Downloads         │                               │
│   │ ██ dark screen with log lines ██  │   │ ▬▬▬▬▬▬▬▭▭ 72 %    │                               │
└──────────────────────────────────────────────────────────────────────────────────────────────┘
       ▲ drawer slides up from the bottom edge when opened (panels not on the board)
```

Small windows (tiling WM): below 46 pegs of width the board switches to **Stapel** mode: one
column, panels in reading order (top to bottom, left to right), full width, hooks stay.
Moving with the keyboard then reorders.

**Principles**

1. *The board is the app.* No sidebar, no tabs. A panel or a command does everything.
2. *Things have a place.* Taken down panels leave their shadow; hanging back up puts them where
   they were. Layout = the board you set up, saved as JSON.
3. *Material, not decoration.* The only ornaments are holes, hooks, tape and the hard shadow.
   They all do a job (grid, attachment, identity, depth while dragging).
4. *One loud thing.* The start button. Nothing else uses the signal color except focus.
5. *Keyboard first.* Ctrl+K reaches every action; every panel can be moved, resized and taken
   down with the keyboard; focus is always visible (signal-colored ring).
6. *Themes change character, not just paint.* A theme may change material, peg shape, tape
   style, type, corner radius, tilt, blur and motion.

### Bundled themes (each one a different material)

| Theme | Board | Pegs | Panels | Title style | Type | Character |
|---|---|---|---|---|---|---|
| **Werkstatt** | hardboard brown, fibre noise | round holes, 28 px | enamel plates, hard shadow, radius 4 | embossed label tape | Archivo | the default workshop |
| **Lochblech** | galvanized perforated steel, light | square punch holes, 22 px (dense) | dark powder-coated plates, radius 0, no tilt | stencil-like plain title, tape becomes a colored bar | Martian Mono everywhere | dense, technical, for small windows |
| **Kork** | cork board | push pins instead of hooks, 32 px | paper notes, slightly tilted (±0.6°), soft shadow, radius 2 | handwritten title | Patrick Hand + Literata | homely, notes on a wall |
| **Blaupause** | blueprint blue with drafting grid | crosshair marks instead of holes, 26 px | tracing paper: translucent with backdrop blur, outlined, no fill | technical lettering with dimension ticks | Overpass | drawing office, motion "ruhig" |

Each theme is a token JSON (`ui/themes/*.json`), see section 4.

### Self-critique log

See section 8 (filled in after screenshots).

---
## 2. Frontend architecture

```
ui/
  index.html            strip, board, drawer, toasts, live regions
  css/base.css          everything visual; only theme custom properties vary
  fonts/                woff2 (OFL, licences next to them)
  themes/               bundled theme JSON + index.json
  plugins/              example plugins (in the real app they live in $DATA/plugins)
  js/
    api.js              ONLY backend door: Tauri invoke/listen or mock
    mock.js             in-memory implementation of docs/API.md (+ localStorage for UI data)
    strings.js          every German string
    store.js            tiny reactive store + UI bus, wires backend events
    theme.js            tokens -> CSS custom properties, generated peg/texture SVG, look switching
    board.js            pegboard: geometry, drag/resize/keyboard, shadows, drawer, layouts
    layouts.js          built-in layouts + import validation
    registry.js         panel + command registries (built-ins and plugins)
    palette.js          Ctrl+K fuzzy command palette
    plugins.js          plugin loader, permission-gated API, hooks
    actions.js          start/stop flow: pre-launch check -> beforeLaunch hooks -> launch; crash handling
    dialogs.js          new instance / modpack import, Ableger, settings, keyboard help
    ui.js               dialogs (<dialog>), toasts, confirm/prompt, announcer
    util.js             h() DOM helper, formatting (de-DE), fuzzy match, mini TOML parser
    icons.js            16px line icons + instance sigils (symmetric 5x5 pixel marks)
    panels/             instances, detail (mods/time capsule/settings), browser, misc
                        (downloads, console, account, news, stats), paint (theme editor)
```

No framework, no build: ES modules straight from disk. Panels render with `h()` and re-render
their own body on store changes; inputs that the user types into are kept outside re-rendered
regions.

### Demo / screenshot hash

`index.html#theme=kork&layout=basteln&select=atm-ableger&demo=crash` — `demo` is one of
`palette` (with `q=`), `drawer`, `create`, `settings`, `crash`, `start` (with `id=`), `paint`,
`browser` (with `q=`), `login`, `keys`. Only used for screenshots and manual testing.

## 3. The pegboard

- Geometry is in **peg units**. A panel `{type, x, y, w, h}` covers columns `x … x+w-1`;
  its plate's top edge runs through the hole centres of row `y`, two hooks sit in the holes
  of columns `x+1` and `x+w-2`. Pixel size = units × the theme's `peg.spacing`, so a dense
  theme (Lochblech, 22 px) shows more, a loose one (Kork, 32 px) less.
- **Narrow windows:** if the layout is wider than the window, positions and widths are scaled
  down proportionally (display only), then overlaps pushed down. Below 760 px the board turns into
  **Stapel** mode: one column in reading order; arrow keys on a panel head reorder.
- **Drag:** grab the head (title tape). The holes under the landing spot light up in the
  signal color. On drop, every panel the moved one now covers goes to the *nearest free spot*
  (peg distance), not blindly downwards. Resize with the corner grip.
- **Keyboard:** focus a panel head (Tab or Alt+1…9). Arrows move one peg, Shift+arrows resize,
  Delete takes it down, Enter jumps into the content, Esc inside a panel returns to its head.
  Every move is announced through an `aria-live` region.
- **Shadow board:** taking a panel down leaves its dashed outline in its tape color with the
  panel icon. Click/Enter on the outline hangs it back exactly there. An outline disappears when
  another panel is dropped over it, or with its small ×.
- **Drawer** (Strg+J): all panels not on the board, including plugin panels. Click → hangs on
  the shadow if there is one, else on the first free spot.

### Layouts

Stored by the backend as `layouts/<id>.json`:

```json
{ "format": "craftbert-layout/1", "id": "alltag", "name": "Alltag",
  "panels":  [{ "type": "instances", "x": 1, "y": 1, "w": 15, "h": 17 }, …],
  "shadows": [{ "type": "stats", "x": 38, "y": 18, "w": 15, "h": 12 }] }
```

Built-ins: **Alltag**, **Mod-Basteln**, **Kompakt**. Switch in the strip or the palette;
save as / rename / delete / export / import / reset via the palette ("Brett …"). Dropping a
layout JSON on the window imports it. Plugin panels are referenced as `plugin:<id>/<panel>`
and appear once the plugin is loaded.

## 4. Theme tokens

```jsonc
{
  "id": "werkstatt", "name": "Werkstatt", "author": "…", "description": "…",
  "colors": {                       // all hex
    "board", "boardInk", "hole", "plate", "plateAlt", "ink", "inkSoft", "line",
    "accent", "accentInk", "focus", "danger", "ok", "warn", "screen", "screenInk", "hook"
  },
  "tapes": ["#c0392b", …],          // 9 label-tape colors, panel types index into it
  "fonts": { "ui": "Archivo", "title": "Archivo", "mono": "Martian Mono",
             "size": 14, "titleWidth": 125, "titleWeight": 700 },
  "shape": { "radius": 4, "controlRadius": 3 },
  "peg":   { "spacing": 28, "hole": 0.25, "style": "round|square|cross|none" },
  "hook":  "peg|pin|bolt|tick",
  "title": "tape|bar|hand|drafting",
  "board": { "texture": "fibre|steel|cork|blueprint|none", "image": "url or data:", "imageOpacity": 0.5 },
  "shadow": "hard|soft|none",
  "blur": 0,                        // px backdrop blur behind plates
  "plateOpacity": 1,                // < 1 together with blur = tracing paper
  "tilt": 0,                        // degrees, each panel tilts by a stable factor in -1…1
  "motion": "full|calm|none",       // the user's setting "none"/system reduced motion wins
  "css": "/* extra CSS loaded after the theme */"
}
```

Fonts available offline: Archivo (wdth 62–125), Martian Mono (wdth 75–112.5), Patrick Hand,
Literata, Overpass, plus `system-ui`, `serif`, `monospace`.

- **Lackierer** (paint shop panel): pick a theme, change any token, the whole app is the live
  preview (plus a sample plate inside the panel). "Als neues Theme speichern" stores a user theme
  (`theme_save`), user themes can be saved in place, deleted, exported and imported as JSON.
- **Per-instance look:** an instance's `look` (theme id, set in its settings tab) takes over while
  that instance is selected (cross-fade when motion is allowed: a veil in the old board color
  fades in, the theme swaps underneath, the veil fades out; no View Transitions, see
  docs/app-NOTES.md "Theme switch froze the window"). The global
  setting "Instanzen dürfen ihr eigenes Aussehen mitbringen" turns this off.

## 5. Plugins

```
plugins/<id>/plugin.toml
plugins/<id>/plugin.js        ES module, exports activate(cb) (or default)
```

```toml
id = "lagerfeuer"
name = "Lagerfeuer"
version = "0.1.0"
author = "…"
description = "…"
entry = "plugin.js"
api = "1"
permissions = ["ui.panel", "ui.command", "ui.theme", "instances.read", "hooks.launch"]
```

The object passed to `activate(cb)`:

| Member | Permission | What it does |
|---|---|---|
| `cb.registerPanel({ id, title, icon?, tape?, size?, min?, hint?, mount(body, ctx) → cleanup? })` | `ui.panel` | new panel type `plugin:<id>/<panelId>`, shows up in the drawer and palette |
| `cb.showPanel(id)` | `ui.panel` | hang it up and focus it |
| `cb.registerCommand({ id, title, keywords?, icon?, run })` | `ui.command` | palette entry |
| `cb.registerTheme(tokens)` | `ui.theme` | theme id becomes `<pluginId>.<id>` |
| `cb.on('beforeLaunch', fn({instance}))` | `hooks.launch` | return `{cancel: true, reason}` or `false` to stop the start; 3 s timeout |
| `cb.on('afterExit', fn({instance, crashed, session_s}))` | `hooks.launch` | |
| `cb.on('modInstalled', fn({instance_id, mods}))` | `hooks.mods` | |
| `cb.instances.list() / selected() / subscribe(fn)` | `instances.read` | read-only copies |
| `cb.launch(id)` | `instances.launch` | same flow as the start button (incl. checks and hooks) |
| `cb.notify(text, kind?)` | `ui.notify` | toast, prefixed with the plugin name |
| `cb.openUrl(url)` | `shell.open` | system browser |
| `cb.storage.get(key?) / set(key, value)` | always | plugin's own JSON storage |
| `cb.ui.h / icon / sigil` | always | DOM helpers so panels match the theme |
| `cb.id`, `cb.manifest`, `cb.version` | always | |

A call without the permission throws and shows a toast naming the missing permission.
**Honest limit:** permissions gate the API object, but a plugin runs in the same webview and
could reach `window` directly. This is a capability system for well-behaved plugins, not a
sandbox. Settings list every plugin with its permissions in plain German and a switch to disable
it. A real sandbox (iframe + postMessage per plugin) is possible later without changing the API.

Examples: `ui/plugins/lagerfeuer` (panel with a pixel campfire that burns while an instance
runs, a command, a theme "Glut") and `ui/plugins/startcheck` (beforeLaunch memory check that can
cancel, afterExit session log in plugin storage, modInstalled notice, a command).

## 6. Keyboard map

| Keys | Action |
|---|---|
| Strg+K | command palette (instances, panels, layouts, themes, accounts, actions, mod search with the typed text) |
| Strg+Eingabe | start the selected instance |
| Strg+J | drawer |
| Strg+N | new instance |
| Strg+, | settings |
| F1 | keyboard help |
| Alt+1…9 | focus the n-th panel (reading order) |
| on a panel head: arrows / Shift+arrows / Entf / Eingabe | move / resize / take down / enter |
| in the instance list: ↑↓, Eingabe select, Strg+Eingabe start | |
| tabs: ←→ | |

## 7. Accessibility and motion

- Visible focus everywhere (3 px ring in the theme's focus color).
- `prefers-reduced-motion` or the setting "Keine Animationen" sets `data-motion="none"`: no
  transitions, no view transitions, the campfire shows a still frame.
- Dialogs are native `<dialog>` (focus trap, Esc). The palette is a combobox with
  `aria-activedescendant`. Board moves and theme/layout switches are announced.
- Status never by color alone: crash/running/not loaded have icons and words; source badges
  differ in shape (Modrinth round, CurseForge square, unknown dashed).
- Stats bars have a table toggle and tooltips.

## 7b. Mod browser (Mod-Suche)

- Empty search field = browse: popular content for the chosen instance's version/loader
  (sort "Relevanz" is turned into "Downloads" without a query). Paging bar (‹ Zurück · Seite n
  von m · Weiter ›) sticks to the panel's bottom edge; 20 hits per page; buttons keep focus.
- One click installs: `mods_resolve` → `mods_apply` with no dialog. The row button shows the state
  (Prüfe … → n % → Installiert) from the job, the downloads panel shows the job, a toast confirms
  ("Mod Menu installiert (+ Text Placeholder API, Fabric API)"). Only real problems (conflict,
  missing required dependency, manual CurseForge download, failed job) show an error toast.
  Rows of projects already in the target instance show a disabled "Installiert".
- Icons: `icon_url` lazy-loaded (`loading=lazy`, `referrerpolicy=no-referrer`) on top of the
  coloured letter plate, which stays as fallback when there is no icon or it fails.
- Title/icon opens the detail dialog (`mods_project`): gallery (stage + thumbnail strip, ←/→ in
  the strip, Modrinth's original upload swapped in once loaded), license, loaders, version range,
  links, description as plain text (never rendered as HTML), install button with the same state.
- `scripts/e2e-mods.js` drives all of this in the real app (see docs/app-NOTES.md).

## 8. Self-critique (from screenshots)

How it was checked: headless Chromium from the Debian stratum (`strat debian chromium`)
driven over the DevTools protocol by a small stdlib-only Python script (navigate, keys, mouse
drag, eval, screenshot). Plain `--screenshot --virtual-time-budget` hung for the Lochblech theme
(virtual time never settled with that font), so the CDP driver with real time was used.
Screenshots covered: all 4 bundled themes + the plugin theme, all 3 layouts, palette, drawer,
drag in progress (lit holes), take-down/shadow/hang-back, keyboard move + resize, launch with
download progress and live log, crash with analyzer hint, device-code login, install plan,
time-capsule diff, theme editing live, settings, new instance dialog, 1100 / 700 / 420 px widths.

Found and fixed:

- `h()` set custom properties with `Object.assign(style)`, which silently ignores `--x`: no tape
  colors, shadows at 0/0. Now uses `setProperty`.
- `Element.append(array)` printed `[object HTMLOptionElement]`: selects were empty.
- Theme switch through View Transitions never ran while nothing renders (fell back after 300 ms).
  Later replaced by an own veil cross-fade: View Transitions crash WebKitGTK (docs/app-NOTES.md).
- Dropping a panel pushed everything it covered straight down, out of view. Now covered panels go
  to the nearest free spot.
- The scrollbar appearing/disappearing re-triggered layout scaling: only width changes re-render,
  `scrollbar-gutter: stable`.
- Six yellow start buttons in the instance list broke "one loud thing": only the selected row's
  button is signal yellow, the rest are outlined.
- Fuzzy matching ranked scattered hits ("s…od" in "Mod-Basteln") above real substrings.
- Settings fields stretched to the row height; mod filter collapsed to 3 characters in narrow
  panels; account buttons overlapped names in narrow panels (container query).
- Shadows were not scaled with the layout on medium widths and stuck out of the window.
- Removed one accessory (Chanel rule): the word "Bereit" on every ready instance. Only states
  that need attention (läuft, abgestürzt, noch nicht geladen, wird vorbereitet) are written out.

Notes for future passes:

- The tape title (Archivo at wdth 125 on embossed tape) is the memorable element; keep the rest
  quiet. Kork and Blaupause prove that the structure survives a complete change of material.
- Layout units × peg spacing means dense themes (Lochblech) leave empty board on wide screens.
  A "Brett füllen" command (stretch layout to the window) would help.
- Drag & drop of panels is pointer-only on purpose; the keyboard path is the arrow keys.

## 9. Open points

- Real backend: everything goes through `api.js`; the Tauri side must implement docs/API.md.
  Plugin loading in Tauri needs an asset/custom protocol for `plugins/**` (see API.md).
- Plugins are not sandboxed (see section 5).
- Instance icons: sigils only; custom icon upload is in the data model (`icon`) but has no UI yet.
- Building blocks (sets) can be applied but not yet created/edited in the UI (`sets_save` exists).
- Mod search has no paging UI yet (filter carries `offset`/`limit`).
- Language switch is a disabled placeholder; all strings are already in `strings.js`.
- The mock persists only UI data (themes, layouts, settings, accounts) in localStorage;
  instances/mods reset on reload.
