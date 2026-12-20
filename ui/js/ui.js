// Dialogs, toasts and small prompts. Dialogs use native <dialog> (focus trap + Esc for free).
import { h, fmt } from './util.js';
import { icon } from './icons.js';
import { S } from './strings.js';

export function toast(text, { kind = 'info', action = null, ms = 4200 } = {}) {
  const box = document.getElementById('toasts');
  const t = h('div.toast', { class: kind, role: kind === 'error' ? 'alert' : 'status' },
    kind === 'error' ? icon('warn') : null,
    h('span.grow', text),
    action ? h('button.btn.small', { on: { click: () => { action.run(); t.remove(); } } }, action.label) : null,
  );
  box.append(t);
  setTimeout(() => t.remove(), action ? ms * 2 : ms);
}

export function toastError(e) {
  toast(fmt(S.common.error, { msg: e?.message || String(e) }), { kind: 'error' });
}

/**
 * Open a modal dialog. body: node or (close) => node. footer: array of buttons or (close) => array.
 * Resolves with the value passed to close().
 */
export function openDialog({ title, body, footer, wide = false, onClose, labelledBy }) {
  return new Promise((resolve) => {
    const id = 'dlg-' + Math.random().toString(36).slice(2, 7);
    let result;
    const dlg = h('dialog', { 'aria-labelledby': labelledBy || id, style: wide ? { width: 'min(860px, calc(100vw - 24px))' } : null });
    const close = (v) => { result = v; dlg.close(); };
    dlg.append(
      h('div.dlg-head', h('h2', { id }, title), h('button.head-btn', { 'aria-label': S.common.close, on: { click: () => close(undefined) } }, icon('x'))),
      h('div.dlg-body', typeof body === 'function' ? body(close) : body),
    );
    const foot = typeof footer === 'function' ? footer(close) : footer;
    if (foot && foot.length) dlg.append(h('div.dlg-foot', foot));
    dlg.addEventListener('close', () => { onClose?.(); dlg.remove(); resolve(result); });
    document.body.append(dlg);
    dlg.showModal();
    const first = dlg.querySelector('[autofocus]') || dlg.querySelector('.dlg-body input, .dlg-body select, .dlg-body textarea') || dlg.querySelector('.dlg-foot .solid');
    first?.focus();
  });
}

export function confirmDialog(text, { ok = S.common.confirm, danger = false, title = S.common.confirm } = {}) {
  return openDialog({
    title,
    body: h('p', { style: { margin: 0, maxWidth: '60ch' } }, text),
    footer: (close) => [
      h('button.btn', { on: { click: () => close(false) } }, S.common.cancel),
      h('button.btn.solid', { class: danger ? 'danger' : '', on: { click: () => close(true) } }, ok),
    ],
  }).then((v) => !!v);
}

export function promptDialog(title, { value = '', label = '', ok = S.common.ok } = {}) {
  const inp = h('input', { type: 'text', value, autofocus: true });
  return openDialog({
    title,
    body: (close) => h('form', { on: { submit: (e) => { e.preventDefault(); close(inp.value.trim() || null); } } },
      h('label.field', label || title, inp)),
    footer: (close) => [
      h('button.btn', { on: { click: () => close(null) } }, S.common.cancel),
      h('button.btn.solid', { on: { click: () => close(inp.value.trim() || null) } }, ok),
    ],
  });
}

/** Screen-reader announcement for keyboard moves. */
export function announce(text) {
  const el = document.getElementById('announcer');
  el.textContent = '';
  requestAnimationFrame(() => { el.textContent = text; });
}
