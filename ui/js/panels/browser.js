import { h, clear, fmt, fmtCompact, fmtAgo, fmtNum, debounce } from '../util.js';
import { icon } from '../icons.js';
import { S } from '../strings.js';
import { api, on } from '../api.js';
import { store, bus } from '../store.js';
import { toast, toastError, openDialog } from '../ui.js';
import { sourceBadge } from './detail.js';
import { openSettingsDialog } from '../dialogs.js';

const LIMIT = 20;

export default {
  type: 'browser',
  title: S.panels.browser,
  hint: S.panelHints.browser,
  icon: 'search',
  tape: 2,
  size: { w: 24, h: 20 },
  min: { w: 12, h: 10 },
  mount(body) {
    const q = h('input', { type: 'search', placeholder: S.browser.placeholder, 'aria-label': S.browser.placeholder });
    const kind = h('select', { 'aria-label': S.browser.kind }, Object.entries(S.browser.kinds).map(([k, v]) => h('option', { value: k }, v)));
    const sort = h('select', { 'aria-label': S.browser.sort }, Object.entries(S.browser.sorts).map(([k, v]) => h('option', { value: k }, v)));
    const source = h('select', { 'aria-label': S.browser.source },
      h('option', { value: '' }, S.browser.sourceAll), h('option', { value: 'modrinth' }, 'Modrinth'), h('option', { value: 'curseforge' }, 'CurseForge'));
    const forInst = h('select', { 'aria-label': S.browser.forInst });
    const status = h('div', { role: 'status', 'aria-live': 'polite', class: 'small muted', style: { margin: '2px 0 6px' } });
    const results = h('ul.hits');
    const prev = h('button.btn.small', { type: 'button', 'aria-label': S.browser.prevPage, title: S.browser.prevPage }, icon('prev', 14), h('span', S.browser.prev));
    const next = h('button.btn.small', { type: 'button', 'aria-label': S.browser.nextPage, title: S.browser.nextPage }, h('span', S.browser.next), icon('next', 14));
    const pageLbl = h('span.pager-n', { 'aria-live': 'polite' });
    const pager = h('nav.pager', { 'aria-label': S.browser.pages, hidden: true }, prev, pageLbl, next);
    body.append(h('div.search-bar', q, kind, sort, source, forInst), status, results, pager);

    const fillInst = () => {
      const sel = forInst.value || store.get('selectedId');
      clear(forInst).append(h('option', { value: '' }, S.browser.anyInst),
        ...store.get('instances').filter((i) => i.loader.kind !== 'vanilla').map((i) => h('option', { value: i.id, selected: i.id === sel }, fmt(S.browser.forInst, { name: i.name }))));
    };
    const targetId = () => forInst.value || store.get('selectedId');

    // Project ids already installed in the target instance (to mark rows).
    let installedIds = new Set();
    let installedFor = null;
    const refreshInstalled = async () => {
      const id = targetId();
      installedFor = id;
      if (!id) { installedIds = new Set(); refreshRows(); return; }
      try {
        const list = await api.modsInstalled(id);
        if (installedFor !== id) return;
        installedIds = new Set(list.map((m) => m.project_id).filter(Boolean));
      } catch { installedIds = new Set(); }
      refreshRows();
    };
    const isInstalled = (hit) => hit.sources.some((s) => installedIds.has(s.project_id));

    // Rows re-render their install button when jobs or the installed list change.
    let rowUpdaters = [];
    const refreshRows = () => rowUpdaters.forEach((f) => f());
    const ctx = { targetId, isInstalled };

    let seq = 0;
    let offset = 0;
    const search = async ({ keepPage = false, focusPager = null } = {}) => {
      const my = ++seq;
      if (!keepPage) offset = 0;
      const inst = store.get('instances').find((i) => i.id === forInst.value);
      const text = q.value.trim();
      // Empty search = browse popular content: relevance means nothing without a query.
      const sortBy = !text && sort.value === 'relevance' ? 'downloads' : sort.value;
      const filter = { kind: kind.value, sort: sortBy, sources: source.value ? [source.value] : [], mc_version: inst?.mc_version || null, loader: inst?.loader.kind || null, offset, limit: LIMIT };
      clear(status).append(h('span.spinner'), ' ', S.common.loading);
      prev.disabled = true; next.disabled = true;
      let res;
      try { res = await api.modsSearch(text, filter); } catch (e) {
        if (my === seq) { clear(status).append(fmt(S.browser.error, { msg: e.message })); updatePager(null); }
        return;
      }
      if (my !== seq) return;
      const pages = res.pages ?? Math.ceil((res.total || 0) / LIMIT);
      const head = text
        ? fmt(S.browser.results, { n: fmtNum(res.total) })
        : fmt(S.browser.popular, { for: inst ? fmt(S.browser.popularFor, { loader: loaderName(inst.loader.kind), mc: inst.mc_version }) : '' });
      clear(status).append(head);
      if (res.sources_disabled?.includes('curseforge')) {
        status.append(' · ', h('span', S.browser.cfOff), ' ', h('button.btn.small.ghost', { on: { click: () => openSettingsDialog('curseforge_key') } }, S.browser.cfSet));
      }
      clear(results);
      rowUpdaters = [];
      if (!res.hits.length) {
        results.append(h('li.empty', h('strong', text ? fmt(S.browser.empty, { q: text }) : S.browser.start), S.browser.emptyHint));
      } else {
        for (const hit of res.hits) {
          const { li, update } = hitRow(hit, ctx);
          rowUpdaters.push(update);
          results.append(li);
        }
      }
      updatePager({ page: Math.floor(offset / LIMIT) + 1, pages, count: res.hits.length });
      if (focusPager) {
        // Keep keyboard focus on the arrow that was used (or its sibling if it got disabled).
        (focusPager.disabled ? (focusPager === prev ? next : prev) : focusPager).focus({ preventScroll: true });
        status.scrollIntoView({ block: 'nearest' });
      }
    };
    const updatePager = (p) => {
      if (!p || (p.page === 1 && p.pages <= 1)) { pager.hidden = true; return; }
      pager.hidden = false;
      prev.disabled = p.page <= 1;
      next.disabled = p.page >= p.pages || p.count === 0;
      pageLbl.textContent = p.pages > 0 ? fmt(S.browser.page, { n: fmtNum(p.page), of: fmtNum(p.pages) }) : fmt(S.browser.pageShort, { n: p.page });
    };
    prev.addEventListener('click', () => { if (offset > 0) { offset = Math.max(0, offset - LIMIT); search({ keepPage: true, focusPager: prev }); } });
    next.addEventListener('click', () => { offset += LIMIT; search({ keepPage: true, focusPager: next }); });

    const deb = debounce(() => search(), 280);
    q.addEventListener('input', deb);
    q.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); search(); } });
    [kind, sort, source].forEach((s) => s.addEventListener('change', () => search()));
    forInst.addEventListener('change', () => { refreshInstalled(); search(); });

    const offs = [
      store.sub('instances', fillInst),
      store.sub('selectedId', () => { const before = forInst.value; forInst.value = ''; fillInst(); if (forInst.value !== before) { refreshInstalled(); search(); } }),
      store.sub('jobs', refreshRows),
      on('mods_changed', (p) => { if (p.instance_id === targetId()) refreshInstalled(); }),
      bus.on('mod_search', (text) => { q.value = text; search(); q.focus(); }),
    ];
    fillInst();
    refreshInstalled();
    search();
    return () => offs.forEach((f) => f());
  },
};

