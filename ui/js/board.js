// The pegboard: panels on a peg grid, drag/resize/snap, keyboard moves, shadow outlines, drawer, layouts.
import { h, clear, fmt, clamp, debounce, downloadText, pickFileText } from './util.js';
import { icon } from './icons.js';
import { S } from './strings.js';
import { api } from './api.js';
import { bus } from './store.js';
import { getPanel, allPanels, tapeColor } from './registry.js';
import { builtinLayouts, validateLayout, LAYOUT_FORMAT } from './layouts.js';
import { announce, toast, toastError, confirmDialog, promptDialog } from './ui.js';
import { currentTheme } from './theme.js';

const STACK_BELOW = 760; // px board width
let wrap, board, drawer, layoutSelect;
let layouts = [];
let active = null;        // the active layout object (mutated, then saved)
let mode = 'grid';
let cols = 40;
const mounted = new Map(); // type -> { el, cleanup }
let display = new Map();   // type -> {x,y,w,h} as currently shown (may be scaled)

const peg = () => currentTheme()?.peg?.spacing || 28;
const overlap = (a, b) => a.x < b.x + b.w && b.x < a.x + a.w && a.y < b.y + b.h && b.y < a.y + a.h;
const byReading = (a, b) => a.y - b.y || a.x - b.x;

export async function initBoard() {
  wrap = document.getElementById('board-wrap');
  board = document.getElementById('board');
  drawer = document.getElementById('drawer');
  layoutSelect = document.getElementById('layout-select');

  const saved = await api.layoutsList().catch(() => []);
  const map = new Map(builtinLayouts().map((l) => [l.id, l]));
  for (const l of saved) map.set(l.id, l);
  layouts = [...map.values()];
  const ui = await api.uiStateGet().catch(() => ({}));
  active = structuredClone(layouts.find((l) => l.id === ui.layout) || layouts[0]);

  layoutSelect.addEventListener('change', () => switchLayout(layoutSelect.value));
  let lastW = 0;
  new ResizeObserver(debounce(() => {
    // only width matters; ignoring height changes avoids a scrollbar feedback loop
    if (Math.abs(wrap.clientWidth - lastW) < 2) return;
    lastW = wrap.clientWidth;
    render();
  }, 60)).observe(wrap);
  bus.on('panels_changed', () => { render(); renderDrawer(); });
  bus.on('theme_applied', () => render());
  board.addEventListener('keydown', onBoardKey);
  fillLayoutSelect();
  render();
  renderDrawer();
}

// ------------------------------------------------------------------ layouts

function fillLayoutSelect() {
  clear(layoutSelect);
  for (const l of layouts) layoutSelect.append(h('option', { value: l.id, selected: l.id === active.id }, l.name));
}

export const listLayouts = () => layouts.map((l) => ({ id: l.id, name: l.name }));
export const activeLayout = () => active;

export async function switchLayout(id) {
  const l = layouts.find((x) => x.id === id);
  if (!l) return;
  active = structuredClone(l);
  for (const [type] of mounted) unmount(type);
  await api.uiStateSet({ layout: id }).catch(() => {});
  fillLayoutSelect();
  render();
  renderDrawer();
  announce(fmt(S.layouts.switched, { name: l.name }));
}

const persist = debounce(async () => {
  const copy = { format: LAYOUT_FORMAT, id: active.id, name: active.name, panels: active.panels, shadows: active.shadows };
  const i = layouts.findIndex((l) => l.id === active.id);
  layouts[i] = structuredClone(copy);
  try { await api.layoutSave(copy); } catch (e) { toastError(e); }
}, 300);

export async function saveLayoutAs() {
  const name = await promptDialog(S.layouts.saveAs, { label: S.layouts.saveAsPrompt, value: active.name + ' 2' });
  if (!name) return;
  const id = name.toLowerCase().replace(/[^a-z0-9äöüß]+/g, '-').replace(/^-|-$/g, '') + '-' + Date.now().toString(36).slice(-4);
  const l = { format: LAYOUT_FORMAT, id, name, panels: structuredClone(active.panels), shadows: structuredClone(active.shadows || []) };
  await api.layoutSave(l);
  layouts.push(l);
  await switchLayout(id);
  toast(fmt(S.layouts.saved, { name }));
}

