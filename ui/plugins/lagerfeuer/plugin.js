// Example panel plugin: a pixel campfire that burns while an instance runs.
// Uses only the plugin API (cb.ui.h for DOM, cb.instances for state).
const W = 24, H = 26;

export function activate(cb) {
  const { h } = cb.ui;

  cb.registerPanel({
    id: 'feuer',
    title: 'Lagerfeuer',
    icon: 'flame',
    size: { w: 10, h: 11 },
    min: { w: 7, h: 7 },
    mount(body) {
      const canvas = h('canvas', { width: W, height: H, style: { width: '100%', height: '100%', imageRendering: 'pixelated', display: 'block' }, role: 'img' });
      const caption = h('p', { class: 'small muted', style: { margin: '6px 0 0', textAlign: 'center' } });
      body.style.display = 'flex';
      body.style.flexDirection = 'column';
      body.append(h('div', { style: { flex: '1', minHeight: '0', display: 'grid', placeItems: 'center' } }, canvas), caption);
      const ctx = canvas.getContext('2d');
      const heat = new Float32Array(W * H);
      let burning = false, raf = 0, last = 0;
      const reduce = () => document.documentElement.dataset.motion === 'none';

      const update = (list) => {
        const run = list.filter((i) => i.status === 'running');
        burning = run.length > 0;
        caption.textContent = burning ? `Brennt für ${run.map((i) => i.name).join(', ')}` : 'Glut. Starte eine Instanz, dann brennt es.';
        canvas.setAttribute('aria-label', caption.textContent);
        if (reduce()) draw(true);
      };

      const palette = (t) => {
        if (t < 0.12) return null;
        if (t < 0.3) return '#5a1d0c';
        if (t < 0.5) return '#b3361a';
        if (t < 0.7) return '#e8731f';
        if (t < 0.88) return '#f6b73c';
        return '#fff1b8';
      };
      const step = () => {
        for (let x = 0; x < W; x++) {
          const center = 1 - Math.abs(x - W / 2) / (W / 2);
          heat[(H - 3) * W + x] = burning ? Math.random() * center * 1.6 : Math.random() * center * 0.45;
        }
        for (let y = 0; y < H - 3; y++) {
          for (let x = 0; x < W; x++) {
            const s = (y + 1) * W + Math.min(W - 1, Math.max(0, x + Math.round(Math.random() * 2 - 1)));
            heat[y * W + x] = Math.max(0, heat[s] - Math.random() * 0.09);
          }
        }
      };
      const draw = (still) => {
        if (still) { for (let i = 0; i < 30; i++) step(); }
        ctx.clearRect(0, 0, W, H);
        for (let y = 0; y < H - 3; y++) for (let x = 0; x < W; x++) {
          const c = palette(heat[y * W + x]);
          if (c) { ctx.fillStyle = c; ctx.fillRect(x, y, 1, 1); }
        }
        // logs
        ctx.fillStyle = '#5b3a1e'; ctx.fillRect(4, H - 3, 16, 2);
        ctx.fillStyle = '#7a5130'; ctx.fillRect(6, H - 2, 14, 2); ctx.fillRect(3, H - 4, 3, 2); ctx.fillRect(18, H - 4, 3, 2);
      };
      const loop = (t) => {
        raf = requestAnimationFrame(loop);
        if (reduce() || t - last < 70) return;
        last = t; step(); draw(false);
      };
      const off = cb.instances.subscribe(update);
      update(cb.instances.list());
      draw(true);
      raf = requestAnimationFrame(loop);
      return () => { cancelAnimationFrame(raf); off(); };
    },
  });

  cb.registerCommand({ id: 'show', title: 'Lagerfeuer zeigen', keywords: 'feuer plugin', icon: 'flame', run: () => cb.showPanel('feuer') });

  cb.on('afterExit', ({ crashed }) => { if (crashed) console.info('[lagerfeuer] Funkenflug: Absturz'); });

  cb.registerTheme({
    id: 'glut',
    name: 'Glut',
    description: 'Nachtlager: verkohltes Holz, Glutfarben, große Haken.',
    colors: {
      board: '#2a1d17', boardInk: '#f3d9b8', hole: '#120b08', plate: '#3a2a22', plateAlt: '#46342a', ink: '#f6e6d2', inkSoft: '#c4a88e',
      line: '#5a4436', accent: '#ff8a2a', accentInk: '#1d120c', focus: '#ffb35c', danger: '#ff6b5e', ok: '#9bd17a', warn: '#ffc35c',
      screen: '#160e0a', screenInk: '#f3d9b8', hook: '#c9a27a',
    },
    tapes: ['#ff6b3d', '#e0a43a', '#9bd17a', '#ff8a2a', '#c78cff', '#f3d9b8', '#5fc9c4', '#ff8fb1', '#d8c46a'],
    fonts: { ui: 'Archivo', title: 'Archivo', mono: 'Martian Mono', size: 14, titleWidth: 112, titleWeight: 800 },
    shape: { radius: 8, controlRadius: 6 },
    peg: { spacing: 30, hole: 0.28, style: 'round' },
    hook: 'peg', title: 'bar', board: { texture: 'fibre', image: '' }, shadow: 'soft', blur: 0, plateOpacity: 1, tilt: 0, motion: 'full', css: '',
  });
}
