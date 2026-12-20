// Built-in layouts (in peg units). The user's layouts are stored by the backend (layouts/*.json).
import { S } from './strings.js';

export const LAYOUT_FORMAT = 'craftbert-layout/1';

export function builtinLayouts() {
  return [
    {
      format: LAYOUT_FORMAT, id: 'alltag', name: S.layouts.alltag, builtin: true,
      panels: [
        { type: 'instances', x: 1, y: 1, w: 15, h: 17 },
        { type: 'detail', x: 16, y: 1, w: 22, h: 17 },
        { type: 'account', x: 38, y: 1, w: 15, h: 11 },
        { type: 'downloads', x: 38, y: 12, w: 15, h: 6 },
        { type: 'console', x: 1, y: 18, w: 37, h: 12 },
      ],
      shadows: [{ type: 'stats', x: 38, y: 18, w: 15, h: 12 }],
    },
    {
      format: LAYOUT_FORMAT, id: 'basteln', name: S.layouts.basteln, builtin: true,
      panels: [
        { type: 'instances', x: 1, y: 1, w: 13, h: 14 },
        { type: 'browser', x: 14, y: 1, w: 24, h: 22 },
        { type: 'detail', x: 38, y: 1, w: 18, h: 22 },
        { type: 'downloads', x: 1, y: 15, w: 13, h: 8 },
        { type: 'console', x: 1, y: 23, w: 37, h: 10 },
        { type: 'paint', x: 38, y: 23, w: 18, h: 10 },
      ],
      shadows: [],
    },
    {
      format: LAYOUT_FORMAT, id: 'kompakt', name: S.layouts.kompakt, builtin: true,
      panels: [
        { type: 'instances', x: 1, y: 1, w: 14, h: 14 },
        { type: 'console', x: 15, y: 1, w: 20, h: 14 },
      ],
      shadows: [{ type: 'account', x: 1, y: 15, w: 14, h: 8 }],
    },
  ];
}

/** Validate an imported layout. Throws with a German message. */
export function validateLayout(obj) {
  if (!obj || typeof obj !== 'object') throw new Error('kein Objekt');
  if (obj.format && obj.format !== LAYOUT_FORMAT) throw new Error(`unbekanntes Format ${obj.format}`);
  if (!Array.isArray(obj.panels)) throw new Error('„panels“ fehlt');
  for (const p of [...obj.panels, ...(obj.shadows || [])]) {
    if (typeof p.type !== 'string') throw new Error('Panel ohne „type“');
    for (const k of ['x', 'y', 'w', 'h']) if (!Number.isInteger(p[k]) || p[k] < 0 || p[k] > 400) throw new Error(`ungültiges ${k} bei ${p.type}`);
  }
  return {
    format: LAYOUT_FORMAT,
    id: String(obj.id || 'brett').replace(/[^\w-]/g, '').slice(0, 40) || 'brett',
    name: String(obj.name || 'Importiert').slice(0, 60),
    panels: obj.panels.map(({ type, x, y, w, h }) => ({ type, x, y, w, h })),
    shadows: (obj.shadows || []).map(({ type, x, y, w, h }) => ({ type, x, y, w, h })),
  };
}
