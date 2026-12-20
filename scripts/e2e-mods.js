// End-to-end test of the mod browser in the real app (not part of the UI).
// Run: CRAFTBERT_DATA=/tmp/x CRAFTBERT_E2E=scripts/e2e-mods.js scripts/craftbert.sh
// Drives the real DOM: popular mods with an empty search, page 2, back, install Mod Menu
// with one click (no plan dialog) -> Fabric API comes along, detail dialog with gallery.
// "SHOT <name>" lines mark moments for an outside screenshot (the script waits 3 s there).
(async () => {
  const T = window.__TAURI__;
  const log = (m) => T.core.invoke('dev_log', { msg: 'E2E ' + m });
  const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
  const until = async (f, ms = 30000) => { const t = Date.now(); while (Date.now() - t < ms) { const v = f(); if (v) return v; await sleep(150); } throw new Error('timeout'); };
  const shot = async (name) => { log('SHOT ' + name); await sleep(3000); };
  try {
    const { api, on } = await import('./js/api.js');
    const { select } = await import('./js/store.js');
    const { switchLayout, panelBody } = await import('./js/board.js');
    await switchLayout('basteln');

    const inst = await api.instanceCreate({ name: 'E2E Fabric', mc_version: '1.21.4', loader: { kind: 'fabric', version: null }, group: 'Test', icon: null });
    log('created ' + inst.id);
    await sleep(800);
    select(inst.id);
    const body = await until(() => panelBody('browser'));
    const rows = () => [...body.querySelectorAll('.hit')];
    const titles = () => rows().map((l) => l.querySelector('.link-btn').textContent);
    const pageLbl = () => body.querySelector('.pager-n').textContent;
    const status = () => body.querySelector('[role=status]').textContent;
    const waitLoaded = () => until(() => !body.querySelector('[role=status] .spinner') && rows().length);

    await sleep(1500);
    await waitLoaded();
    log('page1 status="' + status() + '" pager="' + pageLbl() + '" rows=' + rows().length + ' titles=' + JSON.stringify(titles()));
    await sleep(4000);
    const imgs = [...body.querySelectorAll('.hit .ico img')];
    log('icons: img=' + imgs.length + ' loaded=' + imgs.filter((i) => i.complete && i.naturalWidth > 0).length + ' plates-with-img=' + body.querySelectorAll('.ico.has-img').length + ' first=' + (imgs[0] && imgs[0].src));
    await shot('page1');

    const page1 = titles();
    body.querySelector('.pager button[aria-label="Nächste Seite"]').click();
    await until(() => pageLbl().startsWith('Seite 2'));
    await waitLoaded();
    log('page2 pager="' + pageLbl() + '" titles=' + JSON.stringify(titles()) + ' overlap=' + titles().filter((t) => page1.includes(t)).length + ' focus=' + document.activeElement.getAttribute('aria-label'));
    await sleep(2500);
    await shot('page2');
    body.querySelector('.pager button[aria-label="Vorherige Seite"]').click();
    await until(() => pageLbl().startsWith('Seite 1'));
    await waitLoaded();

    let row = rows().find((l) => l.querySelector('.link-btn').textContent === 'Mod Menu');
    if (!row) {
      log('Mod Menu not on page 1, searching');
      const q = body.querySelector('input[type=search]');
      q.value = 'mod menu';
      q.dispatchEvent(new Event('input'));
      await sleep(600);
      await waitLoaded();
      row = await until(() => rows().find((l) => l.querySelector('.link-btn').textContent === 'Mod Menu'));
    }
    const btn = row.querySelector('.acts .solid');
    log('Mod Menu button before="' + btn.textContent + '"');
    const states = new Set();
    const watch = setInterval(() => { const b = rows().find((l) => l.querySelector('.link-btn').textContent === 'Mod Menu')?.querySelector('.acts .solid'); if (b) states.add(b.textContent); }, 100);
    btn.click();
    await sleep(400);
    log('dialogs open after click=' + document.querySelectorAll('dialog[open]').length);
    await until(() => [...document.querySelectorAll('.toast')].some((t) => /installiert|nicht installiert/.test(t.textContent)), 60000);
    log('toasts=' + JSON.stringify([...document.querySelectorAll('.toast')].map((t) => t.textContent)));
    await shot('installed');
    clearInterval(watch);
    log('button states=' + JSON.stringify([...states]));
    const mods = await api.modsInstalled(inst.id);
    log('installed ' + JSON.stringify(mods.map((m) => `${m.name} ${m.version} ${m.source}`)));
    log('snapshots ' + JSON.stringify((await api.snapshotList(inst.id)).map((s) => s.reason)));

    // Transitive: Inventory Profiles Next -> libIPN -> Fabric Language Kotlin (+ Fabric API already there).
    const r = await api.modsSearch('inventory profiles next', { kind: 'mod', sort: 'relevance', sources: [], mc_version: '1.21.4', loader: 'fabric', offset: 0, limit: 5 });
    const ipn = r.hits.find((x) => x.key === 'inventory-profiles-next') || r.hits[0];
    const plan = await api.modsResolve(inst.id, { key: ipn.key, source: ipn.sources[0] });
    log('plan ' + ipn.title + ' deps=' + JSON.stringify(plan.dependencies.map((d) => d.title + (d.already_installed ? ' (da)' : ''))) + ' conflicts=' + JSON.stringify(plan.conflicts));

    // Detail view with gallery
    row = rows().find((l) => l.querySelector('.link-btn').textContent === 'Mod Menu') || rows()[0];
    row.querySelector('.link-btn').click();
    const dlg = await until(() => { const d = document.querySelector('dialog[open]'); return d && d.querySelector('.mod-detail') && !d.querySelector('.mod-detail .spinner') && d; });
    await sleep(3000);
    const gal = [...dlg.querySelectorAll('.gallery img')];
    log('detail "' + dlg.querySelector('h2').textContent + '" gallery imgs=' + gal.length + ' loaded=' + gal.filter((i) => i.complete && i.naturalWidth > 0).length + ' btn="' + dlg.querySelector('.dlg-foot .solid').textContent + '" first=' + (gal[0] && gal[0].src));
    await shot('detail');
    dlg.querySelector('.head-btn').click();

    // Something with a big gallery
    const q = body.querySelector('input[type=search]');
    q.value = 'sodium';
    q.dispatchEvent(new Event('input'));
    await sleep(700);
    await waitLoaded();
    const so = rows().find((l) => l.querySelector('.link-btn').textContent === 'Sodium') || rows()[0];
    so.querySelector('.link-btn').click();
    const d2 = await until(() => document.querySelector('dialog[open] .gallery') && document.querySelector('dialog[open]'));
    await sleep(3500);
    const g2 = [...d2.querySelectorAll('.gallery img')];
    log('detail2 "' + d2.querySelector('h2').textContent + '" gallery imgs=' + g2.length + ' loaded=' + g2.filter((i) => i.complete && i.naturalWidth > 0).length);
    await shot('detail2');
    d2.querySelector('.head-btn').click();
    log('DONE');
  } catch (e) {
    log('ERR ' + JSON.stringify(e) + ' ' + (e && e.stack));
  }
})();