export async function renameLayout() {
  const name = await promptDialog(S.layouts.rename, { value: active.name });
  if (!name) return;
  active.name = name;
  persist();
  layouts.find((l) => l.id === active.id).name = name;
  fillLayoutSelect();
}

export async function deleteLayout() {
  if (layouts.length < 2) return;
  if (!(await confirmDialog(fmt(S.layouts.deleteConfirm, { name: active.name }), { danger: true, ok: S.layouts.delete }))) return;
  const id = active.id;
  await api.layoutDelete(id).catch(toastError);
  const builtin = builtinLayouts().find((l) => l.id === id);
  if (builtin) layouts[layouts.findIndex((l) => l.id === id)] = builtin; // falls back to the shipped one
  else layouts = layouts.filter((l) => l.id !== id);
  await switchLayout(builtin ? id : layouts[0].id);
}

export function exportLayout() {
  const { id, name, panels, shadows } = active;
  downloadText(`${id}.craftbert-brett.json`, JSON.stringify({ format: LAYOUT_FORMAT, id, name, panels, shadows }, null, 2));
}

export async function importLayout(text) {
  if (text == null) {
    const f = await pickFileText('.json,application/json');
    if (!f) return;
    text = f.text;
  }
  try {
    const l = validateLayout(JSON.parse(text));
    if (layouts.some((x) => x.id === l.id)) l.id += '-' + Date.now().toString(36).slice(-4);
    await api.layoutSave(l);
    layouts.push(l);
    await switchLayout(l.id);
    toast(fmt(S.layouts.imported, { name: l.name }));
  } catch (e) {
    toast(fmt(S.layouts.importFailed, { msg: e.message }), { kind: 'error' });
  }
}

export async function resetLayout() {
  const b = builtinLayouts().find((l) => l.id === active.id);
  if (!b) return;
  active = structuredClone(b);
  for (const [type] of mounted) unmount(type);
  persist();
  render();
  renderDrawer();
}

// ------------------------------------------------------------------ geometry

/** Fit the saved layout into the current column count: scale x/w proportionally, then push overlaps down. */
let shadowDisplay = [];
function computeDisplay(panels) {
  const list = panels.filter((p) => getPanel(p.type)).map((p) => ({ ...p }));
  const shadows = (active.shadows || []).map((p) => ({ ...p }));
  const extent = Math.max(0, ...list.map((p) => p.x + p.w), ...shadows.map((p) => p.x + p.w)) + 1;
  shadowDisplay = shadows;
  if (extent > cols) {
    const k = cols / extent;
    for (const p of [...list, ...shadows]) {
      const def = getPanel(p.type);
      const x2 = Math.round((p.x + p.w) * k);
      p.x = Math.round(p.x * k);
      p.w = clamp(Math.max(def?.min.w || 4, x2 - p.x), 1, cols);
      if (p.x + p.w > cols) p.x = Math.max(0, cols - p.w);
    }
  }
  resolve(list, null);
  return new Map(list.map((p) => [p.type, p]));
}

/**
 * After a move/resize: `first` keeps its new place; every panel it now covers moves to the
 * nearest free spot (by peg distance), so a drop never shoves half the board out of view.
 */
function settle(list, first) {
  const placed = [first];
  for (const p of list.filter((q) => q !== first).sort(byReading)) {
    if (placed.some((q) => overlap(p, q))) {
      const spot = nearestFree(p, placed);
      p.x = spot.x; p.y = spot.y;
    }
    placed.push(p);
  }
}

function nearestFree(p, placed) {
  let best = null, bestD = Infinity;
  for (let y = Math.max(0, p.y - 12); y < p.y + 60; y++) {
    if (Math.abs(y - p.y) >= bestD) { if (y > p.y) break; else continue; }
    for (let x = 0; x + p.w <= cols; x++) {
      const d = Math.abs(x - p.x) + Math.abs(y - p.y) * 1.2;
      if (d >= bestD) continue;
      const r = { x, y, w: p.w, h: p.h };
      if (!placed.some((q) => overlap(r, q))) { best = r; bestD = d; }
    }
  }
  return best || { x: p.x, y: Math.max(...placed.map((q) => q.y + q.h)) };
}

