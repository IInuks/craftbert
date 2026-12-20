import { h, clear, fmt, fmtDuration, fmtAgo } from '../util.js';
import { icon, sigil } from '../icons.js';
import { S } from '../strings.js';
import { store, bus, select } from '../store.js';
import { startInstance, stopInstance, isStarting } from '../actions.js';
import { getTheme } from '../theme.js';
import { openCreateDialog } from '../dialogs.js';

export function startButton(inst, { compact = false } = {}) {
  const running = inst.status === 'running';
  const busy = isStarting(inst.id) || inst.status === 'preparing';
  const label = running ? S.instances.stop : busy ? S.instances.preparing : S.instances.start;
  return h('button.start', {
    class: [running ? 'running' : '', busy ? 'busy' : '', compact ? 'compact' : ''].join(' '),
    'aria-label': `${label}: ${inst.name}`,
    disabled: busy && !running,
    on: { click: (e) => { e.stopPropagation(); running ? stopInstance(inst.id) : startInstance(inst.id); } },
  }, busy && !running ? h('span.spinner') : icon(running ? 'stop' : 'play', 14), compact ? null : h('span', label));
}

export default {
  type: 'instances',
  title: S.panels.instances,
  hint: S.panelHints.instances,
  icon: 'instances',
  tape: 0,
  size: { w: 15, h: 16 },
  min: { w: 9, h: 8 },
  mount(body, { headExtra }) {
    const filter = h('input', { type: 'search', placeholder: S.instances.filter, 'aria-label': S.instances.filter, style: { width: '100%' } });
    const add = h('button.head-btn', { title: S.app.newInstance + ' (Strg+N)', 'aria-label': S.app.newInstance, on: { click: () => openCreateDialog() } }, icon('plus', 15));
    headExtra.append(add);
    const listBox = h('div');
    body.append(h('div', { style: { marginBottom: '6px' } }, filter), listBox);

    const render = () => {
      const q = filter.value.trim().toLowerCase();
      const all = store.get('instances');
      const list = all.filter((i) => !q || (i.name + i.mc_version + i.loader.kind + (i.group || '')).toLowerCase().includes(q));
      clear(listBox);
      if (!all.length) {
        listBox.append(h('div.empty', h('strong', S.instances.empty), S.instances.emptyHint,
          h('div', { style: { marginTop: '8px' } }, h('button.btn.solid', { on: { click: () => openCreateDialog() } }, icon('plus', 14), S.app.newInstance))));
        return;
      }
      const groups = new Map();
      for (const i of list) {
        const g = i.group || S.instances.noGroup;
        if (!groups.has(g)) groups.set(g, []);
        groups.get(g).push(i);
      }
      for (const [g, items] of groups) {
        if (groups.size > 1) listBox.append(h('div.inst-group', g));
        const ul = h('ul.inst-list', { role: 'listbox', 'aria-label': g });
        for (const i of items) ul.append(row(i));
        listBox.append(ul);
      }
    };

    const row = (i) => {
      const sel = i.id === store.get('selectedId');
      const look = i.look && getTheme(i.look);
      const li = h('li.inst', {
        role: 'option', 'aria-selected': String(sel), tabindex: sel ? 0 : -1, dataset: { id: i.id },
        on: {
          click: () => select(i.id),
          dblclick: () => startInstance(i.id),
          keydown: (e) => {
            if (e.target !== li) return;
            if (e.key === 'Enter') { e.preventDefault(); e.ctrlKey ? startInstance(i.id) : select(i.id); }
            if (e.key === ' ') { e.preventDefault(); select(i.id); }
            if (e.key === 'ArrowDown' || e.key === 'ArrowUp') {
              e.preventDefault();
              const opts = [...body.querySelectorAll('.inst')];
              const n = opts[opts.indexOf(li) + (e.key === 'ArrowDown' ? 1 : -1)];
              if (n) { select(n.dataset.id); requestAnimationFrame(() => body.querySelector(`.inst[data-id="${n.dataset.id}"]`)?.focus()); }
            }
          },
        },
      },
      sigil(i.id, 34),
      h('div', { style: { minWidth: 0 } },
        h('div.name', i.name),
        h('div.sub',
          h('span', `${i.mc_version} ${S.loaders[i.loader.kind]}`),
          i.status !== 'ready' ? h('span.status', { class: i.status }, i.status === 'running' ? icon('play', 10) : i.status === 'crashed' ? icon('warn', 12) : null, S.status[i.status] || '') : null,
          h('span.pt', i.playtime_s ? fmt(S.instances.playtime, { t: fmtDuration(i.playtime_s) }) : S.instances.never),
          look ? h('span', { title: fmt(S.instances.look, { theme: look.name }) }, h('i.look-dot', { style: { background: look.colors.board } }), h('span.sr-only', fmt(S.instances.look, { theme: look.name }))) : null,
        )),
      startButton(i, { compact: true }));
      li.title = i.last_played ? fmt(S.instances.lastPlayed, { t: fmtAgo(i.last_played) }) : S.instances.never;
      return li;
    };

    filter.addEventListener('input', render);
    const offs = [store.sub('instances', render), store.sub('selectedId', () => {
      const focused = body.contains(document.activeElement) && document.activeElement.classList.contains('inst');
      render();
      if (focused) body.querySelector('.inst[aria-selected="true"]')?.focus();
    }), bus.on('starting', render)];
    render();
    return () => offs.forEach((f) => f());
  },
};
