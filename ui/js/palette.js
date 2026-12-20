// Command palette (Ctrl+K): fuzzy search over every action, instance, panel, layout and theme.
import { h, clear, fuzzy, highlight } from './util.js';
import { icon } from './icons.js';
import { S } from './strings.js';
import { listCommands } from './registry.js';

let dlg, input, list, items = [], cursor = 0, lastFocus = null;
const recent = [];

export function initPalette() {
  input = h('input', { type: 'text', role: 'combobox', 'aria-expanded': 'true', 'aria-controls': 'pal-list', 'aria-autocomplete': 'list', placeholder: S.app.palette, 'aria-label': S.app.palette, spellcheck: false, autocomplete: 'off' });
  list = h('ul.pal-list', { id: 'pal-list', role: 'listbox', 'aria-label': S.app.palette });
  dlg = h('dialog#palette', { 'aria-label': S.app.palette },
    h('div.pal-input', icon('search', 18), input, h('kbd', 'Esc')),
    list,
    h('div.pal-foot', S.palette.hint.map((t) => h('span', t))));
  document.body.append(dlg);
  input.addEventListener('input', () => { cursor = 0; render(); });
  input.addEventListener('keydown', onKey);
  dlg.addEventListener('close', () => { lastFocus?.focus?.(); });
  dlg.addEventListener('click', (e) => { if (e.target === dlg) dlg.close(); });
}

export function openPalette(prefill = '') {
  if (dlg.open) { input.select(); return; }
  lastFocus = document.activeElement;
  input.value = prefill;
  cursor = 0;
  render();
  dlg.showModal();
  input.focus();
}

function render() {
  const q = input.value.trim();
  const cmds = listCommands(q);
  if (!q) {
    // no query: recent first, then everything in group order
    const rank = (c) => { const i = recent.indexOf(c.id); return i < 0 ? 99 : i; };
    items = cmds.filter((c) => !c.queryOnly).map((c) => ({ c, m: null })).sort((a, b) => rank(a.c) - rank(b.c)).slice(0, 60);
  } else {
    items = cmds.map((c) => {
      if (c.queryOnly) return { c, m: { score: -1, idx: [] } };
      const m = fuzzy(q, c.title) || (c.keywords && fuzzy(q, c.keywords) && { score: fuzzy(q, c.keywords).score - 8, idx: [] });
      return m ? { c, m } : null;
    }).filter(Boolean).sort((a, b) => b.m.score - a.m.score).slice(0, 60);
  }
  clear(list);
  if (!items.length) list.append(h('li.pal-item', { 'aria-disabled': 'true' }, S.palette.empty));
  items.forEach(({ c, m }, i) => {
    list.append(h('li.pal-item', {
      id: 'pal-' + i, role: 'option', 'aria-selected': String(i === cursor),
      on: { click: () => run(i), mousemove: () => { if (cursor !== i) { cursor = i; mark(); } } },
    }, icon(c.icon || 'box', 15), h('span', highlight(c.title, m?.idx)), h('span.grp', S.palette.groups[c.group] || c.group || '')));
  });
  mark();
}

function mark() {
  [...list.children].forEach((li, i) => li.setAttribute('aria-selected', String(i === cursor)));
  input.setAttribute('aria-activedescendant', items.length ? 'pal-' + cursor : '');
  list.children[cursor]?.scrollIntoView({ block: 'nearest' });
}

function onKey(e) {
  if (e.key === 'ArrowDown') { e.preventDefault(); cursor = Math.min(items.length - 1, cursor + 1); mark(); }
  else if (e.key === 'ArrowUp') { e.preventDefault(); cursor = Math.max(0, cursor - 1); mark(); }
  else if (e.key === 'PageDown') { e.preventDefault(); cursor = Math.min(items.length - 1, cursor + 8); mark(); }
  else if (e.key === 'PageUp') { e.preventDefault(); cursor = Math.max(0, cursor - 8); mark(); }
  else if (e.key === 'Enter') { e.preventDefault(); run(cursor); }
}

function run(i) {
  const it = items[i];
  if (!it) return;
  const { c } = it;
  const idx = recent.indexOf(c.id);
  if (idx >= 0) recent.splice(idx, 1);
  recent.unshift(c.id);
  recent.length = Math.min(recent.length, 8);
  const prev = lastFocus;
  lastFocus = null; // the command decides where focus goes
  const q = input.value.trim();
  dlg.close();
  try { c.run(q); } catch (e) { console.error(e); }
  setTimeout(() => { if (document.activeElement === document.body && prev?.isConnected) prev.focus(); }, 50);
}

