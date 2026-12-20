// Theme tokens -> CSS custom properties + generated board textures.
import { api } from './api.js';
import { store, bus } from './store.js';
import { prefersReducedMotion } from './util.js';

export const FONTS = ['Archivo', 'Martian Mono', 'Patrick Hand', 'Literata', 'Overpass', 'system-ui', 'serif', 'monospace'];
export const PEG_STYLES = ['round', 'square', 'cross', 'none'];
export const HOOKS = ['peg', 'pin', 'bolt', 'tick'];
export const TITLES = ['tape', 'bar', 'hand', 'drafting'];
export const TEXTURES = ['fibre', 'steel', 'cork', 'blueprint', 'none'];
export const SHADOWS = ['hard', 'soft', 'none'];
export const MOTIONS = ['full', 'calm', 'none'];

const bundled = new Map();   // id -> theme
const user = new Map();
const plugin = new Map();
let globalId = 'werkstatt';
let current = null;
let draft = null;            // theme being edited in the paint shop (applied live)

export async function loadThemes() {
  const ids = await (await fetch('themes/index.json')).json();
  await Promise.all(ids.map(async (id) => {
    const t = await (await fetch(`themes/${id}.json`)).json();
    bundled.set(t.id, { ...t, bundled: true });
  }));
  for (const t of await api.themesList().catch(() => [])) user.set(t.id, t);
  const ui = await api.uiStateGet().catch(() => ({}));
  if (ui.theme && getTheme(ui.theme)) globalId = ui.theme;
  store.sub('selectedId', () => applyEffective());
  store.sub('settings', () => applyEffective());
  // the selected instance's look can change (settings tab) without a new selection
  store.sub('instances', () => applyEffective());
  matchMedia('(prefers-reduced-motion: reduce)').addEventListener('change', () => current && apply(current));
}

export function allThemes() { return [...bundled.values(), ...user.values(), ...plugin.values()]; }
export function getTheme(id) { return user.get(id) || bundled.get(id) || plugin.get(id) || null; }
export function globalThemeId() { return globalId; }
export function currentTheme() { return current; }

export function registerPluginTheme(t, pluginId) {
  plugin.set(t.id, { ...normalize(t), plugin: pluginId });
  bus.emit('themes_changed');
}

export async function setGlobalTheme(id) {
  if (!getTheme(id)) return;
  globalId = id;
  draft = null;
  await api.uiStateSet({ theme: id }).catch(() => {});
  applyEffective(true);
  bus.emit('themes_changed');
}

export async function saveUserTheme(t) {
  const theme = normalize({ ...t, bundled: undefined, plugin: undefined });
  await api.themeSave(theme);
  user.set(theme.id, theme);
  bus.emit('themes_changed');
  return theme;
}

export async function deleteUserTheme(id) {
  await api.themeDelete(id);
  user.delete(id);
  if (globalId === id) await setGlobalTheme('werkstatt');
  bus.emit('themes_changed');
}

export function setDraft(t) { draft = t; cancelFade(); apply(t); }
export function clearDraft() { draft = null; applyEffective(); }

/** Which theme is in effect: draft > instance look > global. */
export function effectiveTheme() {
  if (draft) return draft;
  const s = store.get('settings');
  const inst = store.selected();
  if (s?.instance_looks !== false && inst?.look && getTheme(inst.look)) return getTheme(inst.look);
  return getTheme(globalId) || bundled.get('werkstatt');
}

export function applyEffective(force) {
  const t = effectiveTheme();
  if (!force && current && current.id === t.id && !draft) return;
  const motion = motionLevel(t);
  if (current && current.id !== t.id && motion !== 'none') crossFade(t, motion);
  else { cancelFade(); apply(t); }
}

// Cross-fade between themes. NOT document.startViewTransition: in WebKitGTK 2.54 with
// WEBKIT_DISABLE_DMABUF_RENDERER=1 (set by scripts/craftbert.sh for NVIDIA) a view transition
// kills the WebKitWebProcess, the window stays frozen (docs/app-NOTES.md). Instead a veil in
// the old board color fades in, the theme is swapped underneath, the veil fades out. Only
// opacity of one fixed element is animated, so it is cheap in every renderer; a newer switch
// during a fade simply retargets it (latest theme wins).
let fade = null;   // { veil, timer, target }