/** Push panels down until nothing overlaps. `first` keeps its place. */
function resolve(list, first) {
  const placed = first ? [first] : [];
  for (const p of list.filter((q) => q !== first).sort(byReading)) {
    let hit;
    let guard = 0;
    while ((hit = placed.find((q) => overlap(p, q))) && guard++ < 200) p.y = hit.y + hit.h;
    placed.push(p);
  }
}

function findFree(w, hgt) {
  const taken = [...display.values()];
  for (let y = 1; y < 400; y++) {
    for (let x = 1; x + w <= cols; x++) {
      const r = { x, y, w, h: hgt };
      if (!taken.some((q) => overlap(r, q))) return r;
    }
  }
  return { x: 0, y: 0, w, h: hgt };
}

/** Make the displayed (possibly scaled) geometry the saved one. */
function commitDisplay() {
  for (const p of active.panels) {
    const d = display.get(p.type);
    if (d) Object.assign(p, { x: d.x, y: d.y, w: d.w, h: d.h });
  }
}

// ------------------------------------------------------------------ rendering

export function render() {
  if (!board || !active) return;
  const px = peg();
  mode = wrap.clientWidth < STACK_BELOW ? 'stack' : 'grid';
  board.dataset.mode = mode;
  cols = Math.max(12, Math.floor(wrap.clientWidth / px));
  display = computeDisplay(active.panels);

  // unmount panels no longer on the board
  for (const type of [...mounted.keys()]) if (!display.has(type)) unmount(type);

  const order = [...display.values()].sort(byReading);
  order.forEach((p, i) => {
    let m = mounted.get(p.type);
    if (!m) m = mount(p.type);
    const el = m.el;
    el.style.setProperty('--x', p.x);
    el.style.setProperty('--y', p.y);
    el.style.setProperty('--w', p.w);
    el.style.setProperty('--h', p.h);
    el.style.order = i;
    el.dataset.index = i + 1;
    if (mode === 'stack') board.append(el); // keep DOM order = reading order
  });
  if (mode === 'grid') {
    // DOM order = reading order for sensible Tab navigation
    for (const p of order) board.append(mounted.get(p.type).el);
  }

  // shadows
  board.querySelectorAll('.shadow-spot').forEach((n) => n.remove());
  active.shadows ||= [];
  for (const s of shadowDisplay) {
    const def = getPanel(s.type);
    if (!def || display.has(s.type)) continue;
    board.prepend(h('div.shadow-spot', {
      role: 'button', tabindex: 0,
      'aria-label': `${def.title}: ${S.board.hangUp}`,
      style: { '--x': s.x, '--y': s.y, '--w': s.w, '--h': s.h, '--tape': tapeColor(def) },
      on: {
        click: (e) => { if (!e.target.closest('.forget')) hangUp(s.type); },
        keydown: (e) => { if (e.key === 'Enter' || e.key === ' ') { e.preventDefault(); hangUp(s.type); } },
      },
    }, icon(def.icon, 44), h('span.lbl', def.title), h('span.hint', S.board.shadowHint),
    h('button.forget', { title: S.board.forgetShadow, 'aria-label': S.board.forgetShadow, on: { click: () => forgetShadow(s.type) } }, icon('x', 14))));
  }

  const maxY = Math.max(10, ...[...display.values(), ...active.shadows].map((p) => p.y + p.h));
  board.style.minHeight = mode === 'grid' ? `max(100%, ${(maxY + 3) * px}px)` : '';
  board.style.width = '';
  board.querySelector('.board-empty')?.remove();
  if (!display.size) board.append(h('p.board-empty', S.board.emptyBoard));
  updateDrawerCount();
}

