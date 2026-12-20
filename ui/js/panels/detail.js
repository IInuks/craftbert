import { h, clear, fmt, fmtDuration, fmtDateTime, fmtBytes, fmtAgo, downloadText } from '../util.js';
import { icon, sigil } from '../icons.js';
import { S } from '../strings.js';
import { api, on, isTauri } from '../api.js';
import { store, refreshInstances } from '../store.js';
import { toast, toastError, confirmDialog, openDialog } from '../ui.js';
import { allThemes } from '../theme.js';
import { startButton } from './instances.js';
import { openCloneDialog } from '../dialogs.js';

let tab = 'mods';

export default {
  type: 'detail',
  title: S.panels.detail,
  hint: S.panelHints.detail,
  icon: 'detail',
  tape: 1,
  size: { w: 22, h: 17 },
  min: { w: 12, h: 9 },
  mount(body, { setTitle }) {
    let inst = null;
    let renderToken = 0;

    const renderAll = () => {
      inst = store.selected();
      clear(body);
      if (!inst) {
        setTitle(S.panels.detail);
        body.append(h('div.empty', h('strong', S.detail.none), S.detail.noneHint));
        return;
      }
      setTitle(inst.name);
      const tabs = [['mods', S.detail.tabMods], ['capsule', S.detail.tabCapsule], ['settings', S.detail.tabSettings]];
      const content = h('div', { role: 'tabpanel', id: 'detail-tabpanel' });
      const tabBar = h('div.tabs', { role: 'tablist', 'aria-label': inst.name },
        tabs.map(([id, label]) => h('button', {
          role: 'tab', 'aria-selected': String(tab === id), 'aria-controls': 'detail-tabpanel', tabindex: tab === id ? 0 : -1,
          on: {
            click: () => { tab = id; renderAll(); body.querySelector('[role="tab"][aria-selected="true"]')?.focus(); },
            keydown: (e) => {
              const i = tabs.findIndex(([t]) => t === tab);
              if (e.key === 'ArrowRight' || e.key === 'ArrowLeft') {
                tab = tabs[(i + (e.key === 'ArrowRight' ? 1 : tabs.length - 1)) % tabs.length][0];
                renderAll();
                body.querySelector('[role="tab"][aria-selected="true"]')?.focus();
              }
            },
          },
        }, label)));
      body.append(header(inst), tabBar, content);
      const token = ++renderToken;
      const alive = () => token === renderToken;
      if (tab === 'mods') renderMods(content, inst, alive);
      else if (tab === 'capsule') renderCapsule(content, inst, alive);
      else renderSettings(content, inst);
    };

    const offs = [
      store.sub('selectedId', renderAll),
      store.sub('instances', () => {
        const n = store.selected();
        // only rebuild for changes that matter, keeps settings inputs stable while typing
        if (!inst || !n || n.id !== inst.id || n.status !== inst.status || n.name !== inst.name || n.mod_count !== inst.mod_count) renderAll();
        else inst = n;
      }),
      on('mods_changed', (p) => { if (p.instance_id === inst?.id && tab !== 'settings') renderAll(); }),
    ];
    renderAll();
    return () => offs.forEach((f) => f());
  },
};

