// App-level dialogs: new instance / modpack import, Ableger, settings, keyboard help.
import { h, clear, fmt, pickFileText } from './util.js';
import { icon } from './icons.js';
import { S } from './strings.js';
import { api, isTauri } from './api.js';
import { store, select, refreshInstances, refreshSettings } from './store.js';
import { toast, toastError, openDialog } from './ui.js';
import { loadedPlugins, PERMISSIONS } from './plugins.js';

// ------------------------------------------------------------------ new instance

export function openCreateDialog(initialTab = 'new') {
  let tab = initialTab;
  const name = h('input', { type: 'text', placeholder: S.create.namePh, autofocus: true });
  const snaps = h('input', { type: 'checkbox' });
  const version = h('select', { 'aria-label': S.create.version });
  const loaderVer = h('select', { 'aria-label': S.create.loaderVersion });
  const group = h('input', { type: 'text' });
  const loaders = ['vanilla', 'fabric', 'quilt', 'forge', 'neoforge'];
  const loaderPick = h('div.loader-pick', { role: 'radiogroup', 'aria-label': S.create.loader },
    loaders.map((l, i) => h('label', h('input', { type: 'radio', name: 'loader', value: l, checked: i === 1 }), S.loaders[l])));
  const loaderVerField = h('label.field', S.create.loaderVersion, loaderVer);

  const loadVersions = async () => {
    const list = await api.versionsList(snaps.checked).catch(() => []);
    clear(version).append(...list.map((v) => h('option', { value: v.id }, v.kind === 'release' ? v.id : `${v.id} (${v.kind === 'snapshot' ? 'Snapshot' : 'Beta'})`)));
    version.value = list.find((v) => v.kind === 'release')?.id || list[0]?.id;
    loadLoaderVersions();
  };
  const loader = () => loaderPick.querySelector('input:checked').value;
  const loadLoaderVersions = async () => {
    const l = loader();
    loaderVerField.hidden = l === 'vanilla';
    if (l === 'vanilla') return;
    const list = await api.loaderVersions(l, version.value).catch(() => []);
    clear(loaderVer).append(...list.map((v) => h('option', { value: v.version }, v.stable ? `${v.version} (${S.create.stable})` : v.version)));
  };
  snaps.addEventListener('change', loadVersions);
  version.addEventListener('change', loadLoaderVersions);
  loaderPick.addEventListener('change', loadLoaderVersions);
  loadVersions();

  const drop = h('div.dropzone',
    icon('box', 32), h('strong', S.create.dropTitle), h('span.small.muted', { style: { maxWidth: '46ch' } }, S.create.dropHint),
    h('div.row', { style: { justifyContent: 'center' } },
      h('button.btn', { type: 'button', on: { click: pickPack } }, S.create.pick),
      h('button.btn.ghost', { type: 'button', on: { click: pickRecipe } }, S.create.recipe)));
  drop.addEventListener('dragover', (e) => { e.preventDefault(); drop.classList.add('over'); });
  drop.addEventListener('dragleave', () => drop.classList.remove('over'));
  drop.addEventListener('drop', (e) => { e.preventDefault(); e.stopPropagation(); drop.classList.remove('over'); const f = e.dataTransfer.files[0]; if (f) importModpack({ name: f.name }).then((ok) => ok && closeFn?.()); });

  let closeFn = null;
  async function pickPack() {
    if (isTauri) {
      const path = await api.pickFile([{ name: 'Modpack', extensions: ['mrpack', 'zip'] }]);
      if (path && (await importModpack({ path }))) closeFn?.();
      return;
    }
    const inp = h('input', { type: 'file', accept: '.mrpack,.zip' });
    inp.addEventListener('change', async () => { if (inp.files[0] && (await importModpack({ name: inp.files[0].name }))) closeFn?.(); });
    inp.click();
  }
  async function pickRecipe() {
    const f = await pickFileText('.json');
    if (!f) return;
    try { const r = await api.recipeImport({ content: f.text, name: f.name }); select(r.instance.id); closeFn?.(); } catch (e) { toastError(e); }
  }

  const newForm = h('form', { id: 'create-form', style: { display: 'grid', gap: '12px' } },
    h('label.field', S.create.name, name),
    h('div.row', { style: { alignItems: 'end' } }, h('label.field.grow', S.create.version, version), h('label.row.small', snaps, S.create.snapshots)),
    h('div.field', h('span.small.muted', S.create.loader), loaderPick),
    h('div.settings-grid', loaderVerField, h('label.field', S.create.group, group)));

  const bodyBox = h('div');
  const tabs = h('div.tabs', { role: 'tablist', style: { margin: '0 0 4px' } });
  const renderTabs = () => {
    clear(tabs).append(
      h('button', { type: 'button', role: 'tab', 'aria-selected': String(tab === 'new'), on: { click: () => { tab = 'new'; renderTabs(); } } }, S.create.tabNew),
      h('button', { type: 'button', role: 'tab', 'aria-selected': String(tab === 'import'), on: { click: () => { tab = 'import'; renderTabs(); } } }, S.create.tabImport));
    clear(bodyBox).append(tab === 'new' ? newForm : drop);
    createBtn.hidden = tab !== 'new';
  };
  const createBtn = h('button.btn.solid', { type: 'submit', form: 'create-form' }, icon('plus', 14), S.create.create);
  newForm.addEventListener('submit', async (e) => {
    e.preventDefault();
    const nm = name.value.trim() || `${S.loaders[loader()]} ${version.value}`;
    try {
      const inst = await api.instanceCreate({ name: nm, mc_version: version.value, loader: { kind: loader(), version: loader() === 'vanilla' ? null : loaderVer.value }, group: group.value.trim() || null, icon: null });
      await refreshInstances();
      select(inst.id);
      toast(fmt(S.create.created, { name: nm }));
      closeFn?.();
    } catch (er) { toastError(er); }
  });
  tabs.style.setProperty('--tape', 'var(--tape-0)');
  renderTabs();
  return openDialog({
    title: S.create.title,
    body: (close) => { closeFn = close; return h('div', tabs, bodyBox); },
    footer: (close) => [h('button.btn', { type: 'button', on: { click: () => close() } }, S.common.cancel), createBtn],
  });
}

