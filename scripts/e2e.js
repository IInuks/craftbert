// End-to-end smoke test for the real app (not part of the UI).
// Run: CRAFTBERT_DATA=/tmp/x CRAFTBERT_E2E=scripts/e2e.js scripts/craftbert.sh
// The app evaluates this file in the page 3 s after start; results go to the app log
// (lines from target craftbert::page). It uses the same api.js the UI uses, so every
// call goes through the real Tauri IPC.
(async () => {
  const T = window.__TAURI__;
  const log = (m) => T.core.invoke('dev_log', { msg: 'E2E ' + m });
  try {
    const { api, on } = await import('./js/api.js');
    const { loadedPlugins } = await import('./js/plugins.js');
    log('plugins loaded: ' + JSON.stringify(loadedPlugins().map((p) => p.id)));
    log('app ' + JSON.stringify(await api.appInfo()));
    const news = await api.newsList();
    log('news ' + news.length + ' first=' + (news[0] && news[0].title));

    const waitJob = (id) => new Promise((res) => {
      const off = on('job_progress', (j) => {
        if (j.id === id && j.state !== 'running') { off(); res(j); }
      });
    });

    const inst = await api.instanceCreate({ name: 'E2E Fabric', mc_version: '1.21.4', loader: { kind: 'fabric', version: null }, group: 'Test', icon: null });
    log('created ' + inst.id + ' status=' + inst.status);
    const res = await api.modsSearch('sodium', { kind: 'mod', sort: 'relevance', sources: [], mc_version: '1.21.4', loader: 'fabric', offset: 0, limit: 10 });
    log('search hits=' + res.hits.length + ' first=' + res.hits[0].title + ' disabled=' + JSON.stringify(res.sources_disabled));
    const hit = res.hits.find((h) => h.key === 'sodium') || res.hits[0];
    const plan = await api.modsResolve(inst.id, { key: hit.key, source: hit.sources[0] });
    log('plan ' + JSON.stringify({ title: plan.project.title, file: plan.version.file, deps: plan.dependencies.map((d) => d.title), conflicts: plan.conflicts, total: plan.total_size }));
    const { job_id } = await api.modsApply(inst.id, plan);
    const job = await waitJob(job_id);
    log('apply job ' + job.state + ' ' + (job.error || ''));
    const mods = await api.modsInstalled(inst.id);
    log('installed ' + JSON.stringify(mods.map((m) => `${m.name} ${m.version} ${m.source}`)));
    log('snapshots ' + JSON.stringify((await api.snapshotList(inst.id)).map((s) => s.reason + ' mods=' + s.mods_count)));
    const check = await api.prelaunchCheck(inst.id);
    log('check ok=' + check.ok + ' ' + JSON.stringify(check.issues.map((i) => i.level + ':' + i.code)));

    const acc = await api.authAddOffline('Dev');
    log('account ' + acc.name + ' ' + acc.kind);
    on('log_line', (l) => { if (/Setting user|Loading Minecraft|Backend library/.test(l.text)) log('GAME [' + l.level + '/' + l.thread + '] ' + l.text); });
    on('instance_state', (s) => log('STATE ' + JSON.stringify(s)));
    on('instance_exit', async (e) => {
      log('EXIT ' + JSON.stringify(e));
      const list = await api.instanceList();
      const me = list.find((i) => i.id === inst.id);
      log('after exit playtime_s=' + me.playtime_s + ' last_played=' + me.last_played + ' status=' + me.status);
      log('stats ' + JSON.stringify((await api.statsGet()).instances));
    });
    let lastStage = '';
    on('job_progress', (j) => { if (j.stage !== lastStage) { lastStage = j.stage; log('JOB ' + j.title + ': ' + j.stage + ' ' + j.state); } });
    const r = await api.instanceLaunch(inst.id, acc.id);
    log('launched pid=' + r.pid);
  } catch (e) {
    log('ERR ' + JSON.stringify(e) + ' ' + (e && e.stack));
  }
})();
