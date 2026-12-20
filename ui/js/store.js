// Tiny reactive store + UI event bus. Panels subscribe to keys they care about.
import { api, on } from './api.js';

const state = {
  instances: [],
  selectedId: null,
  accounts: { active: null, accounts: [] },
  settings: {},
  jobs: [],
  logs: {},       // instance_id -> [lines]
  crashes: {},    // instance_id -> analysis
};
const subs = new Map();

export const store = {
  get: (k) => state[k],
  set(k, v) { state[k] = v; (subs.get(k) || []).slice().forEach((f) => f(v)); (subs.get('*') || []).forEach((f) => f(k, v)); },
  sub(k, f) {
    if (!subs.has(k)) subs.set(k, []);
    subs.get(k).push(f);
    return () => subs.set(k, subs.get(k).filter((x) => x !== f));
  },
  selected() { return state.instances.find((i) => i.id === state.selectedId) || null; },
};

// UI-local event bus (panel focus requests, theme changes, ...).
const busSubs = new Map();
export const bus = {
  on(ev, f) { if (!busSubs.has(ev)) busSubs.set(ev, []); busSubs.get(ev).push(f); return () => busSubs.set(ev, busSubs.get(ev).filter((x) => x !== f)); },
  emit(ev, p) { (busSubs.get(ev) || []).slice().forEach((f) => f(p)); },
};

export async function refreshInstances() {
  const list = await api.instanceList();
  store.set('instances', list);
  if (!list.some((i) => i.id === state.selectedId)) select(list[0]?.id || null);
}
export async function refreshAccounts() { store.set('accounts', await api.authAccounts()); }
export async function refreshSettings() { store.set('settings', await api.settingsGet()); }

export function select(id) {
  if (state.selectedId === id) return;
  store.set('selectedId', id);
  api.uiStateSet({ selected: id }).catch(() => {});
}

const LOG_MAX = 2000;

export async function initStore() {
  const ui = await api.uiStateGet().catch(() => ({}));
  await Promise.all([refreshInstances(), refreshAccounts(), refreshSettings()]);
  if (ui.selected && state.instances.some((i) => i.id === ui.selected)) store.set('selectedId', ui.selected);
  store.set('jobs', await api.jobsList());

  on('instances_changed', () => refreshInstances());
  on('accounts_changed', () => refreshAccounts());
  on('instance_state', ({ id, status }) => {
    store.set('instances', state.instances.map((i) => (i.id === id ? { ...i, status } : i)));
  });
  on('job_progress', (job) => {
    const jobs = state.jobs.filter((j) => j.id !== job.id);
    jobs.unshift(job);
    store.set('jobs', jobs.slice(0, 40));
  });
  on('log_line', (line) => {
    const l = (state.logs[line.instance_id] ||= []);
    l.push(line);
    if (l.length > LOG_MAX) l.splice(0, l.length - LOG_MAX);
    bus.emit('log_line', line);
  });
}
