// Cross-panel actions: start/stop with pre-launch check and plugin hooks, crash handling.
import { api, on } from './api.js';
import { store, bus, select } from './store.js';
import { S } from './strings.js';
import { h, fmt, fmtDuration } from './util.js';
import { icon } from './icons.js';
import { toast, toastError, openDialog } from './ui.js';
import { emitHook } from './plugins.js';
import { hangUp } from './board.js';

const starting = new Set();

export function isStarting(id) { return starting.has(id); }

export async function startInstance(id = store.get('selectedId')) {
  const inst = store.get('instances').find((i) => i.id === id);
  if (!inst || starting.has(id)) return;
  if (inst.status === 'running') { toast(fmt(S.instances.started, { name: inst.name })); return; }
  starting.add(id);
  bus.emit('starting', id);
  try {
    const check = await api.prelaunchCheck(id);
    const shown = check.issues.filter((i) => i.level !== 'info');
    if (shown.length) {
      const go = await openDialog({
        title: S.check.title + ': ' + inst.name,
        body: h('div', { style: { display: 'grid', gap: '8px' } },
          check.issues.map((i) => h('div.callout', { class: i.level === 'error' ? 'danger' : i.level === 'info' ? 'info' : '' }, i.text)),
          !check.ok ? h('p.muted', { style: { margin: 0 } }, S.check.errorsBlock) : null),
        footer: (close) => [
          h('button.btn', { on: { click: () => close(false) } }, S.check.cancel),
          check.ok ? h('button.start', { on: { click: () => close(true) } }, icon('play', 14), S.check.startAnyway) : null,
        ],
      });
      if (!go) return;
    }
    const hook = await emitHook('beforeLaunch', { instance: { id: inst.id, name: inst.name, mc_version: inst.mc_version, loader: inst.loader, memory_mb: inst.memory_mb, mod_count: inst.mod_count } });
    if (hook.cancelled) { toast(fmt(S.plugins.cancelled, { name: hook.plugin, reason: hook.reason }), { kind: 'error' }); return; }
    store.get('crashes')[id] = null;
    bus.emit('crash', { id, analysis: null });
    await api.instanceLaunch(id, store.get('accounts').active);
    toast(fmt(S.instances.started, { name: inst.name }));
  } catch (e) {
    if (e.code === 'no_account' || e.code === 'auth_expired') {
      toast(e.message, { kind: 'error', action: { label: S.panels.account, run: () => hangUp('account') } });
    } else toastError(e);
  } finally {
    starting.delete(id);
    bus.emit('starting', null);
  }
}

export async function stopInstance(id = store.get('selectedId')) {
  try { await api.instanceKill(id); } catch (e) { toastError(e); }
}

export function initActions() {
  on('instance_exit', async ({ id, crashed, session_s }) => {
    const inst = store.get('instances').find((i) => i.id === id);
    const name = inst?.name || id;
    emitHook('afterExit', { instance: { id, name }, crashed, session_s });
    if (!crashed) { toast(fmt(S.instances.stopped, { name, t: fmtDuration(session_s) })); return; }
    let analysis = null;
    try { analysis = await api.crashAnalyze(id); } catch { /* analyzer optional */ }
    store.get('crashes')[id] = analysis || { suspect: null };
    bus.emit('crash', { id, analysis });
    toast(fmt(S.instances.crashed, { name }), {
      kind: 'error',
      action: { label: S.instances.openConsole, run: () => { select(id); hangUp('console'); } },
    });
  });
  on('mods_changed', (p) => { if (p.installed?.length) emitHook('modInstalled', { instance_id: p.instance_id, mods: p.installed }); });
}