function header(inst) {
  const menu = h('details', { style: { position: 'relative' } },
    h('summary.btn.small', { 'aria-label': S.detail.more }, icon('menu', 14)),
    h('div', { style: { position: 'absolute', right: 0, top: '30px', zIndex: 5, background: 'var(--c-plate)', border: '1px solid var(--c-line)', borderRadius: 'var(--r-ctl)', padding: '4px', display: 'grid', minWidth: '200px', boxShadow: '3px 4px 0 color-mix(in srgb, var(--c-hole) 40%, transparent)' } },
      h('button.btn.ghost', { on: { click: () => api.instanceOpenFolder(inst.id).catch(toastError) } }, icon('folder', 14), S.detail.folder),
      h('button.btn.ghost', { on: { click: () => exportRecipe(inst) } }, icon('upload', 14), S.detail.recipe),
      h('button.btn.ghost', { on: { click: async () => { try { const r = await api.modpackExport(inst.id); toast(fmt(S.detail.exported, { path: r.path })); } catch (e) { toastError(e); } } } }, icon('box', 14), S.detail.mrpack)));
  menu.querySelector('summary').style.listStyle = 'none';
  return h('div',
    h('div.detail-head',
      sigil(inst.id, 40),
      h('div.grow', h('h3', inst.name)),
      startButton(inst),
      h('button.btn', { on: { click: () => openCloneDialog(inst) }, title: S.detail.cloneHint }, icon('branch', 14), S.detail.clone),
      menu),
    h('dl.facts',
      h('div', h('dt', S.detail.version), h('dd', inst.mc_version)),
      h('div', h('dt', S.detail.loader), h('dd', S.loaders[inst.loader.kind] + (inst.loader.version ? ' ' + inst.loader.version : ''))),
      h('div', h('dt', S.detail.mods), h('dd.num', String(inst.mod_count ?? 0))),
      h('div', h('dt', S.detail.playtime), h('dd', fmtDuration(inst.playtime_s))),
    ));
}

async function exportRecipe(inst) {
  try {
    const r = await api.recipeExport(inst.id);
    if (r.content != null && !isTauri) downloadText(r.name, r.content);
    toast(fmt(S.detail.recipeSaved, { path: r.path || r.name }));
  } catch (e) { toastError(e); }
}

// ------------------------------------------------------------------ mods tab

async function renderMods(box, inst, alive) {
  if (inst.loader.kind === 'vanilla') {
    box.append(h('div.empty', h('strong', S.detail.noMods), S.detail.vanillaHint));
    return;
  }
  const filter = h('input', { type: 'search', placeholder: S.detail.filterMods, 'aria-label': S.detail.filterMods });
  const updBtn = h('button.btn.small', {}, icon('up', 13), S.detail.checkUpdates);
  const setSel = h('select', { 'aria-label': S.detail.addSet }, h('option', { value: '' }, S.detail.addSet + ' …'));
  const updBox = h('div');
  const list = h('ul.mod-list');
  box.append(h('div.row', { style: { marginBottom: '6px' } }, h('div.grow', { style: { flex: '1 1 140px' } }, filter), updBtn, setSel), updBox, list);

  api.setsList().then((sets) => sets.forEach((s) => setSel.append(h('option', { value: s.id }, `${s.name} (${s.mods.length})`)))).catch(() => {});
  setSel.addEventListener('change', async () => {
    const id = setSel.value;
    setSel.value = '';
    if (!id) return;
    try { await api.setsApply(id, inst.id); toast(fmt(S.detail.setApplied, { name: setSel.querySelector(`option[value="${id}"]`).textContent })); } catch (e) { toastError(e); }
  });

  let mods = [];
  try { mods = await api.modsInstalled(inst.id); } catch (e) { toastError(e); }
  if (!alive()) return;

  const render = () => {
    clear(list);
    const q = filter.value.trim().toLowerCase();
    const shown = mods.filter((m) => !q || (m.name + m.file).toLowerCase().includes(q));
    if (!mods.length) { list.append(h('li.empty', h('strong', S.detail.noMods), S.detail.noModsHint)); return; }
    for (const m of shown) {
      const sw = h('input.switch', { type: 'checkbox', checked: m.enabled, 'aria-label': fmt(m.enabled ? S.detail.disable : S.detail.enable, { name: m.name }) });
      sw.addEventListener('change', async () => {
        try { await api.modsSetEnabled(inst.id, m.file, sw.checked); m.enabled = sw.checked; render(); list.querySelector(`[data-file="${CSS.escape(m.file)}"] .switch`)?.focus(); }
        catch (e) { sw.checked = !sw.checked; toastError(e); }
      });
      list.append(h('li.mod', { class: m.enabled ? '' : 'off', dataset: { file: m.file } },
        sw,
        h('span.mname', m.name),
        h('span.mmeta',
          h('span.num', m.version),
          sourceBadge(m.source),
          m.set ? h('span.badge', { title: fmt(S.detail.set, { name: m.set }) }, icon('layers', 11), m.set) : null,
          !m.enabled ? h('span', S.detail.disabled) : null,
          m.update ? h('span.badge.up', fmt(S.detail.updateTo, { v: m.update.version })) : null),
        h('span.acts',
          m.update ? h('button.btn.small', { on: { click: () => doUpdate([m.file]) }, 'aria-label': fmt(S.detail.updateTo, { v: m.update.version }) + ': ' + m.name }, icon('up', 13)) : null,
          h('button.btn.small.ghost', { 'aria-label': S.detail.remove + ': ' + m.name, title: S.detail.remove, on: { click: () => remove(m) } }, icon('trash', 13)))));
    }
  };

  const doUpdate = async (files) => {
    try { await api.modsUpdate(inst.id, files); } catch (e) { toastError(e); }
  };
  const remove = async (m) => {
    if (!(await confirmDialog(fmt(S.detail.removeConfirm, { name: m.name, inst: inst.name }), { danger: true, ok: S.detail.remove }))) return;
    try { await api.modsRemove(inst.id, m.file); } catch (e) { toastError(e); }
  };

  updBtn.addEventListener('click', async () => {
    updBtn.disabled = true;
    clear(updBox).append(h('p.muted.small', h('span.spinner'), ' ', S.detail.checking));
    try {
      const ups = await api.modsCheckUpdates(inst.id);
      clear(updBox);
      if (!ups.length) updBox.append(h('p.muted.small', icon('check', 13), ' ', S.detail.noUpdates));
      else updBox.append(h('div.callout.info', { style: { marginBottom: '6px' } },
        h('p', ups.map((u) => `${u.name} ${u.from} → ${u.to}`).join(', ')),
        h('button.btn.small.solid', { on: { click: () => doUpdate(ups.map((u) => u.file)) } }, icon('up', 13), fmt(S.detail.updateAll, { n: ups.length }))));
    } catch (e) { clear(updBox); toastError(e); }
    updBtn.disabled = false;
  });

  filter.addEventListener('input', render);
  render();
}