const LOADER_NAMES = { fabric: 'Fabric', forge: 'Forge', neoforge: 'NeoForge', quilt: 'Quilt' };
const loaderName = (k) => LOADER_NAMES[k] || k;

/** Mod icon: coloured letter plate, replaced by the real icon once it loaded (lazy). */
export function modIcon(hit, size = 40) {
  const letter = hit.title.replace(/[^A-Za-zÄÖÜ]/g, '')[0] || '?';
  const box = h('div.ico', { style: { background: hit.color || 'var(--tape-2)', width: size + 'px', height: size + 'px', fontSize: Math.round(size * 0.45) + 'px' }, 'aria-hidden': 'true' }, letter);
  if (hit.icon_url && /^(https:|data:image\/)/.test(hit.icon_url)) {
    const img = h('img', { src: hit.icon_url, alt: '', loading: 'lazy', decoding: 'async', referrerpolicy: 'no-referrer', width: size, height: size });
    img.addEventListener('load', () => box.classList.add('has-img'));
    img.addEventListener('error', () => img.remove());
    box.append(img);
  }
  return box;
}

// ---------------------------------------------------------------- install (no confirmation)

/** `${instanceId}|${key}` -> { state: 'planning'|'job', jobId?, title } */
const pending = new Map();
const pendingSubs = new Set();
const touch = () => pendingSubs.forEach((f) => f());

