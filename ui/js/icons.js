// Line icons drawn on a 16x16 grid, stroke = currentColor. Plus instance "sigils".
import { hash } from './util.js';

const P = {
  instances: 'M2 2h5v5H2zM9 2h5v5H9zM2 9h5v5H2zM9 9h5v5H9z',
  detail: 'M2 2h12v12H2zM2 5.5h12M5 8.5h6M5 11h4',
  search: 'M7 2.5a4.5 4.5 0 1 1 0 9 4.5 4.5 0 0 1 0-9zM10.3 10.3 14 14',
  download: 'M8 2v8M4.5 6.5 8 10l3.5-3.5M2.5 13.5h11',
  console: 'M2 2.5h12v11H2zM4.5 6l2.5 2-2.5 2M8.5 10.5h3',
  account: 'M8 2.5a2.8 2.8 0 1 1 0 5.6 2.8 2.8 0 0 1 0-5.6zM2.8 14c.6-2.8 2.7-4.2 5.2-4.2s4.6 1.4 5.2 4.2',
  news: 'M2.5 3h9v10.5h-9zM11.5 6H14v6a1.5 1.5 0 0 1-3 0M4.5 5.5h5M4.5 8h5M4.5 10.5h3',
  stats: 'M2 14h12M3.5 14V9M6.5 14V4M9.5 14V7M12.5 14V2',
  paint: 'M3 2.5h8v4H3zM11 4.5h2v4H7.5V11M6.5 11h2v3h-2z',
  play: 'M5 3l8 5-8 5z',
  stop: 'M4 4h8v8H4z',
  copy: 'M5.5 5.5h8v8h-8zM10.5 5.5v-3h-8v8h3',
  link: 'M6.5 9.5l3-3M7 4.5l1.3-1.3a2.6 2.6 0 0 1 3.7 3.7L10.5 8.3M9 11.5l-1.3 1.3a2.6 2.6 0 0 1-3.7-3.7L5.5 7.7',
  clock: 'M8 2a6 6 0 1 1 0 12A6 6 0 0 1 8 2zM8 4.5V8l2.5 1.5',
  branch: 'M4.5 2v12M4.5 9c0-2.5 7-1.5 7-5M11.5 4a1.5 1.5 0 1 0 0-.1M4.5 14',
  gear: 'M8 5.5a2.5 2.5 0 1 1 0 5 2.5 2.5 0 0 1 0-5zM8 1.5v2M8 12.5v2M1.5 8h2M12.5 8h2M3.4 3.4l1.4 1.4M11.2 11.2l1.4 1.4M3.4 12.6l1.4-1.4M11.2 4.8l1.4-1.4',
  plus: 'M8 3v10M3 8h10',
  x: 'M4 4l8 8M12 4l-8 8',
  up: 'M8 13V3M4 7l4-4 4 4',
  check: 'M3 8.5 6.5 12 13 4.5',
  warn: 'M8 2 14.5 13.5h-13zM8 6.5v3.5M8 11.8v.2',
  drawer: 'M1.5 9.5h13v4.5h-13zM1.5 9.5 3 3h10l1.5 6.5M6 12h4',
  pin: 'M6 2h4l-.5 4 2 2H4.5l2-2zM8 8v6',
  flame: 'M8 14c-2.8 0-4.5-1.8-4.5-4.2C3.5 7 6 5.5 6.5 2c2 1.4 2.4 3.2 2 4.6 1-.4 1.6-1.2 1.8-2.1 1.6 1.4 2.2 3 2.2 4.8C12.5 12 10.8 14 8 14z',
  folder: 'M1.5 3.5h5l1.5 1.5h6.5v8.5h-13z',
  upload: 'M8 10V2M4.5 5.5 8 2l3.5 3.5M2.5 13.5h11',
  trash: 'M2.5 4h11M6 4V2.5h4V4M4 4l.8 10h6.4L12 4',
  keyboard: 'M1.5 4h13v8h-13zM4 6.5h.5M6.5 6.5H7M9 6.5h.5M11.5 6.5h.5M4.5 9.5h7',
  layers: 'M8 2 14 5.5 8 9 2 5.5zM2 8.5 8 12l6-3.5M2 11.5 8 15l6-3.5',
  box: 'M2 4.5 8 2l6 2.5v7L8 14l-6-2.5zM2 4.5 8 7l6-2.5M8 7v7',
  restore: 'M3 8a5 5 0 1 0 1.5-3.5M3 2.5v3h3',
  diff: 'M5 2v8M2 5.5h6M8 13h6M11 9.5',
  menu: 'M2.5 4h11M2.5 8h11M2.5 12h11',
  prev: 'M10 3 5 8l5 5',
  next: 'M6 3l5 5-5 5',
  sun: 'M8 5a3 3 0 1 1 0 6 3 3 0 0 1 0-6zM8 1v1.5M8 13.5V15M1 8h1.5M13.5 8H15',
};

export function icon(name, size = 16) {
  const d = P[name] || P.box;
  const ns = 'http://www.w3.org/2000/svg';
  const svg = document.createElementNS(ns, 'svg');
  svg.setAttribute('viewBox', '0 0 16 16');
  svg.setAttribute('width', size);
  svg.setAttribute('height', size);
  svg.setAttribute('aria-hidden', 'true');
  svg.classList.add('ic');
  const p = document.createElementNS(ns, 'path');
  p.setAttribute('d', d);
  p.setAttribute('fill', name === 'play' || name === 'stop' || name === 'flame' ? 'currentColor' : 'none');
  p.setAttribute('stroke', 'currentColor');
  p.setAttribute('stroke-width', '1.4');
  p.setAttribute('stroke-linecap', 'round');
  p.setAttribute('stroke-linejoin', 'round');
  svg.append(p);
  return svg;
}

export const iconNames = Object.keys(P);

/**
 * Instance sigil: a symmetric 5x5 pixel mark derived from the instance id, so every
 * instance is recognisable without textures from the game.
 */
export function sigil(seed, size = 32, color) {
  const x = hash(seed);
  const hue = color ? null : x % 360;
  const fill = color || `oklch(0.58 0.12 ${hue})`;
  const ns = 'http://www.w3.org/2000/svg';
  const svg = document.createElementNS(ns, 'svg');
  svg.setAttribute('viewBox', '0 0 5 5');
  svg.setAttribute('width', size);
  svg.setAttribute('height', size);
  svg.setAttribute('shape-rendering', 'crispEdges');
  svg.setAttribute('aria-hidden', 'true');
  svg.classList.add('sigil');
  const bg = document.createElementNS(ns, 'rect');
  bg.setAttribute('width', 5); bg.setAttribute('height', 5);
  bg.setAttribute('class', 'sigil-bg');
  svg.append(bg);
  let bits = hash(seed + '#');
  for (let r = 0; r < 5; r++) {
    for (let c = 0; c < 3; c++) {
      const on = bits & 1;
      bits = bits >>> 1 || hash(seed + r + c);
      if (!on) continue;
      for (const cc of c === 2 ? [2] : [c, 4 - c]) {
        const px = document.createElementNS(ns, 'rect');
        px.setAttribute('x', cc); px.setAttribute('y', r);
        px.setAttribute('width', 1); px.setAttribute('height', 1);
        px.setAttribute('fill', fill);
        svg.append(px);
      }
    }
  }
  return svg;
}
