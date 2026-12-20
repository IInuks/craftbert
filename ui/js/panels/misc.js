// Smaller panels: downloads, console, account, news, stats.
import { h, clear, fmt, fmtBytes, fmtDuration, fmtAgo, fmtDate } from '../util.js';
import { icon, sigil } from '../icons.js';
import { S } from '../strings.js';
import { api, on } from '../api.js';
import { store, bus, select } from '../store.js';
import { toast, toastError, confirmDialog } from '../ui.js';
import { startInstance } from '../actions.js';
import { openSettingsDialog } from '../dialogs.js';

// ------------------------------------------------------------------ downloads

export const downloads = {
  type: 'downloads', title: S.panels.downloads, hint: S.panelHints.downloads, icon: 'download', tape: 3,
  size: { w: 15, h: 8 }, min: { w: 8, h: 5 },
  mount(body, { headExtra }) {
    let hideDone = false;
    const clearBtn = h('button.head-btn', { title: S.downloads.clear, 'aria-label': S.downloads.clear, on: { click: () => { hideDone = true; render(); } } }, icon('check', 15));
    headExtra.append(clearBtn);
    const render = () => {
      clear(body);
      const jobs = store.get('jobs').filter((j) => !hideDone || j.state === 'running');
      if (!jobs.length) { body.append(h('div.empty', h('strong', S.downloads.empty), S.downloads.emptyHint)); return; }
      for (const j of jobs) {
        const pct = j.total ? Math.round(j.done / j.total * 100) : 0;
        const left = j.speed_bps && j.state === 'running' ? (j.total - j.done) / j.speed_bps : null;
        body.append(h('div.job',
          h('div.row', h('span.t', j.title), j.state === 'running'
            ? h('button.btn.small.ghost', { 'aria-label': `${S.downloads.cancel}: ${j.title}`, on: { click: () => api.jobCancel(j.id).catch(toastError) } }, icon('x', 13))
            : h('span.badge', { class: j.state === 'done' ? 'ok' : 'danger' }, S.downloads.states[j.state])),
          h('div.progress', { class: j.state, role: 'progressbar', 'aria-valuenow': pct, 'aria-valuemin': 0, 'aria-valuemax': 100, 'aria-label': j.title }, h('span', { style: { width: pct + '%' } })),
          h('div.row', h('small', j.stage || ''), h('small.num',
            j.unit === 'bytes' ? `${fmtBytes(j.done)} / ${fmtBytes(j.total)}` : fmt(S.downloads.files, { a: Math.round(j.done), b: j.total }),
            j.speed_bps && j.state === 'running' ? `, ${fmtBytes(j.speed_bps)}/s` : '',
            left != null ? `, ${fmt(S.downloads.eta, { t: fmtDuration(left) })}` : ''))));
      }
    };
    const off = store.sub('jobs', (jobs) => { if (jobs[0]?.state === 'running') hideDone = false; render(); });
    render();
    return off;
  },
};

// ------------------------------------------------------------------ console

