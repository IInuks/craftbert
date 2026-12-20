// Panel + command registries (shared by built-ins and plugins).
import { bus } from './store.js';

const panels = new Map();
const commands = new Map();
const providers = [];

/**
 * Panel definition:
 *  { type, title, hint, icon, tape (index into theme tapes or CSS color),
 *    size: {w,h}, min: {w,h}, flush (body without padding),
 *    mount(body, ctx) -> cleanup?   ctx = { headExtra, setTitle(text), panel, type } ,
 *    plugin? }
 */
export function registerPanel(def) {
  panels.set(def.type, { size: { w: 14, h: 12 }, min: { w: 8, h: 6 }, icon: 'box', tape: 0, ...def });
  bus.emit('panels_changed');
}
export const getPanel = (type) => panels.get(type);
export const allPanels = () => [...panels.values()];

/** Static command: { id, title, group, keywords?, icon?, run(), when?() } */
export function registerCommand(cmd) { commands.set(cmd.id, cmd); }
export function unregisterCommand(id) { commands.delete(id); }
/** Dynamic provider: (query) => command[] (re-evaluated on every palette keystroke). */
export function registerProvider(fn) { providers.push(fn); }

export function listCommands(query) {
  const out = [...commands.values()].filter((c) => !c.when || c.when());
  for (const p of providers) {
    try { out.push(...p(query)); } catch (e) { console.warn('command provider failed', e); }
  }
  return out;
}

export function tapeColor(def) {
  if (def?.tape == null) return 'var(--tape-0)';
  return typeof def.tape === 'number' ? `var(--tape-${def.tape})` : def.tape;
}