/** Import a modpack from {path} (Tauri) or {name} (browser mock). Returns true on start. */
export async function importModpack(source) {
  const n = source.path || source.name || '';
  if (!/\.(mrpack|zip)$/i.test(n)) { toast(fmt(S.create.badFile, { name: n.split('/').pop() }), { kind: 'error' }); return false; }
  try {
    const r = await api.modpackImport(source);
    await refreshInstances();
    select(r.instance.id);
    toast(fmt(S.create.importing, { name: r.instance.name }));
    return true;
  } catch (e) { toastError(e); return false; }
}

// ------------------------------------------------------------------ Ableger

export function openCloneDialog(inst) {
  const name = h('input', { type: 'text', value: `${inst.name} (Ableger)`, autofocus: true });
  const mode = h('div.loader-pick', { role: 'radiogroup', 'aria-label': S.detail.cloneMods },
    h('label', h('input', { type: 'radio', name: 'mm', value: 'link', checked: true }), S.detail.cloneLink),
    h('label', h('input', { type: 'radio', name: 'mm', value: 'copy' }), S.detail.cloneCopy));
  return openDialog({
    title: fmt(S.detail.cloneTitle, { name: inst.name }),
    body: h('div', { style: { display: 'grid', gap: '12px' } }, h('p', { style: { margin: 0, maxWidth: '60ch' } }, S.detail.cloneHint), h('label.field', S.detail.cloneName, name), h('div.field', h('span.small.muted', S.detail.cloneMods), mode)),
    footer: (close) => [
      h('button.btn', { on: { click: () => close() } }, S.common.cancel),
      h('button.btn.solid', { on: { click: async () => {
        try {
          const c = await api.instanceClone(inst.id, name.value.trim() || inst.name + ' (Ableger)', mode.querySelector('input:checked').value);
          await refreshInstances(); select(c.id); toast(fmt(S.detail.cloned, { name: c.name })); close();
        } catch (e) { toastError(e); }
      } } }, icon('branch', 14), S.detail.cloneDo),
    ],
  });
}

// ------------------------------------------------------------------ settings