function cancelFade() {
  if (!fade) return;
  clearTimeout(fade.timer);
  fade.veil.remove();
  fade = null;
}

function crossFade(t, motion) {
  const outMs = motion === 'calm' ? 160 : 110;
  const inMs = motion === 'calm' ? 260 : 180;
  if (fade) {
    // already fading: just change the target; if the swap already happened, swap again now
    fade.target = t;
    if (fade.swapped) apply(t);
    return;
  }
  const veil = document.createElement('div');
  veil.className = 'theme-veil';
  veil.setAttribute('aria-hidden', 'true');
  veil.style.background = current?.colors?.board || '#000';
  veil.style.transition = `opacity ${outMs}ms ease-out`;
  document.body.append(veil);
  fade = { veil, target: t, swapped: false, timer: 0 };
  const f = fade;
  void veil.offsetWidth;   // commit opacity 0 before the transition starts
  veil.style.opacity = '1';
  f.timer = setTimeout(() => {
    f.swapped = true;
    apply(f.target);
    veil.style.transition = `opacity ${inMs}ms ease-in`;
    veil.style.opacity = '0';
    f.timer = setTimeout(() => { if (fade === f) cancelFade(); }, inMs + 30);
  }, outMs + 20);
}

export function motionLevel(t = current) {
  const s = store.get('settings')?.motion || 'system';
  if (s === 'none' || (s === 'system' && prefersReducedMotion())) return 'none';
  return t?.motion || 'full';
}

export function normalize(t) {
  const base = bundled.get('werkstatt') || {};
  return {
    ...base, ...t,
    colors: { ...base.colors, ...t.colors },
    fonts: { ...base.fonts, ...t.fonts },
    shape: { ...base.shape, ...t.shape },
    peg: { ...base.peg, ...t.peg },
    board: { ...base.board, ...t.board },
    tapes: t.tapes?.length ? t.tapes : base.tapes,
  };
}

const fam = (f) => (['system-ui', 'serif', 'monospace', 'sans-serif'].includes(f) ? f : `"${f}"`);

export function apply(t) {
  t = normalize(t);
  current = t;
  const r = document.documentElement;
  const c = t.colors;
  const set = (k, v) => r.style.setProperty(k, v);
  for (const [k, v] of Object.entries(c)) set('--c-' + k.replace(/[A-Z]/g, (m) => '-' + m.toLowerCase()), v);
  t.tapes.forEach((v, i) => set(`--tape-${i}`, v));
  set('--f-ui', `${fam(t.fonts.ui)}, system-ui, sans-serif`);
  set('--f-title', `${fam(t.fonts.title)}, ${fam(t.fonts.ui)}, system-ui, sans-serif`);
  set('--f-mono', `${fam(t.fonts.mono)}, ui-monospace, monospace`);
  set('--fs', t.fonts.size + 'px');
  set('--title-wdth', t.fonts.titleWidth ?? 100);
  set('--title-wght', t.fonts.titleWeight ?? 700);
  set('--r', t.shape.radius + 'px');
  set('--r-ctl', t.shape.controlRadius + 'px');
  set('--peg', t.peg.spacing + 'px');
  set('--blur', (t.blur || 0) + 'px');
  set('--plate-alpha', Math.round((t.plateOpacity ?? 1) * 100) + '%');
  set('--tilt', (t.tilt || 0) + 'deg');
  set('--peg-tile', `url("${pegTile(t, c.hole)}")`);
  set('--peg-tile-lit', `url("${pegTile(t, c.accent, true)}")`);
  set('--texture', textureLayer(t));
  set('--board-image', t.board.image ? `url("${cssEsc(t.board.image)}")` : 'none');
  set('--board-image-opacity', t.board.imageOpacity ?? 0.5);
  r.dataset.title = t.title;
  r.dataset.hook = t.hook;
  r.dataset.shadow = t.shadow;
  r.dataset.texture = t.board.texture;
  r.dataset.motion = motionLevel(t);
  r.dataset.theme = t.id;
  let extra = document.getElementById('theme-extra-css');
  if (!extra) { extra = document.createElement('style'); extra.id = 'theme-extra-css'; document.head.append(extra); }
  extra.textContent = t.css || '';
  const meta = document.querySelector('meta[name="theme-color"]');
  if (meta) meta.content = c.board;
  bus.emit('theme_applied', t);
}