export const consolePanel = {
  type: 'console', title: S.panels.console, hint: S.panelHints.console, icon: 'console', tape: 5, flush: true,
  size: { w: 30, h: 12 }, min: { w: 12, h: 7 },
  mount(body) {
    const instSel = h('select', { 'aria-label': S.console.instance });
    const level = h('select', { 'aria-label': S.console.level }, Object.entries(S.console.levels).map(([k, v]) => h('option', { value: k }, v)));
    const text = h('input', { type: 'search', placeholder: S.console.filter, 'aria-label': S.console.filter, style: { flex: '1 1 120px' } });
    const follow = h('input', { type: 'checkbox', checked: true });
    const copy = h('button.btn.small', { title: S.console.copy }, icon('copy', 13), h('span.sr-only', S.console.copy));
    const crashBox = h('div');
    const screen = h('div.screen', { role: 'log', 'aria-live': 'off', tabindex: 0, 'aria-label': S.panels.console });
    body.append(h('div.console-tools', instSel, level, text, h('label.row.small', { style: { gap: '4px' } }, follow, S.console.follow), copy), crashBox, screen);

    const rank = { DEBUG: 0, INFO: 1, WARN: 2, ERROR: 3, FATAL: 4 };
    const pass = (l) => (level.value === 'all' || rank[l.level] >= rank[level.value]) && (!text.value || (l.text + l.thread).toLowerCase().includes(text.value.toLowerCase()));
    const lineEl = (l) => h('div.ln', { class: l.level },
      h('span.t', new Date(l.ts).toLocaleTimeString('de-DE') + ' '), h('span.th', `[${l.thread}/${l.level}] `), l.text);
    const cur = () => instSel.value;

    const fillInst = () => {
      const v = cur() || store.get('selectedId');
      clear(instSel).append(...store.get('instances').map((i) => h('option', { value: i.id, selected: i.id === v }, i.name)));
    };
    const renderLog = async () => {
      const id = cur();
      if (!store.get('logs')[id]) {
        store.get('logs')[id] = [];
        try { store.get('logs')[id].push(...await api.logRead(id)); } catch { /* no log yet */ }
      }
      const lines = store.get('logs')[id].filter(pass);
      clear(screen);
      if (!lines.length) screen.append(h('div.none', S.console.none));
      else screen.append(...lines.slice(-800).map(lineEl));
      screen.scrollTop = screen.scrollHeight;
      renderCrash();
    };
    const renderCrash = async () => {
      clear(crashBox);
      const id = cur();
      const inst = store.get('instances').find((i) => i.id === id);
      let a = store.get('crashes')[id];
      if (a === undefined && inst?.status === 'crashed') {
        try { a = await api.crashAnalyze(id); } catch { a = null; }
        store.get('crashes')[id] = a || { suspect: null };
      }
      if (!a || cur() !== id) return;
      const s = a.suspect;
      crashBox.append(h('div.callout.danger.crash-hint', { role: 'alert' },
        h('strong', S.console.crashTitle),
        h('p', s ? h('span.suspect', fmt(S.console.suspect, { name: s.name, version: s.version })) : S.console.noSuspect, a.reason ? ' ' + a.reason : ''),
        h('div.row',
          s ? h('button.btn.small.solid', { on: { click: async () => {
            try { await api.modsSetEnabled(id, s.file, false); store.get('crashes')[id] = null; clear(crashBox); startInstance(id); } catch (e) { toastError(e); }
          } } }, fmt(S.console.disableRestart, { name: s.name })) : null,
          a.report_path ? h('button.btn.small', { on: { click: () => api.openPath(a.report_path).catch(toastError) } }, S.console.openReport) : null,
          h('button.btn.small.ghost', { on: { click: () => { store.get('crashes')[id] = null; clear(crashBox); } } }, S.console.dismiss))));
    };

    instSel.addEventListener('change', renderLog);
    [level, text].forEach((x) => x.addEventListener('input', renderLog));
    copy.addEventListener('click', async () => {
      const lines = (store.get('logs')[cur()] || []).filter(pass).map((l) => `[${l.ts}] [${l.thread}/${l.level}] ${l.text}`).join('\n');
      try { await navigator.clipboard.writeText(lines); toast(S.console.copied); } catch (e) { toastError(e); }
    });
    const offs = [
      store.sub('instances', fillInst),
      store.sub('selectedId', (id) => { instSel.value = id; renderLog(); }),
      bus.on('log_line', (l) => {
        if (l.instance_id !== cur() || !pass(l)) return;
        screen.querySelector('.none')?.remove();
        screen.append(lineEl(l));
        if (screen.childElementCount > 800) screen.firstElementChild.remove();
        if (follow.checked) screen.scrollTop = screen.scrollHeight;
      }),
      bus.on('crash', ({ id }) => { if (id === cur()) renderCrash(); }),
    ];
    fillInst();
    renderLog();
    return () => offs.forEach((f) => f());
  },
};

// ------------------------------------------------------------------ account

