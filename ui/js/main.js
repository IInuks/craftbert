// Entry point: wires store, theme, board, panels, palette, plugins and global keys.
import { S } from './strings.js';
import { h, fmt } from './util.js';
import { api, isTauri, onFileDrop } from './api.js';
import { store, bus, initStore, select } from './store.js';
import { loadThemes, applyEffective, allThemes, setGlobalTheme } from './theme.js';
import { registerPanel, registerCommand, registerProvider, allPanels } from './registry.js';
import {
  initBoard, hangUp, takeDown, isOnBoard, toggleDrawer, listLayouts, switchLayout, saveLayoutAs, renameLayout,
  deleteLayout, exportLayout, importLayout, resetLayout,
} from './board.js';
import { initPalette, openPalette } from './palette.js';
import { initActions, startInstance, stopInstance } from './actions.js';
import { loadPlugins } from './plugins.js';
import { openCreateDialog, openSettingsDialog, openKeysDialog, importModpack } from './dialogs.js';
import { toast, toastError } from './ui.js';
import { icon } from './icons.js';

import instances from './panels/instances.js';
import detail from './panels/detail.js';
import browser from './panels/browser.js';
import paint from './panels/paint.js';
import { downloads, consolePanel, account, news, stats } from './panels/misc.js';

async function main() {
  document.title = S.app.name;
  buildStrip();
  await initStore();
  await loadThemes();
  applyEffective(true);

  [instances, detail, browser, downloads, consolePanel, account, news, stats, paint].forEach(registerPanel);
  registerCommands();
  initPalette();
  initActions();
  await initBoard();
  bindKeys();
  bindDrop();
  await loadPlugins();
  if (!isTauri) console.info(S.app.mockNote);
  document.documentElement.dataset.ready = '1';
  handleDemoHash();
}

function buildStrip() {
  const strip = document.getElementById('strip');
  strip.append(
    h('div.wordmark', h('span.dot', { 'aria-hidden': 'true' }), h('span.txt', S.app.name)),
    h('div.layout-switch', h('label', { for: 'layout-select' }, S.app.layout), h('select#layout-select', { title: S.app.layout })),
    h('button.strip-btn.palette-trigger', { on: { click: () => openPalette() }, 'aria-keyshortcuts': 'Control+K' }, icon('search', 15), h('span.ph', S.app.palette), h('kbd', 'Strg K')),
    h('span.spacer'),
    h('button.strip-btn', { on: { click: () => openCreateDialog() }, title: S.app.newInstance + ' (Strg+N)' }, icon('plus', 15), h('span.lbl', S.app.newInstance)),
    h('button.strip-btn', { on: { click: () => hangUp('paint') }, title: S.app.paint }, icon('paint', 15), h('span.lbl', S.app.paint)),
    h('button.strip-btn#drawer-btn', { 'aria-expanded': 'false', 'aria-controls': 'drawer', on: { click: () => toggleDrawer() }, title: S.app.drawer + ' (Strg+J)' }, icon('drawer', 15), h('span.lbl', S.app.drawer), h('span.count#drawer-count', '0')),
    h('button.strip-btn', { on: { click: () => openSettingsDialog() }, title: S.app.settings + ' (Strg+,)', 'aria-label': S.app.settings }, icon('gear', 15)),
    h('button.strip-btn', { on: { click: () => openKeysDialog() }, title: S.app.keys + ' (F1)', 'aria-label': S.app.keys }, icon('keyboard', 15)),
  );
}

function registerCommands() {
  const cmd = (id, title, group, ic, run, keywords = '') => registerCommand({ id, title, group, icon: ic, run, keywords });
  cmd('new-instance', S.app.newInstance, 'action', 'plus', () => openCreateDialog(), 'anlegen erstellen instanz');
  cmd('import-pack', S.create.tabImport, 'action', 'box', () => openCreateDialog('import'), 'mrpack curseforge zip modpack');
  cmd('settings', S.app.settings, 'action', 'gear', () => openSettingsDialog(), 'optionen curseforge client id java ram');
  cmd('keys', S.keys.title, 'action', 'keyboard', () => openKeysDialog(), 'hilfe shortcuts tasten');
  cmd('drawer', S.app.drawer, 'action', 'drawer', () => toggleDrawer(), 'panels schublade');
  cmd('start-selected', S.instances.start + ' (gewählte Instanz)', 'start', 'play', () => startInstance(), 'spielen play');
  cmd('layout-save-as', S.layouts.saveAs, 'layout', 'layers', saveLayoutAs);
  cmd('layout-rename', S.layouts.rename, 'layout', 'layers', renameLayout);
  cmd('layout-delete', S.layouts.delete, 'layout', 'trash', deleteLayout);
  cmd('layout-export', S.layouts.export, 'layout', 'upload', exportLayout);
  cmd('layout-import', S.layouts.import, 'layout', 'download', () => importLayout());
  cmd('layout-reset', S.layouts.reset, 'layout', 'restore', resetLayout);
  cmd('add-account', S.account.add, 'account', 'account', () => { hangUp('account'); }, 'anmelden login microsoft');

  registerProvider((q) => {
    const out = [];
    for (const i of store.get('instances')) {
      out.push(i.status === 'running'
        ? { id: 'stop:' + i.id, title: fmt(S.palette.stopInst, { name: i.name }), group: 'start', icon: 'stop', run: () => stopInstance(i.id) }
        : { id: 'start:' + i.id, title: fmt(S.palette.startInst, { name: i.name }), group: 'start', icon: 'play', keywords: `${i.mc_version} ${i.loader.kind}`, run: () => startInstance(i.id) });
      out.push({ id: 'sel:' + i.id, title: fmt(S.palette.selectInst, { name: i.name }), group: 'select', icon: 'instances', keywords: `${i.mc_version} ${i.loader.kind} ${i.group || ''}`, run: () => { select(i.id); hangUp('detail'); } });
    }
    for (const p of allPanels()) {
      out.push(isOnBoard(p.type)
        ? { id: 'show:' + p.type, title: fmt(S.palette.showPanel, { name: p.title }), group: 'panel', icon: p.icon, run: () => hangUp(p.type) }
        : { id: 'hang:' + p.type, title: `${S.board.hangUp}: ${p.title}`, group: 'panel', icon: p.icon, run: () => hangUp(p.type) });
      if (isOnBoard(p.type)) out.push({ id: 'take:' + p.type, title: fmt(S.palette.hidePanel, { name: p.title }), group: 'panel', icon: 'x', run: () => takeDown(p.type) });
    }
    for (const l of listLayouts()) out.push({ id: 'layout:' + l.id, title: fmt(S.palette.layout, { name: l.name }), group: 'layout', icon: 'layers', run: () => switchLayout(l.id) });
    for (const t of allThemes()) out.push({ id: 'theme:' + t.id, title: fmt(S.palette.theme, { name: t.name }), group: 'theme', icon: 'paint', keywords: 'farbe aussehen lack', run: () => setGlobalTheme(t.id) });
    const acc = store.get('accounts');
    for (const a of acc.accounts) if (a.id !== acc.active) out.push({ id: 'acc:' + a.id, title: fmt(S.palette.account, { name: a.name }), group: 'account', icon: 'account', run: () => api.authSetActive(a.id) });
    if (q && q.length > 1) {
      out.push({ id: 'mods:q', queryOnly: true, title: fmt(S.palette.searchMods, { q }), group: 'mods', icon: 'search', run: (text) => { hangUp('browser'); setTimeout(() => bus.emit('mod_search', text), 30); } });
    }
    return out;
  });
}

