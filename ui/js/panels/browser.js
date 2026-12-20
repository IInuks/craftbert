import { h, clear, fmt, fmtCompact, fmtAgo, fmtBytes, debounce } from '../util.js';
import { icon } from '../icons.js';
import { S } from '../strings.js';
import { api } from '../api.js';
import { store, bus } from '../store.js';
import { toast, toastError, openDialog } from '../ui.js';
import { sourceBadge } from './detail.js';
import { openSettingsDialog } from '../dialogs.js';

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
    body.append(h('div.search-bar', q, kind, sort, source, forInst), status, results);

    const fillInst = () => {
      const sel = store.get('selectedId');
      clear(forInst).append(h('option', { value: '' }, S.browser.anyInst),
        ...store.get('instances').filter((i) => i.loader.kind !== 'vanilla').map((i) => h('option', { value: i.id, selected: i.id === sel }, fmt(S.browser.forInst, { name: i.name }))));
    };

    let seq = 0;
    const search = async () => {
      const my = ++seq;
      const inst = store.get('instances').find((i) => i.id === forInst.value);
      const filter = { kind: kind.value, sort: sort.value, sources: source.value ? [source.value] : [], mc_version: inst?.mc_version || null, loader: inst?.loader.kind || null, offset: 0, limit: 30 };
      clear(status).append(h('span.spinner'), ' ', S.common.loading);
      let res;
      try { res = await api.modsSearch(q.value.trim(), filter); } catch (e) { if (my === seq) { clear(status).append(fmt(S.browser.error, { msg: e.message })); } return; }
      if (my !== seq) return;
      clear(status).append(fmt(S.browser.results, { n: res.total }));
      if (res.sources_disabled?.includes('curseforge')) {
        status.append(' ', h('span', S.browser.cfOff), ' ', h('button.btn.small.ghost', { on: { click: () => openSettingsDialog('curseforge_key') } }, S.browser.cfSet));
      }
      clear(results);
      if (!res.hits.length) {
        results.append(h('li.empty', h('strong', fmt(S.browser.empty, { q: q.value })), S.browser.emptyHint));
        return;
      }
      for (const hit of res.hits) results.append(hitRow(hit, () => forInst.value));
    };
    const deb = debounce(search, 280);
    q.addEventListener('input', deb);
    q.addEventListener('keydown', (e) => { if (e.key === 'Enter') { e.preventDefault(); search(); } });
    [kind, sort, source, forInst].forEach((s) => s.addEventListener('change', search));

    const offs = [
      store.sub('instances', fillInst),
      store.sub('selectedId', () => { fillInst(); search(); }),
      bus.on('mod_search', (text) => { q.value = text; search(); q.focus(); }),
    ];
    fillInst();
    search();
    return () => offs.forEach((f) => f());
  },
};

function hitRow(hit, targetId) {
  const letter = hit.title.replace(/[^A-Za-zÄÖÜ]/g, '')[0] || '?';
  return h('li.hit',
    h('div.ico', { style: { background: hit.color || 'var(--tape-2)' }, 'aria-hidden': 'true' }, letter),
    h('div', { style: { minWidth: 0 } },
      h('h4', hit.title, h('small', hit.author)),
      h('p', hit.description),
      h('div.row',
        hit.sources.map((s) => sourceBadge(s.source)),
        hit.sources.length > 1 ? h('span.sr-only', S.browser.both) : null,
        h('span.badge', S.browser.kinds[hit.kinds[0]] || hit.kinds[0]),
        h('span.small.muted', fmt(S.browser.downloads, { n: fmtCompact(hit.downloads) })),
        h('span.small.muted', fmt(S.browser.updated, { t: fmtAgo(hit.updated) })))),
    h('div.acts.row', { style: { flexWrap: 'nowrap' } },
      h('button.btn.small', { title: S.browser.open, 'aria-label': `${S.browser.open}: ${hit.title}`, on: { click: () => api.openUrl(hit.sources[0].url) } }, icon('link', 13)),
      h('button.btn.small.solid', { on: { click: () => installFlow(hit, targetId() || store.get('selectedId')) } }, icon('download', 13), S.browser.install)));
}

/** Resolve -> show install plan -> apply. Exported for the command palette. */
export async function installFlow(hit, instanceId) {
  const inst = store.get('instances').find((i) => i.id === instanceId);
  if (!inst) { toast(S.browser.noInstance, { kind: 'error' }); return; }
  let plan;
  try { plan = await api.modsResolve(inst.id, { key: hit.key, source: hit.sources[0] }); } catch (e) { toastError(e); return; }
  const newDeps = plan.dependencies.filter((d) => !d.already_installed);
  const blocked = plan.conflicts.length > 0;
  const go = await openDialog({
    title: fmt(S.plan.title, { name: plan.project.title }),
    body: h('div', { style: { display: 'grid', gap: '10px' } },
      h('dl.facts', { style: { margin: 0 } },
        h('div', h('dt', S.plan.target), h('dd', inst.name)),
        h('div', h('dt', S.plan.file), h('dd', `${plan.version.file} (${fmtBytes(plan.version.size)})`))),
      plan.already_installed ? h('div.callout.info', S.plan.already) : null,
      blocked ? h('div.callout.danger', h('strong', S.plan.conflicts), h('ul', { style: { margin: '4px 0 0', paddingLeft: '18px' } }, plan.conflicts.map((c) => h('li', `${c.title}: ${c.reason}`)))) : null,
      h('div', h('h3', S.plan.deps),
        plan.dependencies.length
          ? h('ul.plan-list', plan.dependencies.map((d) => h('li', icon(d.already_installed ? 'check' : 'download', 14), h('span.grow', `${d.title} ${d.version}`), sourceBadge(d.source), d.already_installed ? h('span.badge.ok', S.plan.have) : h('span.small.muted', fmtBytes(d.size)))))
          : h('p.muted', { style: { margin: '4px 0 0' } }, S.plan.noDeps)),
      h('p.small.muted', { style: { margin: 0 } }, icon('clock', 13), ' ', S.plan.snapshotNote)),
    footer: (close) => [
      h('button.btn', { on: { click: () => close(false) } }, S.plan.cancel),
      h('button.btn.solid', { disabled: blocked, on: { click: () => close(true) } }, icon('download', 14), fmt(S.plan.confirm, { n: 1 + newDeps.length, size: fmtBytes(plan.total_size) })),
    ],
  });
  if (!go) return;
  try { await api.modsApply(inst.id, plan); toast(fmt(S.plan.started, { name: plan.project.title })); } catch (e) { toastError(e); }
}