function mount(type) {
  const def = getPanel(type);
  const titleId = 'pt-' + type.replace(/\W/g, '-');
  const headExtra = h('div.head-extra');
  const titleTxt = h('span.txt', def.title);
  const head = h('header.panel-head', {
    tabindex: 0, 'aria-describedby': 'board-help', 'aria-roledescription': 'Panel-Kopf',
    title: def.hint || '',
  },
  h('h2.panel-title', { id: titleId, style: { margin: 0, fontSize: null } }, icon(def.icon, 15), titleTxt),
  headExtra,
  h('button.head-btn.take-down', { title: S.board.takeDown + ' (Entf)', 'aria-label': `${def.title}: ${S.board.takeDown}`, on: { click: () => takeDown(type) } }, icon('x', 15)));
  const body = h('div.panel-body', { class: def.flush ? 'flush' : '' });
  const el = h('section.panel', {
    'aria-labelledby': titleId, dataset: { type },
    style: { '--tape': tapeColor(def), '--tilt-k': tiltFactor(type) },
  }, h('span.hook.l'), h('span.hook.r'), head, body, h('span.grip', { 'aria-hidden': 'true' }));

  head.addEventListener('pointerdown', (e) => startDrag(e, type, el));
  head.addEventListener('keydown', (e) => onHeadKey(e, type, el));
  el.querySelector('.grip').addEventListener('pointerdown', (e) => startResize(e, type, el));
  body.addEventListener('keydown', (e) => { if (e.key === 'Escape' && !e.defaultPrevented) { head.focus(); } });

  board.append(el);
  let cleanup = null;
  try {
    cleanup = def.mount(body, { headExtra, panel: el, type, setTitle: (t) => { titleTxt.textContent = t; } });
  } catch (e) {
    console.error(e);
    body.append(h('p.callout.danger', fmt(S.common.error, { msg: e.message })));
  }
  const m = { el, cleanup, head };
  mounted.set(type, m);
  return m;
}

function tiltFactor(type) {
  let x = 0;
  for (const c of type) x = (x * 31 + c.charCodeAt(0)) % 997;
  return ((x % 5) - 2) / 2; // -1 .. 1
}

function unmount(type) {
  const m = mounted.get(type);
  if (!m) return;
  try { m.cleanup?.(); } catch (e) { console.warn(e); }
  m.el.remove();
  mounted.delete(type);
}

// ------------------------------------------------------------------ actions

export function isOnBoard(type) { return active.panels.some((p) => p.type === type); }

export function takeDown(type) {
  const i = active.panels.findIndex((p) => p.type === type);
  if (i < 0) return;
  commitDisplay();
  const [p] = active.panels.splice(i, 1);
  active.shadows = (active.shadows || []).filter((s) => s.type !== type);
  active.shadows.push({ type, x: p.x, y: p.y, w: p.w, h: p.h });
  const next = [...display.values()].sort(byReading).find((q) => q.type !== type && q.y >= p.y);
  unmount(type);
  render();
  renderDrawer();
  persist();
  const title = getPanel(type)?.title || type;
  announce(fmt(S.board.takenDown, { title }));
  (next ? mounted.get(next.type)?.head : board.querySelector('.shadow-spot'))?.focus();
}

/** Hang a panel up: on its shadow if it has one, else at the first free spot. Focuses it. */
export function hangUp(type, { focus = true } = {}) {
  const def = getPanel(type);
  if (!def) return;
  if (!isOnBoard(type)) {
    commitDisplay();
    const sh = (active.shadows || []).find((s) => s.type === type);
    const spot = sh ? { x: Math.min(sh.x, Math.max(0, cols - sh.w)), y: sh.y, w: Math.min(sh.w, cols), h: sh.h } : findFree(Math.min(def.size.w, cols - 1), def.size.h);
    const p = { type, ...spot };
    active.panels.push(p);
    active.shadows = (active.shadows || []).filter((s) => s.type !== type);
    settle(active.panels, p);
    persist();
    render();
    renderDrawer();
    announce(fmt(S.board.hungUp, { title: def.title }));
  }
  const m = mounted.get(type);
  if (m && focus) {
    m.el.scrollIntoView({ block: 'nearest', behavior: document.documentElement.dataset.motion === 'none' ? 'auto' : 'smooth' });
    m.el.classList.remove('flash');
    void m.el.offsetWidth;
    m.el.classList.add('flash');
    m.head.focus({ preventScroll: true });
  }
  return m;
}

