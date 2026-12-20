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