export async function openSettingsDialog(focusKey) {
  const s = await api.settingsGet();
  const f = {
    data_dir: h('input', { type: 'text', value: s.data_dir }),
    curseforge_key: h('input', { type: 'password', value: s.curseforge_key || '', autocomplete: 'off' }),
    msa_client_id: h('input', { type: 'text', value: s.msa_client_id || '', spellcheck: false }),
    default_java: h('select', h('option', { value: '' }, S.detail.javaAuto)),
    default_memory_mb: h('input', { type: 'number', min: 1024, max: 65536, step: 512, value: s.default_memory_mb }),
    default_jvm_args: h('textarea', { rows: 2, spellcheck: false }, s.default_jvm_args || ''),
    instance_looks: h('input', { type: 'checkbox', checked: s.instance_looks !== false }),
    motion: h('select', Object.entries(S.settings.motions).map(([k, v]) => h('option', { value: k, selected: s.motion === k }, v))),
    close_on_launch: h('input', { type: 'checkbox', checked: !!s.close_on_launch }),
  };
  api.javaList().then((l) => l.forEach((j) => f.default_java.append(h('option', { value: j.path, selected: s.default_java === j.path }, `Java ${j.version} (${j.vendor})`)))).catch(() => {});
  const plugins = await api.pluginList().catch(() => []);
  const pluginRows = plugins.length ? plugins.map((p) => {
    const cb = h('input', { type: 'checkbox', checked: p.enabled });
    cb.addEventListener('change', () => api.pluginSetEnabled(p.id, cb.checked).then(() => toast(S.settings.reloadNote)).catch(toastError));
    const perms = (p.manifest.permissions || []).map((x) => PERMISSIONS[x] || x).join(', ');
    const live = loadedPlugins().some((l) => l.id === p.id);
    return h('label.row', { style: { alignItems: 'start', flexWrap: 'nowrap', padding: '4px 0' } }, cb,
      h('span', h('strong', p.manifest.name || p.id), ' ', h('span.small.muted', p.manifest.version || ''), live ? null : h('span.badge', { style: { marginLeft: '6px' } }, 'aus'),
        h('br'), h('span.small', p.manifest.description || ''), h('br'), h('span.small.muted', fmt(S.settings.pluginPerms, { perms: perms || '–' }))));
  }) : [h('p.muted', S.settings.pluginNone)];

  const save = async (close) => {
    try {
      await api.settingsSet({
        data_dir: f.data_dir.value.trim(), curseforge_key: f.curseforge_key.value.trim(), msa_client_id: f.msa_client_id.value.trim(),
        default_java: f.default_java.value || null, default_memory_mb: Number(f.default_memory_mb.value), default_jvm_args: f.default_jvm_args.value.trim(),
        instance_looks: f.instance_looks.checked, motion: f.motion.value, close_on_launch: f.close_on_launch.checked,
      });
      await refreshSettings();
      toast(S.settings.saved);
      close();
    } catch (e) { toastError(e); }
  };
  const p = openDialog({
    title: S.settings.title, wide: true,
    body: h('div', { style: { display: 'grid', gap: '14px' } },
      h('div.settings-grid',
        h('label.field.wide', S.settings.dataDir, f.data_dir),
        h('label.field', S.settings.cfKey, f.curseforge_key, h('span.small', S.settings.cfHint)),
        h('label.field', S.settings.msaId, f.msa_client_id, h('span.small', S.settings.msaHint)),
        h('label.field', S.settings.java, f.default_java),
        h('label.field', S.settings.memory + ' (MB)', f.default_memory_mb),
        h('label.field.wide', S.settings.jvm, f.default_jvm_args),
        h('label.field', S.settings.motion, f.motion),
        h('label.field', S.settings.language, h('select', { disabled: true }, h('option', S.settings.languageLater))),
        h('label.row.wide', f.instance_looks, S.settings.looks),
        h('label.row.wide', f.close_on_launch, S.settings.closeOnLaunch)),
      h('div', h('h3', S.settings.plugins), pluginRows)),
    footer: (close) => [h('button.btn', { on: { click: () => close() } }, S.settings.cancel), h('button.btn.solid', { on: { click: () => save(close) } }, S.settings.save)],
  });
  if (focusKey && f[focusKey]) setTimeout(() => f[focusKey].focus(), 30);
  return p;
}

// ------------------------------------------------------------------ keyboard help

export function openKeysDialog() {
  return openDialog({
    title: S.keys.title,
    body: h('dl.keys', S.keys.list.map(([k, v]) => [h('dt', h('kbd', k)), h('dd', v)])),
    footer: (close) => [h('button.btn.solid', { on: { click: () => close() } }, S.common.close)],
  });
}

void store;