export function togglePanel(type) { if (isOnBoard(type)) takeDown(type); else hangUp(type); }

function forgetShadow(type) {
  active.shadows = active.shadows.filter((s) => s.type !== type);
  persist();
  render();
}

export function focusPanelIndex(n) {
  const order = [...display.values()].sort(byReading);
  const p = order[n - 1];
  if (p) mounted.get(p.type)?.head.focus();
}

export function panelBody(type) { return mounted.get(type)?.el.querySelector('.panel-body'); }

// ------------------------------------------------------------------ pointer drag / resize

function startDrag(e, type, el) {
  if (e.button !== 0 || mode === 'stack' || e.target.closest('button, input, select, textarea, a, label')) return;
  const px = peg();
  const d = display.get(type);
  const sx = e.clientX, sy = e.clientY;
  const ox = el.offsetLeft, oy = el.offsetTop;
  let landing = null, moved = false, target = { ...d };
  const head = e.currentTarget;
  head.setPointerCapture(e.pointerId);

  const move = (ev) => {
    const dx = ev.clientX - sx, dy = ev.clientY - sy;
    if (!moved && Math.hypot(dx, dy) < 4) return;
    if (!moved) {
      moved = true;
      el.classList.add('dragging');
      landing = h('div.landing');
      board.append(landing);
    }
    el.style.left = ox + dx + 'px';
    el.style.top = oy + dy + 'px';
    target.x = clamp(Math.round((ox + dx - px * 0.15) / px), 0, Math.max(0, cols - d.w));
    target.y = Math.max(0, Math.round((oy + dy) / px - 0.5));
    for (const k of ['x', 'y', 'w', 'h']) landing.style.setProperty('--' + k, target[k]);
    autoScroll(ev);
  };
  const up = () => {
    head.removeEventListener('pointermove', move);
    head.removeEventListener('pointerup', up);
    head.removeEventListener('pointercancel', up);
    if (!moved) return;
    el.classList.remove('dragging');
    el.style.left = el.style.top = '';
    landing?.remove();
    place(type, target);
  };
  head.addEventListener('pointermove', move);
  head.addEventListener('pointerup', up);
  head.addEventListener('pointercancel', up);
}

function startResize(e, type, el) {
  if (e.button !== 0 || mode === 'stack') return;
  e.preventDefault();
  const px = peg();
  const def = getPanel(type);
  const d = display.get(type);
  const sx = e.clientX, sy = e.clientY;
  const ow = el.offsetWidth, oh = el.offsetHeight;
  const target = { ...d };
  const grip = e.currentTarget;
  grip.setPointerCapture(e.pointerId);
  el.classList.add('resizing');
  const landing = h('div.landing');
  board.append(landing);
  const move = (ev) => {
    const w = ow + ev.clientX - sx, hh = oh + ev.clientY - sy;
    el.style.width = Math.max(w, def.min.w * px * 0.8) + 'px';
    el.style.height = Math.max(hh, def.min.h * px * 0.8) + 'px';
    target.w = clamp(Math.round((w + px * 0.3) / px), def.min.w, cols - d.x);
    target.h = Math.max(def.min.h, Math.round((hh + px * 0.15) / px + 0.5));
    for (const k of ['x', 'y', 'w', 'h']) landing.style.setProperty('--' + k, target[k]);
    autoScroll(ev);
  };
  const up = () => {
    grip.removeEventListener('pointermove', move);
    grip.removeEventListener('pointerup', up);
    grip.removeEventListener('pointercancel', up);
    el.classList.remove('resizing');
    el.style.width = el.style.height = '';
    landing.remove();
    place(type, target);
  };
  grip.addEventListener('pointermove', move);
  grip.addEventListener('pointerup', up);
  grip.addEventListener('pointercancel', up);
}

function autoScroll(ev) {
  const r = wrap.getBoundingClientRect();
  if (ev.clientY > r.bottom - 30) wrap.scrollTop += 14;
  else if (ev.clientY < r.top + 30) wrap.scrollTop -= 14;
}