export function sourceBadge(source) {
  const label = { modrinth: 'Modrinth', curseforge: 'CurseForge', unknown: S.detail.unknownSource }[source] || source;
  return h('span.badge', { class: 'src-' + source }, label);
}

// ------------------------------------------------------------------ time capsule tab

async function renderCapsule(box, inst, alive) {
  const list = h('ol.snap-list', { reversed: true });
  box.append(
    h('p.muted.small', { style: { marginTop: 0, maxWidth: '62ch' } }, S.detail.capsuleHint),
    h('div.row', { style: { marginBottom: '10px' } }, h('button.btn.small', { on: { click: async () => { try { await api.snapshotCreate(inst.id, null); toast(S.detail.snapSaved); load(); } catch (e) { toastError(e); } } } }, icon('clock', 13), S.detail.snapNow)),
    list);
  const load = async () => {
    let snaps = [];
    try { snaps = await api.snapshotList(inst.id); } catch (e) { toastError(e); }
    if (!alive()) return;
    clear(list);
    if (!snaps.length) { list.append(h('li.empty', S.detail.noSnaps)); return; }
    for (const s of snaps) {
      list.append(h('li.snap',
        h('div.when', `${fmtDateTime(s.created)} (${fmtAgo(s.created)})`),
        h('div.why', s.reason),
        h('div.row.small.muted', fmt(S.detail.filesCount, { n: s.mods_count }), h('span', fmtBytes(s.size))),
        h('div.row', { style: { marginTop: '4px' } },
          h('button.btn.small', { on: { click: () => showDiff(inst, s) } }, icon('diff', 13), S.detail.diff),
          h('button.btn.small', { on: { click: () => restore(s) } }, icon('restore', 13), S.detail.restore))));
    }
  };
  const restore = async (s) => {
    if (!(await confirmDialog(fmt(S.detail.restoreConfirm, { when: fmtDateTime(s.created) }), { ok: S.detail.restore }))) return;
    try { await api.snapshotRestore(inst.id, s.id); toast(S.detail.restored); load(); refreshInstances(); } catch (e) { toastError(e); }
  };
  load();
}

