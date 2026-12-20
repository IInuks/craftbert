// Plugin host. A plugin = plugins/<id>/plugin.toml + plugin.js (ES module exporting activate(api)).
// Permissions in plugin.toml gate every API call. This is a capability gate, not a sandbox:
// plugins run in the same page, so only install plugins you trust (see docs/UI.md).
import { api } from './api.js';
import { store } from './store.js';
import { S } from './strings.js';
import { fmt, h } from './util.js';
import { toast } from './ui.js';
import { registerPanel, registerCommand } from './registry.js';
import { registerPluginTheme } from './theme.js';
import { icon, sigil } from './icons.js';
import { hangUp } from './board.js';

export const PERMISSIONS = {
  'ui.panel': 'eigene Panels',
  'ui.command': 'Befehle in der Palette',
  'ui.theme': 'Themes mitbringen',
  'ui.notify': 'Hinweise anzeigen',
  'instances.read': 'Instanzen lesen',
  'instances.launch': 'Instanzen starten',
  'hooks.launch': 'vor Start / nach Ende eingreifen',
  'hooks.mods': 'von Mod-Installationen erfahren',
  'shell.open': 'Links öffnen',
};
const HOOK_PERM = { beforeLaunch: 'hooks.launch', afterExit: 'hooks.launch', modInstalled: 'hooks.mods' };
const HOOK_TIMEOUT = 3000;

const loaded = new Map(); // id -> { manifest, hooks: {event: [fn]} }

export function loadedPlugins() { return [...loaded.values()]; }

export async function loadPlugins() {
  let list = [];
  try { list = await api.pluginList(); } catch (e) { console.warn('plugin_list failed', e); return; }
  for (const p of list) {
    if (!p.enabled) continue;
    const manifest = { name: p.id, permissions: [], ...p.manifest };
    const rec = { id: p.id, manifest, hooks: {} };
    loaded.set(p.id, rec);
    try {
      const mod = await import(p.entry_url);
      const activate = mod.activate || mod.default;
      if (typeof activate !== 'function') throw new Error('plugin.js exportiert keine activate()-Funktion');
      await activate(makeApi(rec));
    } catch (e) {
      console.error('plugin', p.id, e);
      toast(fmt(S.plugins.failed, { name: manifest.name, msg: e.message }), { kind: 'error' });
      loaded.delete(p.id);
    }
  }
}

function makeApi(rec) {
  const { manifest } = rec;
  const perms = new Set(manifest.permissions || []);
  const need = (perm) => {
    if (perms.has(perm)) return;
    const msg = fmt(S.plugins.denied, { name: manifest.name, perm });
    toast(msg, { kind: 'error' });
    throw new Error(msg);
  };
  const pub = (i) => ({ id: i.id, name: i.name, mc_version: i.mc_version, loader: { ...i.loader }, status: i.status, playtime_s: i.playtime_s, last_played: i.last_played, group: i.group, mod_count: i.mod_count });
  let storageCache = null;

  return Object.freeze({
    id: rec.id,
    manifest: Object.freeze({ ...manifest }),
    version: '1',
    /** Helpers so plugins can build UI that matches the theme without importing app modules. */
    ui: Object.freeze({ h, icon, sigil }),

    registerPanel(def) {
      need('ui.panel');
      if (!def?.id || typeof def.mount !== 'function') throw new Error('registerPanel braucht id und mount()');
      registerPanel({
        type: `plugin:${rec.id}/${def.id}`, title: def.title || def.id, hint: def.hint || manifest.description || '',
        icon: def.icon || 'box', tape: def.tape ?? 6, size: def.size || { w: 12, h: 10 }, min: def.min || { w: 6, h: 5 },
        plugin: manifest.name, mount: def.mount,
      });
    },
    showPanel(id) { need('ui.panel'); hangUp(`plugin:${rec.id}/${id}`); },
    registerCommand(cmd) {
      need('ui.command');
      if (!cmd?.id || typeof cmd.run !== 'function') throw new Error('registerCommand braucht id und run()');
      registerCommand({ id: `plugin:${rec.id}/${cmd.id}`, title: cmd.title || cmd.id, group: 'plugin', keywords: cmd.keywords || '', icon: cmd.icon || 'box', run: cmd.run });
    },
    registerTheme(theme) {
      need('ui.theme');
      if (!theme?.id) throw new Error('registerTheme braucht eine id');
      registerPluginTheme({ ...theme, id: `${rec.id}.${theme.id}` }, manifest.name);
    },
    on(event, fn) {
      const perm = HOOK_PERM[event];
      if (!perm) throw new Error(`Unbekanntes Ereignis ${event}. Erlaubt: ${Object.keys(HOOK_PERM).join(', ')}`);
      need(perm);
      (rec.hooks[event] ||= []).push(fn);
      return () => { rec.hooks[event] = rec.hooks[event].filter((f) => f !== fn); };
    },
    instances: Object.freeze({
      list() { need('instances.read'); return store.get('instances').map(pub); },
      selected() { need('instances.read'); const i = store.selected(); return i ? pub(i) : null; },
      subscribe(fn) { need('instances.read'); return store.sub('instances', (l) => fn(l.map(pub))); },
    }),
    async launch(id) { need('instances.launch'); const { startInstance } = await import('./actions.js'); return startInstance(id); },
    notify(text, kind = 'info') { need('ui.notify'); toast(`${manifest.name}: ${text}`, { kind }); },
    openUrl(url) { need('shell.open'); return api.openUrl(String(url)); },
    storage: Object.freeze({
      async get(key) { storageCache ??= await api.pluginStorageGet(rec.id); return key == null ? { ...storageCache } : storageCache[key]; },
      async set(key, value) { storageCache ??= await api.pluginStorageGet(rec.id); storageCache[key] = value; await api.pluginStorageSet(rec.id, storageCache); },
    }),
  });
}

/**
 * Run a hook in every plugin. beforeLaunch handlers may return {cancel: true, reason} (or false)
 * to stop the launch. Each handler gets HOOK_TIMEOUT ms. Returns {cancelled, reason, plugin}.
 */
export async function emitHook(event, payload) {
  for (const rec of loaded.values()) {
    for (const fn of rec.hooks[event] || []) {
      try {
        const r = await Promise.race([
          Promise.resolve(fn(structuredClone(payload))),
          new Promise((_, rej) => setTimeout(() => rej(new Error('Zeitlimit überschritten')), HOOK_TIMEOUT)),
        ]);
        if (event === 'beforeLaunch' && (r === false || r?.cancel)) {
          return { cancelled: true, reason: r?.reason || '–', plugin: rec.manifest.name };
        }
      } catch (e) {
        toast(fmt(S.plugins.hookError, { name: rec.manifest.name, hook: event, msg: e.message }), { kind: 'error' });
      }
    }
  }
  return { cancelled: false };
}
