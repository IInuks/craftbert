// Small DOM + formatting helpers shared by every module.

/**
 * h('div.cls.other#id', {attr: v, on: {click: fn}, style: {...}}, ...children)
 * Children may be strings, nodes, arrays, null/false (skipped).
 */
export function h(sel, props, ...children) {
  if (props && (props instanceof Node || typeof props !== 'object' || Array.isArray(props))) {
    children.unshift(props);
    props = null;
  }
  const m = sel.match(/^([a-z0-9-]+)?((?:[.#][\w-]+)*)$/i);
  const el = document.createElement((m && m[1]) || 'div');
  if (m && m[2]) {
    for (const part of m[2].match(/[.#][\w-]+/g)) {
      if (part[0] === '.') el.classList.add(part.slice(1));
      else el.id = part.slice(1);
    }
  }
  if (props) {
    for (const [k, v] of Object.entries(props)) {
      if (v == null || v === false) continue;
      if (k === 'on') for (const [ev, fn] of Object.entries(v)) el.addEventListener(ev, fn);
      else if (k === 'style' && typeof v === 'object') {
        for (const [sk, sv] of Object.entries(v)) {
          if (sv == null) continue;
          if (sk.startsWith('--')) el.style.setProperty(sk, sv);
          else el.style[sk] = sv;
        }
      }
      else if (k === 'dataset') Object.assign(el.dataset, v);
      else if (k === 'html') el.innerHTML = v;
      else if (k === 'class') el.className += ' ' + v;
      else if (k in el && typeof v !== 'string' && k !== 'list') el[k] = v;
      else if (k === 'value' || k === 'checked' || k === 'disabled' || k === 'selected') el[k] = v;
      else el.setAttribute(k, v === true ? '' : v);
    }
  }
  append(el, children);
  return el;
}

function append(el, children) {
  for (const c of children) {
    if (c == null || c === false || c === true) continue;
    if (Array.isArray(c)) append(el, c);
    else el.append(c instanceof Node ? c : String(c));
  }
}

export function clear(el) { while (el.firstChild) el.firstChild.remove(); return el; }

export const $ = (s, r = document) => r.querySelector(s);
export const $$ = (s, r = document) => [...r.querySelectorAll(s)];

export function debounce(fn, ms = 200) {
  let t;
  return (...a) => { clearTimeout(t); t = setTimeout(() => fn(...a), ms); };
}

export const clamp = (v, a, b) => Math.max(a, Math.min(b, v));

export function hash(str) {
  let x = 2166136261;
  for (let i = 0; i < str.length; i++) { x ^= str.charCodeAt(i); x = Math.imul(x, 16777619); }
  return x >>> 0;
}

export function uid(prefix = 'id') {
  return prefix + '-' + Math.random().toString(36).slice(2, 9);
}

// ---------- formatting (German) ----------

const nf = new Intl.NumberFormat('de-DE');
export const fmtNum = (n) => nf.format(n);

export function fmtCompact(n) {
  if (n >= 1e6) return nf.format(Math.round(n / 1e5) / 10) + ' Mio.';
  if (n >= 1e3) return nf.format(Math.round(n / 100) / 10) + ' Tsd.';
  return nf.format(n);
}

export function fmtBytes(b) {
  if (b == null) return '–';
  const u = ['B', 'KB', 'MB', 'GB'];
  let i = 0;
  while (b >= 1024 && i < u.length - 1) { b /= 1024; i++; }
  return nf.format(Math.round(b * (i ? 10 : 1)) / (i ? 10 : 1)) + ' ' + u[i];
}

export function fmtDuration(s) {
  s = Math.round(s || 0);
  if (s < 60) return s + ' s';
  const m = Math.floor(s / 60);
  if (m < 60) return m + ' min';
  const hh = Math.floor(m / 60);
  const mm = m % 60;
  return mm ? `${hh} h ${mm} min` : `${hh} h`;
}

const rtf = new Intl.RelativeTimeFormat('de-DE', { numeric: 'auto' });
export function fmtAgo(iso) {
  if (!iso) return 'nie';
  const d = (new Date(iso).getTime() - Date.now()) / 1000;
  const a = Math.abs(d);
  if (a < 60) return rtf.format(Math.round(d), 'second');
  if (a < 3600) return rtf.format(Math.round(d / 60), 'minute');
  if (a < 86400) return rtf.format(Math.round(d / 3600), 'hour');
  if (a < 86400 * 30) return rtf.format(Math.round(d / 86400), 'day');
  return new Date(iso).toLocaleDateString('de-DE');
}

export function fmtDate(iso) {
  return new Date(iso).toLocaleDateString('de-DE', { day: 'numeric', month: 'short', year: 'numeric' });
}
export function fmtDateTime(iso) {
  return new Date(iso).toLocaleString('de-DE', { day: 'numeric', month: 'short', hour: '2-digit', minute: '2-digit' });
}

/** Simple {name} template replacement. */
export function fmt(str, vars = {}) {
  return str.replace(/\{(\w+)\}/g, (_, k) => (vars[k] ?? `{${k}}`));
}

/** Download a text blob as a file (browser side of export). */
export function downloadText(name, text, type = 'application/json') {
  // Tauri: the webview has no download manager → native save dialog via the backend.
  const T = window.__TAURI__;
  if (T?.core) {
    T.core.invoke('save_file', { name, content: text }).catch((e) => { if (e?.code !== 'cancelled') console.error('save_file', e); });
    return;
  }
  const a = h('a', { href: URL.createObjectURL(new Blob([text], { type })), download: name });
  document.body.append(a);
  a.click();
  setTimeout(() => { URL.revokeObjectURL(a.href); a.remove(); }, 500);
}

/** Ask the user for a file, returns its text (or null). */
export function pickFileText(accept = '.json') {
  return new Promise((res) => {
    const inp = h('input', { type: 'file', accept, style: { display: 'none' } });
    inp.addEventListener('change', async () => {
      const f = inp.files[0];
      inp.remove();
      res(f ? { name: f.name, text: await f.text() } : null);
    });
    document.body.append(inp);
    inp.click();
  });
}

/** Very small TOML subset parser: key = "str" | 'str' | number | bool | [array], [section] tables. */
export function parseToml(src) {
  const out = {};
  let cur = out;
  for (let raw of src.split('\n')) {
    const line = raw.replace(/(^|\s)#.*$/, '').trim();
    if (!line) continue;
    const sec = line.match(/^\[([\w.-]+)\]$/);
    if (sec) { cur = out; for (const p of sec[1].split('.')) cur = cur[p] ??= {}; continue; }
    const kv = line.match(/^([\w-]+)\s*=\s*(.+)$/);
    if (!kv) continue;
    cur[kv[1]] = tomlValue(kv[2].trim());
  }
  return out;
}
function tomlValue(v) {
  if (v.startsWith('[')) {
    const inner = v.slice(1, v.lastIndexOf(']')).trim();
    if (!inner) return [];
    return inner.split(/,(?=(?:[^"]*"[^"]*")*[^"]*$)/).map((s) => s.trim()).filter(Boolean).map(tomlValue);
  }
  if (/^".*"$/.test(v) || /^'.*'$/.test(v)) return v.slice(1, -1).replace(/\\n/g, '\n').replace(/\\"/g, '"');
  if (v === 'true' || v === 'false') return v === 'true';
  if (!isNaN(Number(v))) return Number(v);
  return v;
}

/** Fuzzy subsequence match. Returns {score, idx[]} or null. */
export function fuzzy(query, text) {
  if (!query) return { score: 0, idx: [] };
  const q = query.toLowerCase();
  const t = text.toLowerCase();
  const sub = t.indexOf(q);
  if (sub >= 0) {
    // contiguous hit beats any scattered one; word starts rank higher
    const start = sub === 0 || /[\s:/\-_.„]/.test(t[sub - 1]);
    return { score: 100 + (start ? 30 : 0) - sub * 0.2, idx: [...q].map((_, i) => sub + i) };
  }
  let ti = 0, score = 0, last = -2;
  const idx = [];
  for (const ch of q) {
    if (ch === ' ') continue;
    const f = t.indexOf(ch, ti);
    if (f < 0) return null;
    idx.push(f);
    score += 1;
    if (f === last + 1) score += 4;                         // consecutive
    if (f === 0 || /[\s:/\-_.]/.test(t[f - 1])) score += 6; // word start
    score -= Math.min(f - ti, 6) * 0.3;                    // gap penalty
    last = f;
    ti = f + 1;
  }
  if (t.startsWith(q)) score += 10;
  return { score, idx };
}

export function highlight(text, idx) {
  if (!idx || !idx.length) return document.createTextNode(text);
  const set = new Set(idx);
  const frag = document.createDocumentFragment();
  let buf = '', mark = false;
  const flush = () => { if (!buf) return; frag.append(mark ? h('mark', buf) : buf); buf = ''; };
  [...text].forEach((c, i) => {
    const m = set.has(i);
    if (m !== mark) { flush(); mark = m; }
    buf += c;
  });
  flush();
  return frag;
}

export const prefersReducedMotion = () => matchMedia('(prefers-reduced-motion: reduce)').matches;