function installButton(hit, ctx, { big = false } = {}) {
  const btn = h('button.btn.solid', { type: 'button', class: big ? '' : 'small' });
  const render = () => {
    const iid = ctx.targetId();
    const p = pending.get(`${iid}|${hit.key}`);
    const job = p?.jobId ? store.get('jobs').find((j) => j.id === p.jobId) : null;
    clear(btn);
    btn.classList.remove('done');
    btn.removeAttribute('aria-busy');
    btn.title = '';
    if (p) {
      btn.disabled = true;
      btn.setAttribute('aria-busy', 'true');
      const pct = job && job.total > 0 ? Math.floor((100 * job.done) / job.total) : null;
      btn.append(h('span.spinner'), p.state === 'planning' ? S.browser.planning : pct != null ? fmt(S.browser.working, { p: pct }) : S.browser.starting);
    } else if (iid && ctx.isInstalled(hit)) {
      const inst = store.get('instances').find((i) => i.id === iid);
      btn.disabled = true;
      btn.classList.add('done');
      btn.title = fmt(S.browser.installedTitle, { name: inst?.name || '' });
      btn.append(icon('check', 13), S.browser.installed);
    } else {
      btn.disabled = false;
      btn.append(icon('download', 13), S.browser.install);
    }
    btn.setAttribute('aria-label', `${btn.textContent}: ${hit.title}`);
  };
  btn.addEventListener('click', () => installFlow(hit, ctx.targetId()));
  render();
  return { btn, render };
}

function hitRow(hit, ctx) {
  const ib = installButton(hit, ctx);
  const openDetail = () => openModDetail(hit, ctx);
  const li = h('li.hit',
    h('button.ico-btn', { type: 'button', tabindex: '-1', 'aria-hidden': 'true', on: { click: openDetail } }, modIcon(hit)),
    h('div', { style: { minWidth: 0 } },
      h('h4', h('button.link-btn', { type: 'button', 'aria-label': fmt(S.browser.details, { name: hit.title }), on: { click: openDetail } }, hit.title), h('small', hit.author)),
      h('p', hit.description),
      h('div.row',
        hit.sources.map((s) => sourceBadge(s.source)),
        hit.sources.length > 1 ? h('span.sr-only', S.browser.both) : null,
        h('span.badge', S.browser.kinds[hit.kinds[0]] || hit.kinds[0]),
        h('span.small.muted', fmt(S.browser.downloads, { n: fmtCompact(hit.downloads) })),
        h('span.small.muted', fmt(S.browser.updated, { t: fmtAgo(hit.updated) })))),
    h('div.acts.row', { style: { flexWrap: 'nowrap' } },
      h('button.btn.small', { type: 'button', title: S.browser.open, 'aria-label': `${S.browser.open}: ${hit.title}`, on: { click: () => api.openUrl(hit.sources[0].url) } }, icon('link', 13)),
      ib.btn));
  // Drop the subscription when the row leaves the document (next page / re-search).
  const update = () => { if (!li.isConnected) { pendingSubs.delete(update); return; } ib.render(); };
  pendingSubs.add(update);
  return { li, update };
}

/**
 * Resolve and install right away (required dependencies come along). Only real problems
 * (conflicts, missing dependencies, manual CurseForge downloads) stop it, with a toast.
 * Exported for the command palette.
 */