export const account = {
  type: 'account', title: S.panels.account, hint: S.panelHints.account, icon: 'account', tape: 4,
  size: { w: 15, h: 10 }, min: { w: 10, h: 6 },
  mount(body) {
    let flow = null;
    let step = null;
    let timer = null;
    const render = () => {
      clear(body);
      if (flow) { body.append(flowView()); return; }
      const { active, accounts } = store.get('accounts');
      if (!accounts.length) body.append(h('div.empty', h('strong', S.account.none), S.account.noneHint));
      for (const a of accounts) {
        body.append(h('div.acc', { class: a.id === active ? 'active' : '' },
          sigil(a.uuid, 32),
          h('div', { style: { minWidth: 0 } }, h('div.n', a.name),
            h('small', a.kind === 'offline' ? S.account.offline : S.account.msa, a.id === active ? `, ${S.account.active}` : '',
              a.state === 'expired' ? h('span.badge.warn', { style: { marginLeft: '6px' } }, S.account.expired) : null)),
          h('div.row', { style: { flexWrap: 'nowrap', gap: '4px' } },
            a.id !== active ? h('button.btn.small', { on: { click: () => api.authSetActive(a.id).catch(toastError) } }, S.account.makeActive) : null,
            h('button.btn.small.ghost', { 'aria-label': `${S.account.remove}: ${a.name}`, title: S.account.remove, on: { click: async () => {
              if (await confirmDialog(fmt(S.account.removeConfirm, { name: a.name }), { danger: true, ok: S.account.remove })) api.authRemove(a.id).catch(toastError);
            } } }, icon('trash', 13)))));
      }
      const offName = h('input', { type: 'text', placeholder: S.account.offlineName, 'aria-label': S.account.offlineName, style: { flex: '1 1 100px' } });
      body.append(
        h('div.row', { style: { marginTop: '10px' } }, h('button.btn.solid', { on: { click: start } }, icon('plus', 14), S.account.add)),
        h('details', { style: { marginTop: '10px' } }, h('summary.small.muted', { style: { cursor: 'pointer' } }, S.account.addOffline),
          h('form.row', { style: { marginTop: '6px' }, on: { submit: async (e) => { e.preventDefault(); try { await api.authAddOffline(offName.value.trim()); offName.value = ''; } catch (er) { toastError(er); } } } },
            offName, h('button.btn.small', { type: 'submit' }, S.account.offlineAdd)),
          h('p.small.muted', { style: { margin: '4px 0 0' } }, S.account.offlineHint)));
    };
    const flowView = () => {
      const left = Math.max(0, Math.round((flow.expires_at - Date.now()) / 1000));
      const steps = Object.entries(S.account.steps);
      const idx = steps.findIndex(([k]) => k === step);
      return h('div.code-box',
        h('p', { style: { margin: 0 } }, S.account.codeIntro),
        h('div.user-code', { 'aria-label': flow.user_code.split('').join(' ') }, flow.user_code),
        h('div.row', { style: { justifyContent: 'center' } },
          h('button.btn.solid', { on: { click: () => api.openUrl(flow.verification_uri).catch(toastError) } }, icon('link', 14), S.account.openLink),
          h('button.btn', { on: { click: async () => { try { await navigator.clipboard.writeText(flow.user_code); toast(S.account.copied); } catch (e) { toastError(e); } } } }, icon('copy', 14), S.account.copy)),
        h('div.steps', { 'aria-label': S.account.waiting }, steps.map(([k, v], i) => h('span', { class: i < idx ? 'done' : i === idx ? 'now' : '' }, v))),
        h('p.small.muted', { style: { margin: 0 }, role: 'status' }, h('span.spinner'), ' ', S.account.waiting, ' ', fmt(S.account.expiresIn, { t: fmtDuration(left) })),
        h('button.btn.small.ghost', { on: { click: cancel } }, S.account.cancel));
    };
    const start = async () => {
      try {
        const f = await api.authLoginStart();
        flow = { ...f, expires_at: Date.now() + f.expires_in * 1000 };
        step = 'waiting';
        clearInterval(timer);
        timer = setInterval(() => { if (flow) { if (Date.now() > flow.expires_at) cancel(); else render(); } }, 1000);
        render();
        body.querySelector('.code-box .btn.solid')?.focus();
      } catch (e) {
        if (e.code === 'no_client_id') {
          clear(body).append(h('div.callout', h('strong', S.account.noClientId), h('p', S.account.noClientIdHint),
            h('div.row', h('button.btn.solid', { on: { click: () => openSettingsDialog('msa_client_id') } }, S.account.openSettings), h('button.btn.ghost', { on: { click: render } }, S.common.cancel))));
        } else toastError(e);
      }
    };
    const cancel = () => { if (flow) api.authLoginCancel(flow.flow_id).catch(() => {}); flow = null; clearInterval(timer); render(); };
    const offs = [
      store.sub('accounts', () => { if (!flow) render(); }),
      on('auth_status', (s) => {
        if (!flow || s.flow_id !== flow.flow_id) return;
        if (s.state === 'pending') { step = s.step; render(); }
        else if (s.state === 'done') { flow = null; clearInterval(timer); toast(fmt(S.account.done, { name: s.account.name })); render(); }
        else if (s.state === 'error') { flow = null; clearInterval(timer); toast(s.message, { kind: 'error' }); render(); }
      }),
    ];
    render();
    return () => { clearInterval(timer); offs.forEach((f) => f()); };
  },
};

// ------------------------------------------------------------------ news