async function showDiff(inst, s) {
  let d;
  try { d = await api.snapshotDiff(inst.id, s.id, null); } catch (e) { toastError(e); return; }
  const lines = [
    ...d.added.map((p) => h('div.add', '+ ' + p)),
    ...d.removed.map((p) => h('div.del', '− ' + p)),
    ...d.changed.map((c) => h('div.chg', `~ ${c.path}  (${c.summary})`)),
  ];
  openDialog({
    title: S.detail.diffTitle,
    body: h('div', h('p.muted', { style: { margin: '0 0 8px' } }, fmt(S.detail.diffSince, { when: fmtDateTime(s.created) }) + ': ' + s.reason),
      h('div.diff', { tabindex: 0 }, lines.length ? lines : h('div', S.detail.diffEmpty))),
    footer: (close) => [
      h('button.btn', { on: { click: () => close() } }, S.common.close),
      h('button.btn.solid', { on: { click: async () => { close(); try { await api.snapshotRestore(inst.id, s.id); toast(S.detail.restored); } catch (e) { toastError(e); } } } }, icon('restore', 14), S.detail.restore),
    ],
  });
}

// ------------------------------------------------------------------ settings tab

async function renderSettings(box, inst) {
  const name = h('input', { type: 'text', value: inst.name });
  const group = h('input', { type: 'text', value: inst.group || '' });
  const java = h('select', h('option', { value: '' }, S.detail.javaAuto));
  const memOut = h('output.num', fmtBytes(inst.memory_mb * 1024 * 1024));
  const mem = h('input', { type: 'range', min: 1024, max: 16384, step: 512, value: inst.memory_mb, 'aria-label': S.detail.memory });
  mem.addEventListener('input', () => { memOut.textContent = fmtBytes(mem.value * 1024 * 1024); });
  const jvm = h('textarea', { rows: 2, spellcheck: false }, inst.jvm_args || '');
  const look = h('select', h('option', { value: '' }, S.detail.lookNone),
    allThemes().map((t) => h('option', { value: t.id, selected: inst.look === t.id }, t.name)));
  api.javaList().then((list) => list.forEach((j) => java.append(h('option', { value: j.path, selected: inst.java === j.path }, `Java ${j.version} (${j.vendor})`)))).catch(() => {});

  const save = async () => {
    try {
      await api.instanceUpdate(inst.id, { name: name.value.trim() || inst.name, group: group.value.trim() || null, java: java.value || null, memory_mb: Number(mem.value), jvm_args: jvm.value.trim(), look: look.value || null });
      await refreshInstances();
      toast(S.detail.saved);
    } catch (e) { toastError(e); }
  };
  const del = async () => {
    if (!(await confirmDialog(fmt(S.detail.deleteConfirm, { name: inst.name }), { danger: true, ok: S.detail.delete }))) return;
    try { await api.instanceDelete(inst.id); toast(fmt(S.detail.deleted, { name: inst.name })); } catch (e) { toastError(e); }
  };
  box.append(h('form', { on: { submit: (e) => { e.preventDefault(); save(); } } },
    h('div.settings-grid',
      h('label.field', S.detail.name, name),
      h('label.field', S.detail.group, group),
      h('label.field', S.detail.java, java),
      h('label.field', h('span', S.detail.memory, ' ', memOut), mem),
      h('label.field.wide', S.detail.jvmArgs, jvm),
      h('label.field', S.detail.lookLabel, look)),
    h('div.row', { style: { marginTop: '12px' } },
      h('button.btn.solid', { type: 'submit' }, S.detail.save),
      h('span.grow'),
      h('button.btn.danger', { type: 'button', on: { click: del } }, icon('trash', 13), S.detail.delete))));
}