export async function installFlow(hit, instanceId) {
  const inst = store.get('instances').find((i) => i.id === instanceId);
  if (!inst) { toast(S.browser.noInstance, { kind: 'error' }); return; }
  const key = `${inst.id}|${hit.key}`;
  if (pending.has(key)) return;
  pending.set(key, { state: 'planning' });
  touch();
  const done = () => { pending.delete(key); touch(); };
  let plan;
  try { plan = await api.modsResolve(inst.id, { key: hit.key, source: hit.sources[0] }); } catch (e) { done(); toastError(e); return; }
  const name = plan.project.title || hit.title;
  if (plan.conflicts.length) {
    done();
    toast(fmt(S.plan.blocked, { name, problems: plan.conflicts.map((c) => `${c.title}: ${c.reason}`).join(' · ') }),
      { kind: 'error', ms: 9000, action: hit.sources[0]?.url ? { label: S.plan.openPage, run: () => api.openUrl(hit.sources[0].url) } : null });
    return;
  }
  const newDeps = plan.dependencies.filter((d) => !d.already_installed).map((d) => d.title);
  if (plan.already_installed && !newDeps.length) {
    done();
    toast(fmt(S.plan.alreadyAll, { name, inst: inst.name }));
    return;
  }
  let jobId;
  try { ({ job_id: jobId } = await api.modsApply(inst.id, plan)); } catch (e) { done(); toastError(e); return; }
  pending.set(key, { state: 'job', jobId });
  touch();
  const finish = (job) => {
    offJobs();
    done();
    if (job.state === 'done') toast(newDeps.length ? fmt(S.plan.doneDeps, { name, deps: newDeps.join(', ') }) : fmt(S.plan.done, { name }));
    else if (job.state === 'failed') toast(fmt(S.plan.failed, { name, msg: job.error || '?' }), { kind: 'error', ms: 9000 });
  };
  const check = () => {
    const job = store.get('jobs').find((j) => j.id === jobId);
    if (job && job.state !== 'running') finish(job);
  };
  const offJobs = store.sub('jobs', check);
  check();
}

// ---------------------------------------------------------------- detail view

