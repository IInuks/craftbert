// Second E2E step: launch the instance created by e2e.js again (no downloads).
(async () => {
  const T = window.__TAURI__;
  const log = (m) => T.core.invoke('dev_log', { msg: 'E2E ' + m });
  try {
    const { api, on } = await import('./js/api.js');
    const id = 'e2e-fabric';
    on('log_line', (l) => { if (/Setting user|Backend library|OpenAL|Sound engine|Created:|GLFW/.test(l.text) || l.level === 'ERROR' || l.level === 'FATAL') log('GAME [' + l.level + '/' + l.thread + '] ' + l.text); });
    on('instance_state', (s) => log('STATE ' + JSON.stringify(s)));
    on('instance_exit', async (e) => {
      log('EXIT ' + JSON.stringify(e));
      const me = (await api.instanceList()).find((i) => i.id === id);
      log('after exit playtime_s=' + me.playtime_s + ' last_played=' + me.last_played + ' status=' + me.status);
      log('snapshots ' + JSON.stringify((await api.snapshotList(id)).map((s) => s.reason)));
      log('stats ' + JSON.stringify((await api.statsGet()).instances));
    });
    const accs = await api.authAccounts();
    const r = await api.instanceLaunch(id, accs.active);
    log('launched pid=' + r.pid);
  } catch (e) {
    log('ERR ' + JSON.stringify(e) + ' ' + (e && e.stack));
  }
})();