export const news = {
  type: 'news', title: S.panels.news, hint: S.panelHints.news, icon: 'news', tape: 6,
  size: { w: 15, h: 12 }, min: { w: 9, h: 6 },
  mount(body) {
    body.append(h('p.muted', S.common.loading));
    api.newsList().then((items) => {
      clear(body);
      for (const n of items) {
        body.append(h('article.news-item',
          h('div.when', h('span.badge', S.news.kinds[n.kind] || n.kind), ' ', fmtDate(n.date)),
          h('h4', n.title),
          h('p', n.body),
          n.url ? h('button.btn.small.ghost', { style: { marginTop: '4px', paddingLeft: 0 }, on: { click: () => api.openUrl(n.url) } }, icon('link', 13), S.news.open) : null));
      }
    }).catch((e) => { clear(body).append(h('p.callout.danger', fmt(S.common.error, { msg: e.message }))); });
  },
};

// ------------------------------------------------------------------ stats

export const stats = {
  type: 'stats', title: S.panels.stats, hint: S.panelHints.stats, icon: 'stats', tape: 7,
  size: { w: 15, h: 12 }, min: { w: 10, h: 7 },
  mount(body, { headExtra }) {
    let asTable = false;
    const tbl = h('button.head-btn', { 'aria-pressed': 'false', title: S.stats.tableToggle, 'aria-label': S.stats.tableToggle, on: { click: () => { asTable = !asTable; tbl.setAttribute('aria-pressed', String(asTable)); load(); } } }, icon('menu', 15));
    headExtra.append(tbl);
    const load = async () => {
      let st;
      try { st = await api.statsGet(); } catch (e) { toastError(e); return; }
      clear(body);
      const today = st.days[st.days.length - 1]?.seconds || 0;
      const sessions = st.instances.reduce((a, i) => a + i.sessions, 0);
      body.append(h('div.stat-line',
        h('div', h('b', fmtDuration(st.total_playtime_s)), h('span', S.stats.total)),
        h('div', h('b', fmtDuration(today)), h('span', S.stats.today)),
        h('div', h('b.num', String(sessions)), h('span', S.stats.sessions))));
      const sorted = [...st.instances].sort((a, b) => b.playtime_s - a.playtime_s);
      const max = Math.max(1, ...sorted.map((i) => i.playtime_s));
      body.append(h('h3.small', { style: { margin: '0 0 4px' } }, S.stats.perInstance));
      if (asTable) {
        body.append(h('table.small', { style: { borderCollapse: 'collapse', width: '100%' } },
          h('thead', h('tr', h('th', { style: { textAlign: 'left' } }, S.stats.instance), h('th', { style: { textAlign: 'right' } }, S.stats.time), h('th', { style: { textAlign: 'right' } }, S.stats.sessions))),
          h('tbody', sorted.map((i) => h('tr', h('td', i.name), h('td.num', { style: { textAlign: 'right' } }, fmtDuration(i.playtime_s)), h('td.num', { style: { textAlign: 'right' } }, String(i.sessions)))))));
      } else {
        body.append(h('div.bars', sorted.map((i) => h('div.bar-row', { title: `${i.name}: ${fmtDuration(i.playtime_s)}, ${i.sessions} ${S.stats.sessions}`, on: { click: () => select(i.id) } },
          h('span.nm', i.name),
          h('div.bar-track', h('div.bar-fill', { style: { width: (i.playtime_s / max * 100) + '%' } })),
          h('span.num.small', fmtDuration(i.playtime_s))))));
      }
      const dmax = Math.max(1, ...st.days.map((d) => d.seconds));
      body.append(h('h3.small', { style: { margin: '6px 0 4px' } }, S.stats.days),
        h('div.days', { role: 'img', 'aria-label': S.stats.days + ': ' + st.days.map((d) => `${new Date(d.date).toLocaleDateString('de-DE', { weekday: 'short', day: 'numeric' })} ${fmtDuration(d.seconds)}`).join(', ') },
          st.days.map((d) => h('span', { title: `${new Date(d.date).toLocaleDateString('de-DE', { weekday: 'long', day: 'numeric', month: 'long' })}: ${fmtDuration(d.seconds)}`, style: { height: Math.max(1, d.seconds / dmax * 100) + '%' } }))),
        h('div.days-axis', h('span', S.stats.daysAgo), h('span', S.stats.todayAxis)));
    };
    const off = on('instance_exit', load);
    load();
    void fmtAgo;
    return off;
  },
};
