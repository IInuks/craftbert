// "Lackierer": live theme editor. Edits a draft that is applied to the whole app as you type.
import { h, clear, fmt, debounce, downloadText, pickFileText } from '../util.js';
import { icon } from '../icons.js';
import { S } from '../strings.js';
import { store, bus } from '../store.js';
import { toast, toastError, promptDialog, confirmDialog } from '../ui.js';
import {
  allThemes, getTheme, globalThemeId, setGlobalTheme, saveUserTheme, deleteUserTheme, setDraft, clearDraft, cloneForEdit, normalize,
  FONTS, PEG_STYLES, HOOKS, TITLES, TEXTURES, SHADOWS, MOTIONS,
} from '../theme.js';

const COLOR_KEYS = ['board', 'boardInk', 'hole', 'plate', 'plateAlt', 'ink', 'inkSoft', 'line', 'accent', 'accentInk', 'focus', 'danger', 'ok', 'warn', 'screen', 'screenInk', 'hook'];

export default {
  type: 'paint', title: S.panels.paint, hint: S.panelHints.paint, icon: 'paint', tape: 8,
  size: { w: 18, h: 18 }, min: { w: 11, h: 8 },
  mount(body) {
    let draft = null;     // edited copy of the global theme
    let dirty = false;

    const begin = () => { draft = cloneForEdit(getTheme(globalThemeId())); dirty = false; };
    const push = () => { dirty = true; setDraft(draft); renderHeader(); };
    const pushSoon = debounce(push, 60);

    const head = h('div');
    const form = h('div.paint');
    body.append(head, form);

    const swatch = (t) => h('span.swatch', { 'aria-hidden': 'true' }, h('i', { style: { background: t.colors.board } }), h('i', { style: { background: t.colors.plate } }));

    function renderHeader() {
      clear(head);
      const chips = h('div.theme-chips', { role: 'group', 'aria-label': S.paint.themes },
        allThemes().map((t) => h('button.theme-chip', {
          'aria-pressed': String(t.id === globalThemeId()), title: t.description || '',
          on: { click: async () => {
            if (dirty && !(await confirmDialog(S.paint.discard + '?', { ok: S.paint.discard }))) return;
            await setGlobalTheme(t.id); begin(); renderForm(); renderHeader();
          } },
        }, swatch(t), t.name, t.bundled ? h('span.sr-only', `(${S.paint.bundled})`) : null, t.plugin ? h('span.badge', S.paint.fromPlugin) : null)));
      const isUser = !getTheme(draft.id)?.bundled && !getTheme(draft.id)?.plugin;
      const inst = store.selected();
      const lookActive = inst?.look && store.get('settings')?.instance_looks !== false && inst.look !== globalThemeId();
      head.append(h('div', chips,
        lookActive ? h('p.small.muted', { style: { margin: '6px 0 0' } }, fmt(S.paint.lookNote, { name: inst.name })) : null,
        h('div.row', { style: { margin: '8px 0 10px' } },
          dirty ? h('span.badge.warn', S.paint.unsaved) : null,
          isUser ? h('button.btn.small.solid', { disabled: !dirty, on: { click: saveSame } }, S.paint.save) : null,
          h('button.btn.small', { class: isUser ? '' : 'solid', on: { click: saveAs } }, S.paint.saveAs),
          dirty ? h('button.btn.small.ghost', { on: { click: discard } }, S.paint.discard) : null,
          h('span.grow'),
          h('button.btn.small.ghost', { title: S.paint.export, on: { click: () => downloadText(`${draft.id}.craftbert-theme.json`, JSON.stringify(stripMeta(draft), null, 2)) } }, icon('upload', 13), h('span.sr-only', S.paint.export)),
          h('button.btn.small.ghost', { title: S.paint.import, on: { click: importTheme } }, icon('download', 13), h('span.sr-only', S.paint.import)),
          isUser ? h('button.btn.small.ghost.danger', { title: S.paint.delete, on: { click: del } }, icon('trash', 13), h('span.sr-only', S.paint.delete)) : null)));
    }

    const saveAs = async () => {
      const name = await promptDialog(S.paint.saveAs, { label: S.paint.saveAsPrompt, value: draft.name + ' (eigen)' });
      if (!name) return;
      const id = 'eigen-' + name.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') + '-' + Date.now().toString(36).slice(-3);
      try {
        const t = await saveUserTheme({ ...draft, id, name, author: 'du' });
        clearDraft(); await setGlobalTheme(t.id); begin(); renderForm(); renderHeader();
        toast(fmt(S.paint.saved, { name }));
      } catch (e) { toastError(e); }
    };
    const saveSame = async () => {
      try { await saveUserTheme(draft); clearDraft(); await setGlobalTheme(draft.id); begin(); renderHeader(); toast(fmt(S.paint.saved, { name: draft.name })); } catch (e) { toastError(e); }
    };
    const discard = () => { clearDraft(); begin(); renderForm(); renderHeader(); };
    const del = async () => {
      if (!(await confirmDialog(fmt(S.paint.deleteConfirm, { name: draft.name }), { danger: true, ok: S.paint.delete }))) return;
      try { await deleteUserTheme(draft.id); begin(); renderForm(); renderHeader(); } catch (e) { toastError(e); }
    };
    const importTheme = async () => {
      const f = await pickFileText('.json,application/json');
      if (!f) return;
      try {
        const t = JSON.parse(f.text);
        if (!t.id || !t.colors) throw new Error('„id“ oder „colors“ fehlt');
        const saved = await saveUserTheme(normalize({ ...t, id: 'eigen-' + String(t.id).replace(/[^\w-]/g, '') }));
        await setGlobalTheme(saved.id); begin(); renderForm(); renderHeader();
        toast(fmt(S.paint.imported, { name: saved.name }));
      } catch (e) { toast(fmt(S.paint.importFailed, { msg: e.message }), { kind: 'error' }); }
    };

    // ---------- form controls bound to draft paths
    const get = (path) => path.split('.').reduce((o, k) => o?.[k], draft);
    const set = (path, v) => { const ks = path.split('.'); const last = ks.pop(); ks.reduce((o, k) => (o[k] ??= {}), draft)[last] = v; };
    const sel = (label, path, options, names) => {
      const s = h('select', options.map((o) => h('option', { value: o, selected: get(path) === o }, names?.[o] || o)));
      s.addEventListener('change', () => { set(path, s.value); push(); });
      return h('label.field', label, s);
    };
    const range = (label, path, min, max, step, unit = '') => {
      const out = h('output.num', get(path) + unit);
      const r = h('input', { type: 'range', min, max, step, value: get(path) });
      r.addEventListener('input', () => { set(path, Number(r.value)); out.textContent = r.value + unit; pushSoon(); });
      return h('label.field', h('span', label, ' ', out), r);
    };
    const color = (label, path) => {
      const c = h('input', { type: 'color', value: get(path) });
      c.addEventListener('input', () => { set(path, c.value); pushSoon(); });
      return h('label', c, label);
    };

    function renderForm() {
      clear(form);
      const tapes = h('div.tape-row', draft.tapes.map((t, i) => {
        const c = h('input', { type: 'color', value: t, 'aria-label': `${S.paint.tapes} ${i + 1}` });
        c.addEventListener('input', () => { draft.tapes[i] = c.value; pushSoon(); });
        return c;
      }));
      const img = h('input', { type: 'text', value: draft.board.image || '', placeholder: 'https://… oder data:image/…' });
      img.addEventListener('change', () => { draft.board.image = img.value.trim(); push(); });
      const imgFile = h('input', { type: 'file', accept: 'image/*', 'aria-label': S.paint.image });
      imgFile.addEventListener('change', () => {
        const f = imgFile.files[0];
        if (!f) return;
        const rd = new FileReader();
        rd.onload = () => { draft.board.image = rd.result; img.value = '(Datei) ' + f.name; push(); };
        rd.readAsDataURL(f);
      });
      const css = h('textarea', { rows: 5, spellcheck: false, 'aria-label': S.paint.css }, draft.css || '');
      css.addEventListener('input', () => { draft.css = css.value; pushSoon(); });

      form.append(
        h('div.preview', { 'aria-label': S.paint.preview },
          h('div.mini', { style: { '--tape': 'var(--tape-0)' } },
            h('span.panel-title', { style: { justifySelf: 'start' } }, icon('instances', 14), h('span.txt', S.paint.previewTitle)),
            h('span', S.paint.previewText),
            h('div.row', h('button.start.compact', { type: 'button', tabindex: -1 }, icon('play', 13), S.instances.start), h('button.btn.small', { type: 'button', tabindex: -1 }, S.detail.clone), h('span.badge.up', 'Update')),
            h('div.screen', { style: { margin: 0, flex: 'none', fontSize: '11px' } }, h('div.ln.WARN', '[main/WARN] Mixin apply failed')))),
        h('fieldset', h('legend', S.paint.colors), h('div.color-grid', COLOR_KEYS.map((k) => color(S.paint.colorNames[k], 'colors.' + k)))),
        h('fieldset', h('legend', S.paint.tapes), tapes),
        h('fieldset', h('legend', S.paint.type), h('div.settings-grid',
          sel(S.paint.uiFont, 'fonts.ui', FONTS), sel(S.paint.titleFont, 'fonts.title', FONTS), sel(S.paint.monoFont, 'fonts.mono', FONTS),
          range(S.paint.size, 'fonts.size', 11, 18, 0.5, ' px'), range(S.paint.titleWidth, 'fonts.titleWidth', 62, 125, 1, ' %'), range(S.paint.titleWeight, 'fonts.titleWeight', 300, 900, 50),
          sel(S.paint.title, 'title', TITLES, S.paint.titles))),
        h('fieldset', h('legend', S.paint.shape), h('div.settings-grid',
          range(S.paint.radius, 'shape.radius', 0, 18, 1, ' px'), range(S.paint.ctlRadius, 'shape.controlRadius', 0, 16, 1, ' px'),
          range(S.paint.pegSpacing, 'peg.spacing', 20, 40, 1, ' px'), range(S.paint.holeSize, 'peg.hole', 0, 0.45, 0.01),
          sel(S.paint.pegStyle, 'peg.style', PEG_STYLES, S.paint.pegStyles), sel(S.paint.hook, 'hook', HOOKS, S.paint.hooks),
          sel(S.paint.shadow, 'shadow', SHADOWS, S.paint.shadows), range(S.paint.tilt, 'tilt', 0, 3, 0.1, '°'))),
        h('fieldset', h('legend', S.paint.board), h('div.settings-grid',
          sel(S.paint.texture, 'board.texture', TEXTURES, S.paint.textures),
          range(S.paint.blur, 'blur', 0, 20, 1, ' px'), range(S.paint.plateOpacity, 'plateOpacity', 0.5, 1, 0.01),
          h('label.field.wide', S.paint.image, h('div.row', h('div.grow', img), imgFile)),
          range(S.paint.imageOpacity, 'board.imageOpacity', 0, 1, 0.05),
          sel(S.paint.motionLevel, 'motion', MOTIONS, S.paint.motions))),
        h('fieldset', h('legend', S.paint.css), h('p.small.muted', { style: { margin: '0 0 6px' } }, S.paint.cssHint), css),
      );
    }

    begin();
    renderHeader();
    renderForm();
    const offs = [
      bus.on('themes_changed', () => { if (!dirty) begin(); renderHeader(); }),
      store.sub('selectedId', renderHeader),
    ];
    return () => { offs.forEach((f) => f()); if (dirty) clearDraft(); };
  },
};

function stripMeta(t) { const c = structuredClone(t); delete c.bundled; delete c.plugin; return c; }