/** Put a panel at a new rect, push the others away, drop shadows that got covered, save. */
function place(type, rect) {
  commitDisplay();
  const p = active.panels.find((q) => q.type === type);
  Object.assign(p, { x: rect.x, y: rect.y, w: rect.w, h: rect.h });
  settle(active.panels, p);
  active.shadows = (active.shadows || []).filter((s) => !active.panels.some((q) => overlap(q, s)));
  persist();
  render();
}

// ------------------------------------------------------------------ keyboard

function onHeadKey(e, type, el) {
  if (e.target !== e.currentTarget) return;
  const def = getPanel(type);
  const d = { ...display.get(type) };
  const k = e.key;
  if (k === 'Delete' || k === 'Backspace') { e.preventDefault(); takeDown(type); return; }
  if (k === 'Enter') {
    e.preventDefault();
    el.querySelector('.panel-body').querySelector('button, input, select, textarea, [tabindex="0"], a[href]')?.focus();
    return;
  }
  const dirs = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] };
  if (!dirs[k]) return;
  e.preventDefault();
  const [dx, dy] = dirs[k];
  if (mode === 'stack') {
    const order = [...display.values()].sort(byReading);
    const i = order.findIndex((p) => p.type === type);
    const j = i + (dx || dy);
    if (j < 0 || j >= order.length) return;
    commitDisplay();
    const a = active.panels.find((p) => p.type === type), b = active.panels.find((p) => p.type === order[j].type);
    [a.x, a.y, b.x, b.y] = [b.x, b.y, a.x, a.y];
    persist();
    render();
    el.querySelector('.panel-head').focus();
    announce(fmt(S.board.moved, { title: def.title, x: a.x, y: a.y }));
    return;
  }
  if (e.shiftKey) {
    d.w = clamp(d.w + dx, def.min.w, cols - d.x);
    d.h = Math.max(def.min.h, d.h + dy);
    place(type, d);
    announce(fmt(S.board.resized, { title: def.title, w: d.w, h: d.h }));
  } else {
    d.x = clamp(d.x + dx, 0, cols - d.w);
    d.y = Math.max(0, d.y + dy);
    place(type, d);
    announce(fmt(S.board.moved, { title: def.title, x: d.x, y: d.y }));
  }
  mounted.get(type)?.head.focus();
  mounted.get(type)?.el.scrollIntoView({ block: 'nearest' });
}

function onBoardKey(e) {
  if (e.altKey && /^[1-9]$/.test(e.key)) { e.preventDefault(); focusPanelIndex(Number(e.key)); }
}

// ------------------------------------------------------------------ drawer

export function toggleDrawer(force) {
  const open = force ?? drawer.hidden;
  drawer.hidden = !open;
  document.getElementById('drawer-btn').setAttribute('aria-expanded', String(open));
  if (open) { renderDrawer(); (drawer.querySelector('.drawer-item') || drawer.querySelector('button'))?.focus(); }
}

function updateDrawerCount() {
  const n = allPanels().filter((d) => !isOnBoard(d.type)).length;
  const c = document.getElementById('drawer-count');
  if (c) c.textContent = n;
}

export function renderDrawer() {
  if (!drawer) return;
  updateDrawerCount();
  const off = allPanels().filter((d) => !isOnBoard(d.type));
  const items = h('div.drawer-items');
  for (const def of off) {
    items.append(h('button.drawer-item', {
      style: { '--tape': tapeColor(def) },
      on: { click: () => { hangUp(def.type); if (!off.length || drawer.querySelectorAll('.drawer-item').length <= 1) toggleDrawer(false); else renderDrawer(); } },
    }, icon(def.icon, 20), h('span.meta', h('span', def.title), h('small', def.plugin ? fmt(S.board.fromPlugin, { name: def.plugin }) : (def.hint || '')))));
  }
  clear(drawer).append(
    h('header', h('h2', { id: 'drawer-title' }, S.board.drawerTitle), h('p', S.board.drawerHint),
      h('span.grow'), h('button.strip-btn', { on: { click: () => toggleDrawer(false) }, 'aria-label': S.common.close }, icon('x'))),
    off.length ? items : h('p', S.board.drawerEmpty),
  );
}