function bindKeys() {
  window.addEventListener('keydown', (e) => {
    const k = e.key.toLowerCase();
    const mod = e.ctrlKey || e.metaKey;
    if (mod && k === 'k') { e.preventDefault(); openPalette(); return; }
    if (document.querySelector('dialog[open]')) return;
    if (mod && k === 'j') { e.preventDefault(); toggleDrawer(); }
    else if (mod && k === 'enter') { e.preventDefault(); startInstance(); }
    else if (mod && k === 'n') { e.preventDefault(); openCreateDialog(); }
    else if (mod && k === ',') { e.preventDefault(); openSettingsDialog(); }
    else if (e.key === 'F1') { e.preventDefault(); openKeysDialog(); }
    else if (e.key === 'Escape' && !document.getElementById('drawer').hidden) { toggleDrawer(false); document.getElementById('drawer-btn').focus(); }
    else if (e.altKey && /^[1-9]$/.test(e.key)) {
      e.preventDefault();
      import('./board.js').then((b) => b.focusPanelIndex(Number(e.key)));
    }
  });
}

function bindDrop() {
  onFileDrop(({ paths, files }) => {
    // In the browser, dialogs handle their own drop zones. In Tauri the window gets every
    // file drop (HTML5 file drops never reach the page), so drops are handled here always.
    if (!paths?.length && document.querySelector('dialog[open]')) return;
    const items = paths?.length ? paths.map((p) => ({ path: p })) : (files || []).map((f) => ({ name: f.name }));
    for (const src of items) {
      const n = src.path || src.name;
      if (/\.json$/i.test(n)) {
        const text = src.path
          ? api.fileReadText(src.path)
          : files?.find((f) => f.name === n)?.text();
        Promise.resolve(text).then((t) => {
          if (!t) return;
          try {
            const o = JSON.parse(t);
            const name = n.split('/').pop();
            if (o.format?.startsWith('craftbert-layout')) importLayout(t);
            else if (o.format?.startsWith('craftbert-recipe')) api.recipeImport({ content: t, name }).then((r) => select(r.instance.id)).catch(toastError);
          } catch { /* not JSON */ }
        }).catch(toastError);
      } else importModpack(src);
    }
  });
}

/** Screenshot/demo helper: #demo=palette|drawer|create|settings|crash|login|paint&theme=kork&w=… */
function handleDemoHash() {
  const p = new URLSearchParams(location.hash.slice(1));
  if (p.get('theme')) setGlobalTheme(p.get('theme'));
  if (p.get('layout')) switchLayout(p.get('layout'));
  if (p.get('select')) select(p.get('select'));
  const d = p.get('demo');
  if (!d) return;
  setTimeout(() => {
    if (d === 'palette') openPalette(p.get('q') || '');
    if (d === 'drawer') toggleDrawer(true);
    if (d === 'create') openCreateDialog();
    if (d === 'settings') openSettingsDialog();
    if (d === 'crash') { select('atm-ableger'); hangUp('console', { focus: false }); }
    if (d === 'start') startInstance(p.get('id') || 'fabric-basis');
    if (d === 'paint') hangUp('paint');
    if (d === 'browser') { hangUp('browser'); setTimeout(() => bus.emit('mod_search', p.get('q') || ''), 50); }
    if (d === 'login') { hangUp('account'); setTimeout(() => document.querySelector('[data-type="account"] .btn.solid')?.click(), 100); }
    if (d === 'keys') openKeysDialog();
  }, 300);
}

main().catch((e) => {
  console.error(e);
  document.body.append(h('pre', { style: { color: '#fff', padding: '20px' } }, 'craftbert konnte nicht starten:\n' + (e.stack || e.message || JSON.stringify(e))));
  toast(String(e.message || e), { kind: 'error' });
});
