// Example launch-hook plugin. Shows: beforeLaunch (can cancel), afterExit, modInstalled, storage, commands.
export async function activate(cb) {
  const MB_PER_MOD = 64;

  cb.on('beforeLaunch', ({ instance }) => {
    const need = 2048 + instance.mod_count * MB_PER_MOD;
    if (instance.memory_mb < need / 2) {
      // far too little memory: stop the launch with a reason
      return { cancel: true, reason: `${instance.memory_mb} MB sind für ${instance.mod_count} Mods zu wenig (mindestens ${Math.round(need / 2)} MB).` };
    }
    if (instance.memory_mb < need) cb.notify(`${instance.name}: ${instance.memory_mb} MB ist knapp, empfohlen sind ${need} MB.`);
    return true;
  });

  cb.on('afterExit', async ({ instance, crashed, session_s }) => {
    const log = (await cb.storage.get('sessions')) || [];
    log.unshift({ id: instance.id, name: instance.name, crashed, session_s, at: new Date().toISOString() });
    await cb.storage.set('sessions', log.slice(0, 50));
  });

  cb.on('modInstalled', ({ mods }) => cb.notify(`Neu: ${mods.join(', ')}. Vor dem Start prüfe ich den Speicher.`));

  cb.registerCommand({
    id: 'last-sessions',
    title: 'Startcheck: letzte Sitzungen',
    keywords: 'verlauf sitzung',
    icon: 'clock',
    async run() {
      const log = (await cb.storage.get('sessions')) || [];
      if (!log.length) { cb.notify('Noch keine Sitzung aufgezeichnet.'); return; }
      cb.notify(log.slice(0, 3).map((s) => `${s.name} ${Math.round(s.session_s / 60)} min${s.crashed ? ' (Absturz)' : ''}`).join(', '));
    },
  });
}