/** Plain text of a Modrinth markdown / CurseForge HTML body (never rendered as HTML). */
function bodyText(body, format) {
  if (!body) return '';
  let t = body;
  if (format === 'html' || /<\w+[^>]*>/.test(t)) {
    // DOMParser documents are inert: no scripts run, no images load.
    const doc = new DOMParser().parseFromString(t.replace(/<(br|\/p|\/div|\/li|\/h\d)\s*\/?>/gi, '$&\n'), 'text/html');
    t = doc.body.textContent || '';
  }
  t = t.replace(/!\[[^\]]*\]\([^)]*\)/g, '')       // images
    .replace(/\[([^\]]*)\]\([^)]*\)/g, '$1')         // links
    .replace(/^#{1,6}\s*/gm, '')                      // headings
    .replace(/[*_`~]{1,3}/g, '')                      // emphasis / code
    .replace(/\n{3,}/g, '\n\n')
    .trim();
  return t.length > 6000 ? t.slice(0, 6000) + ' …' : t;
}

function gallery(images) {
  if (!images.length) return h('p.muted.small', { style: { margin: 0 } }, S.browser.noGallery);
  let cur = 0;
  const big = h('img', { alt: '', decoding: 'async', referrerpolicy: 'no-referrer' });
  const cap = h('p.small.muted.gal-cap');
  const stage = h('div.gal-stage', big);
  big.addEventListener('error', () => stage.classList.add('broken'));
  big.addEventListener('load', () => stage.classList.remove('broken'));
  const thumbs = images.map((g, i) => h('button.gal-thumb', {
    type: 'button', 'aria-label': fmt(S.browser.galleryImg, { n: i + 1, of: images.length }) + (g.title ? `: ${g.title}` : ''),
    on: { click: () => show(i) },
  }, h('img', { src: g.url, alt: '', loading: 'lazy', decoding: 'async', referrerpolicy: 'no-referrer', on: { error: (e) => e.target.remove() } })));
  const show = (i) => {
    cur = (i + images.length) % images.length;
    const g = images[cur];
    big.src = g.url;
    // Swap in the original upload once it is there (Modrinth's `url` is a small copy).
    if (g.full_url && /^https:/.test(g.full_url)) {
      const me = cur, pre = new Image();
      pre.referrerPolicy = 'no-referrer';
      pre.onload = () => { if (cur === me) big.src = g.full_url; };
      pre.src = g.full_url;
    }
    big.alt = g.title || g.description || fmt(S.browser.galleryImg, { n: cur + 1, of: images.length });
    cap.textContent = [g.title, g.description].filter(Boolean).join(' – ') || fmt(S.browser.galleryImg, { n: cur + 1, of: images.length });
    thumbs.forEach((t, n) => t.setAttribute('aria-current', n === cur ? 'true' : 'false'));
  };
  const strip = h('div.gal-strip', {
    on: { keydown: (e) => {
      if (e.key !== 'ArrowRight' && e.key !== 'ArrowLeft') return;
      e.preventDefault();
      show(cur + (e.key === 'ArrowRight' ? 1 : -1));
      thumbs[cur].focus();
    } },
  }, thumbs);
  show(0);
  return h('div.gallery', stage, cap, images.length > 1 ? strip : null);
}

export async function openModDetail(hit, ctx) {
  const src = hit.sources[0];
  const ib = installButton(hit, ctx, { big: true });
  pendingSubs.add(ib.render);
  const offJobs = store.sub('jobs', ib.render);
  const content = h('div.mod-detail', h('p.muted', h('span.spinner'), ' ', S.browser.loadingDetails));
  const head = h('div.mod-head',
    modIcon(hit, 64),
    h('div', { style: { minWidth: 0 } },
      h('p', { style: { margin: 0 } }, hit.description),
      h('div.row', { style: { gap: '5px', marginTop: '6px' } },
        hit.sources.map((s) => sourceBadge(s.source)),
        h('span.badge', S.browser.kinds[hit.kinds[0]] || hit.kinds[0]),
        h('span.small.muted', hit.author),
        h('span.small.muted', fmt(S.browser.downloads, { n: fmtCompact(hit.downloads) })),
        h('span.small.muted', fmt(S.browser.updated, { t: fmtAgo(hit.updated) })))));
  const dlg = openDialog({
    title: hit.title,
    wide: true,
    body: h('div', { style: { display: 'grid', gap: '12px' } }, head, content),
    footer: () => [
      h('button.btn', { type: 'button', on: { click: () => api.openUrl(src.url) } }, icon('link', 14), S.browser.open),
      ib.btn,
    ],
    onClose: () => { offJobs(); pendingSubs.delete(ib.render); },
  });
  try {
    const p = await api.modsProject(src.source, src.project_id);
    const text = bodyText(p.body, p.body_format);
    const links = [[S.browser.sourceCode, p.source_url], [S.browser.issues, p.issues_url], ['Wiki', p.wiki_url]].filter(([, u]) => u);
    clear(content).append(
      h('h3', S.browser.gallery), gallery(p.gallery || []),
      h('dl.facts', { style: { margin: '4px 0 0' } },
        p.license ? h('div', h('dt', S.browser.license), h('dd', p.license)) : null,
        p.loaders?.length ? h('div', h('dt', 'Loader'), h('dd', p.loaders.map(loaderName).join(', '))) : null,
        p.mc_versions?.length ? h('div', h('dt', S.browser.versions), h('dd', mcRange(p.mc_versions))) : null),
      links.length ? h('div.row', { style: { gap: '6px' } }, links.map(([l, u]) => h('button.btn.small.ghost', { type: 'button', on: { click: () => api.openUrl(u) } }, icon('link', 12), l))) : null,
      text ? h('details.mod-body', h('summary', S.browser.about), h('div.mod-text', text)) : null);
  } catch (e) {
    clear(content).append(h('p.muted', fmt(S.browser.detailsError, { msg: e.message })));
  }
  return dlg;
}

function mcRange(vs) {
  const rel = vs.filter((v) => /^\d+\.\d+(\.\d+)?$/.test(v));
  const list = rel.length ? rel : vs;
  if (list.length <= 3) return list.join(', ');
  const sorted = [...list].sort((a, b) => a.localeCompare(b, undefined, { numeric: true }));
  return `${sorted[0]} – ${sorted[sorted.length - 1]}`;
}