const cssEsc = (s) => String(s).replace(/["\\\n]/g, '');
const svgUrl = (svg) => 'data:image/svg+xml,' + encodeURIComponent(svg.replace(/\s+/g, ' '));

/** One peg cell as an SVG tile: the hole and its lit edge. */
export function pegTile(t, color, lit = false) {
  const s = t.peg.spacing;
  const c = s / 2;
  const d = Math.max(2, s * (t.peg.hole || 0.25));
  const rr = d / 2;
  let body = '';
  switch (t.peg.style) {
    case 'round':
      body = lit
        ? `<circle cx="${c}" cy="${c}" r="${rr + 1}" fill="${color}"/>`
        : `<circle cx="${c}" cy="${c}" r="${rr}" fill="${color}"/><path d="M${c - rr * 0.7} ${c + rr * 0.7} A${rr} ${rr} 0 0 0 ${c + rr * 0.7} ${c - rr * 0.7}" stroke="#fff" stroke-opacity=".22" stroke-width="1" fill="none"/>`;
      break;
    case 'square':
      body = `<rect x="${c - rr}" y="${c - rr}" width="${d}" height="${d}" fill="${color}"/>` +
        (lit ? '' : `<path d="M${c - rr} ${c + rr}h${d}v-${d}" stroke="#fff" stroke-opacity=".35" stroke-width="1" fill="none"/>`);
      break;
    case 'cross':
      body = `<path d="M${c - rr} ${c}h${d}M${c} ${c - rr}v${d}" stroke="${lit ? color : t.colors.boardInk}" stroke-opacity="${lit ? 1 : 0.45}" stroke-width="${lit ? 2 : 1}"/>`;
      break;
    default:
      body = lit ? `<circle cx="${c}" cy="${c}" r="3" fill="${color}"/>` : '';
  }
  return svgUrl(`<svg xmlns="http://www.w3.org/2000/svg" width="${s}" height="${s}">${body}</svg>`);
}

function textureLayer(t) {
  const ink = t.colors.boardInk;
  switch (t.board.texture) {
    case 'fibre':
      return `url("${svgUrl(`<svg xmlns="http://www.w3.org/2000/svg" width="240" height="240"><filter id="n"><feTurbulence type="fractalNoise" baseFrequency=".9 .35" numOctaves="3" seed="4"/><feColorMatrix values="0 0 0 0 0  0 0 0 0 0  0 0 0 0 0  0 0 0 .22 0"/></filter><rect width="240" height="240" filter="url(#n)"/></svg>`)}")`;
    case 'steel':
      return `url("${svgUrl(`<svg xmlns="http://www.w3.org/2000/svg" width="400" height="200"><filter id="n"><feTurbulence type="fractalNoise" baseFrequency=".004 .8" numOctaves="2" seed="9"/><feColorMatrix values="0 0 0 0 1  0 0 0 0 1  0 0 0 0 1  0 0 0 .35 -.05"/></filter><rect width="400" height="200" filter="url(#n)"/></svg>`)}")`;
    case 'cork':
      return `url("${svgUrl(`<svg xmlns="http://www.w3.org/2000/svg" width="200" height="200"><filter id="n"><feTurbulence type="fractalNoise" baseFrequency=".55" numOctaves="2" seed="2"/><feColorMatrix values="0 0 0 0 .25  0 0 0 0 .14  0 0 0 0 .05  0 0 0 1.6 -.75"/></filter><rect width="200" height="200" filter="url(#n)"/></svg>`)}")`;
    case 'blueprint': {
      const s = t.peg.spacing;
      return `url("${svgUrl(`<svg xmlns="http://www.w3.org/2000/svg" width="${s * 4}" height="${s * 4}"><path d="M0 .5H${s * 4}M.5 0V${s * 4}" stroke="${ink}" stroke-opacity=".22"/><path d="M0 ${s * 2 + 0.5}H${s * 4}M${s * 2 + 0.5} 0V${s * 4}" stroke="${ink}" stroke-opacity=".09"/></svg>`)}")`;
    }
    default:
      return 'none';
  }
}

/** Starting point for a new user theme. */
export function cloneForEdit(t) {
  const copy = structuredClone(normalize(t));
  delete copy.bundled; delete copy.plugin;
  return copy;
}
