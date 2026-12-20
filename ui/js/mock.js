// Mock backend: implements docs/API.md in memory so the UI runs in a plain browser.
// UI-owned data (themes, layouts, settings, ui state, plugin data) persists in localStorage.
import { parseToml } from './util.js';

const LS = {
  get(k, d) { try { const v = localStorage.getItem('cb.' + k); return v ? JSON.parse(v) : d; } catch { return d; } },
  set(k, v) { localStorage.setItem('cb.' + k, JSON.stringify(v)); },
};

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
const now = () => new Date().toISOString();
const ago = (h) => new Date(Date.now() - h * 3600e3).toISOString();
const err = (code, message) => { throw { code, message }; };

// ---------------------------------------------------------------- data

const MOD_POOL = {
  'sodium': ['Sodium', '0.6.5', 'modrinth', 'AANobbMI'],
  'fabric-api': ['Fabric API', '0.110.5', 'modrinth', 'P7dR8mSH'],
  'lithium': ['Lithium', '0.14.3', 'modrinth', 'gvQqBUqZ'],
  'iris': ['Iris Shaders', '1.8.1', 'modrinth', 'YL57xq9U'],
  'modmenu': ['Mod Menu', '13.0.0', 'modrinth', 'mOgUt4GM'],
  'ferritecore': ['FerriteCore', '7.1.1', 'modrinth', 'uXXizFIs'],
  'xaeros-minimap': ["Xaero's Minimap", '24.6.1', 'curseforge', '263420'],
  'jade': ['Jade', '15.8.2', 'curseforge', '324717'],
  'appleskin': ['AppleSkin', '3.0.6', 'modrinth', 'EsAfCjCV'],
  'create': ['Create', '0.5.1.j', 'curseforge', '328085'],
  'jei': ['Just Enough Items', '15.20.0', 'curseforge', '238222'],
  'farmers-delight': ["Farmer's Delight", '1.2.6', 'curseforge', '398521'],
  'embeddium': ['Embeddium', '1.0.11', 'modrinth', 'sk9rgfiA'],
  'oculus': ['Oculus', '1.8.0', 'curseforge', '581495'],
  'waystones': ['Waystones', '21.1.5', 'curseforge', '245755'],
  'distanthorizons': ['Distant Horizons', '2.3.0-b', 'modrinth', 'uCdwusMi'],
  'entityculling': ['Entity Culling', '1.7.2', 'modrinth', 'NNAgCjsB'],
  'clumps': ['Clumps', '19.0.0.1', 'curseforge', '256717'],
  'emi': ['EMI', '1.1.18', 'modrinth', 'fRiHVvU7'],
  'zoomify': ['Zoomify', '2.14.2', 'modrinth', 'w7ThoJFB'],
  'supplementaries': ['Supplementaries', '3.1.11', 'curseforge', '412082'],
  'mystery.jar': ['mystery.jar', '?', 'unknown', null],
};

function makeMods(keys, updates = {}, disabled = [], sets = {}) {
  return keys.map((k) => {
    const [name, version, source, project_id] = MOD_POOL[k];
    return {
      file: `${k}-${version}.jar`, name, version, source, project_id, kind: 'mod',
      enabled: !disabled.includes(k), set: sets[k] || null,
      update: updates[k] ? { version: updates[k], file: `${k}-${updates[k]}.jar` } : null,
    };
  });
}

function initialDb() {
  const inst = (o) => ({
    java: null, memory_mb: 4096, jvm_args: '', icon: null, look: null, group: null,
    created: ago(24 * 60), status: 'ready', ...o,
  });
  const instances = [
    inst({ id: 'fabric-basis', name: 'Fabric-Basis', mc_version: '1.21.4', loader: { kind: 'fabric', version: '0.16.10' },
      group: 'Alltag', playtime_s: 151200, last_played: ago(3), memory_mb: 6144 }),
    inst({ id: 'vanilla-1214', name: 'Vanilla 1.21.4', mc_version: '1.21.4', loader: { kind: 'vanilla', version: null },
      group: 'Alltag', playtime_s: 21900, last_played: ago(50), memory_mb: 3072 }),
    inst({ id: 'create-fabrik', name: 'Create-Fabrik', mc_version: '1.20.1', loader: { kind: 'forge', version: '47.3.0' },
      group: 'Modpacks', playtime_s: 76500, last_played: ago(26), look: 'kork', memory_mb: 8192,
      jvm_args: '-XX:+UseG1GC -XX:MaxGCPauseMillis=50' }),
    inst({ id: 'atm-ableger', name: 'ATM-Ableger', mc_version: '1.21.1', loader: { kind: 'neoforge', version: '21.1.90' },
      group: 'Modpacks', playtime_s: 9300, last_played: ago(1), look: 'blaupause', memory_mb: 10240, status: 'crashed' }),
    inst({ id: 'quilt-test', name: 'Quilt-Test', mc_version: '1.21.4', loader: { kind: 'quilt', version: '0.27.1' },
      group: 'Versuche', playtime_s: 0, last_played: null, status: 'not_installed' }),
    inst({ id: 'snapshot-25w14', name: 'Snapshot 25w14a', mc_version: '25w14a', loader: { kind: 'vanilla', version: null },
      group: 'Versuche', playtime_s: 1800, last_played: ago(24 * 9), look: 'lochblech' }),
  ];
  const mods = {
    'fabric-basis': makeMods(['fabric-api', 'sodium', 'lithium', 'iris', 'modmenu', 'ferritecore', 'xaeros-minimap',
      'appleskin', 'entityculling', 'zoomify', 'emi', 'mystery.jar'], { sodium: '0.6.6', 'fabric-api': '0.110.7' },
      ['zoomify'], { sodium: 'Leistung', lithium: 'Leistung', ferritecore: 'Leistung', entityculling: 'Leistung' }),
    'vanilla-1214': [],
    'create-fabrik': makeMods(['create', 'jei', 'farmers-delight', 'jade', 'waystones', 'clumps', 'supplementaries'],
      { jei: '15.20.1' }),
    'atm-ableger': makeMods(['embeddium', 'oculus', 'jei', 'jade', 'waystones', 'distanthorizons', 'clumps']),
    'quilt-test': makeMods(['fabric-api', 'modmenu', 'sodium']),
    'snapshot-25w14': [],
  };
  const snaps = (id, list) => list.map(([h, reason, n], i) => ({ id: `${id}-s${i}`, created: ago(h), reason, mods_count: n, size: 1024 * 1024 * (8 + i * 3) }));
  const snapshots = {
    'fabric-basis': snaps('fabric-basis', [[3, 'Vor Update: Sodium 0.6.5', 12], [27, 'Vor Installation: Iris Shaders', 11], [80, 'Von Hand gesichert', 10], [200, 'Vor Installation: Xaero\'s Minimap', 9]]),
    'create-fabrik': snaps('create-fabrik', [[30, 'Vor Installation: Supplementaries', 6], [300, 'Modpack-Import', 5]]),
    'atm-ableger': snaps('atm-ableger', [[1.2, 'Vor Installation: Oculus', 6], [5, 'Ableger von ATM 10', 6]]),
  };
  return { instances, mods, snapshots };
}

const SEARCH_POOL = [
  { key: 'sodium', title: 'Sodium', author: 'jellysquid3', description: 'Moderner Rendering-Ersatz, der die Bildrate deutlich hebt und Ruckler verringert.', downloads: 48_200_000, kinds: ['mod'], loaders: ['fabric', 'quilt', 'neoforge'], categories: ['Leistung'], sources: ['modrinth'], updated: ago(72), color: '#3f8f6b' },
  { key: 'iris', title: 'Iris Shaders', author: 'coderbot', description: 'Shaderpacks laden, kompatibel mit OptiFine-Packs und Sodium.', downloads: 31_900_000, kinds: ['mod'], loaders: ['fabric', 'quilt', 'neoforge'], categories: ['Grafik'], sources: ['modrinth', 'curseforge'], updated: ago(120), color: '#5b4a9c' },
  { key: 'lithium', title: 'Lithium', author: 'jellysquid3', description: 'Optimiert Spiellogik, Physik und KI, ohne das Verhalten zu ändern.', downloads: 27_000_000, kinds: ['mod'], loaders: ['fabric', 'quilt', 'neoforge'], categories: ['Leistung'], sources: ['modrinth'], updated: ago(400), color: '#2e6f9e' },
  { key: 'create', title: 'Create', author: 'simibubi', description: 'Zahnräder, Wellen und Förderbänder: Automatisierung mit sichtbarer Mechanik.', downloads: 92_400_000, kinds: ['mod'], loaders: ['forge', 'neoforge', 'fabric'], categories: ['Technik'], sources: ['curseforge', 'modrinth'], updated: ago(240), color: '#b5832d' },
  { key: 'jei', title: 'Just Enough Items', author: 'mezz', description: 'Rezepte und Gegenstände durchsuchen, direkt im Inventar.', downloads: 310_000_000, kinds: ['mod'], loaders: ['forge', 'neoforge', 'fabric'], categories: ['Hilfen'], sources: ['curseforge', 'modrinth'], updated: ago(30), color: '#3a7d44' },
  { key: 'xaeros-minimap', title: "Xaero's Minimap", author: 'xaero96', description: 'Minikarte mit Wegpunkten, Höhlenansicht und Spielermarkern.', downloads: 120_000_000, kinds: ['mod'], loaders: ['forge', 'neoforge', 'fabric'], categories: ['Karten'], sources: ['curseforge', 'modrinth'], updated: ago(90), color: '#356b8c' },
  { key: 'distanthorizons', title: 'Distant Horizons', author: 'James Seibel', description: 'Level-of-Detail-Gelände weit über die Sichtweite hinaus.', downloads: 14_500_000, kinds: ['mod'], loaders: ['fabric', 'forge', 'neoforge'], categories: ['Grafik', 'Leistung'], sources: ['modrinth', 'curseforge'], updated: ago(160), color: '#7a5c99' },
  { key: 'farmers-delight', title: "Farmer's Delight", author: 'vectorwing', description: 'Kochen, Felder und eine Küche mit Schneidebrett und Kochtopf.', downloads: 75_000_000, kinds: ['mod'], loaders: ['forge', 'neoforge'], categories: ['Essen'], sources: ['curseforge'], updated: ago(500), color: '#a2573a' },
  { key: 'complementary', title: 'Complementary Shaders – Reimagined', author: 'EminGT', description: 'Shaderpack mit klarem Licht und ruhigen Wolken.', downloads: 21_000_000, kinds: ['shader'], loaders: ['iris', 'optifine'], categories: ['Shader'], sources: ['modrinth', 'curseforge'], updated: ago(700), color: '#c78a3b' },
  { key: 'fresh-animations', title: 'Fresh Animations', author: 'FreshLX', description: 'Ressourcenpaket mit neuen Bewegungen für Mobs (braucht ETF/EMF).', downloads: 9_800_000, kinds: ['resourcepack'], loaders: [], categories: ['Ressourcen'], sources: ['modrinth', 'curseforge'], updated: ago(900), color: '#5e8f3a' },
  { key: 'fabulously-optimized', title: 'Fabulously Optimized', author: 'robotkoer', description: 'Modpack: schneller als OptiFine, sieht aus wie Vanilla.', downloads: 18_300_000, kinds: ['modpack'], loaders: ['fabric'], categories: ['Leistung'], sources: ['modrinth', 'curseforge'], updated: ago(48), color: '#2f6d8a' },
  { key: 'atm10', title: 'All the Mods 10', author: 'ATMTeam', description: 'Großes Kitchen-Sink-Modpack mit über 400 Mods.', downloads: 4_100_000, kinds: ['modpack'], loaders: ['neoforge'], categories: ['Abenteuer', 'Technik'], sources: ['curseforge'], updated: ago(20), color: '#7d3b3b' },
  { key: 'waystones', title: 'Waystones', author: 'BlayTheNinth', description: 'Wegsteine bauen und zwischen ihnen reisen.', downloads: 88_000_000, kinds: ['mod'], loaders: ['forge', 'neoforge', 'fabric'], categories: ['Reisen'], sources: ['curseforge', 'modrinth'], updated: ago(110), color: '#6b6b8f' },
  { key: 'bookshelf-dp', title: 'Bücherregale zeigen Bücher', author: 'Vanilla Tweaks', description: 'Datapack: Bücherregale zeigen ihren Inhalt.', downloads: 410_000, kinds: ['datapack'], loaders: ['datapack'], categories: ['Kleinkram'], sources: ['modrinth'], updated: ago(1500), color: '#8f6a3a' },
];

// More entries so the browser has several pages to flip through.
[
  ['modmenu', 'Mod Menu', 'Prospector', 'Liste aller Mods mit Einstellungen im Titelbildschirm.', 61_000_000, ['fabric', 'quilt'], 'Hilfen'],
  ['fabric-api', 'Fabric API', 'modmuss50', 'Gemeinsame Schnittstellen, die fast jede Fabric-Mod braucht.', 140_000_000, ['fabric'], 'Bibliothek'],
  ['entityculling', 'Entity Culling', 'tr7zw', 'Zeichnet keine Wesen hinter Wänden.', 39_000_000, ['fabric', 'forge', 'neoforge'], 'Leistung'],
  ['ferritecore', 'FerriteCore', 'malte0811', 'Spart Arbeitsspeicher, besonders in großen Packs.', 52_000_000, ['fabric', 'forge', 'neoforge'], 'Leistung'],
  ['appleskin', 'AppleSkin', 'squeek502', 'Zeigt Sättigung und Erschöpfung neben der Hungerleiste.', 70_000_000, ['fabric', 'forge', 'neoforge'], 'Hilfen'],
  ['journeymap', 'JourneyMap', 'techbrew', 'Echtzeit-Karte im Spiel und im Browser.', 95_000_000, ['fabric', 'forge', 'neoforge'], 'Karten'],
  ['cloth-config', 'Cloth Config API', 'shedaniel', 'Einstellungsbildschirme für andere Mods.', 110_000_000, ['fabric', 'forge', 'neoforge'], 'Bibliothek'],
  ['modernfix', 'ModernFix', 'embeddedt', 'Schnellerer Start und weniger Speicher.', 30_000_000, ['fabric', 'forge', 'neoforge'], 'Leistung'],
  ['zoomify', 'Zoomify', 'isXander', 'Zoomen wie mit OptiFine, aber feiner einstellbar.', 15_000_000, ['fabric', 'neoforge'], 'Hilfen'],
  ['continuity', 'Continuity', 'PepperCode1', 'Verbundene Texturen für Glas und Bücherregale.', 22_000_000, ['fabric', 'quilt'], 'Grafik'],
  ['indium', 'Indium', 'comp500', 'Rendering-API-Brücke für Sodium.', 25_000_000, ['fabric', 'quilt'], 'Bibliothek'],
  ['lambdynamiclights', 'LambDynamicLights', 'LambdAurora', 'Fackeln in der Hand leuchten.', 28_000_000, ['fabric', 'quilt'], 'Grafik'],
  ['dynamic-fps', 'Dynamic FPS', 'juliand665', 'Weniger Bilder pro Sekunde im Hintergrund.', 26_000_000, ['fabric', 'forge', 'neoforge'], 'Leistung'],
  ['krypton', 'Krypton', 'astei', 'Schlankerer Netzwerk-Code.', 12_000_000, ['fabric'], 'Leistung'],
  ['debugify', 'Debugify', 'isXander', 'Behebt viele kleine Fehler des Spiels.', 9_000_000, ['fabric'], 'Fehlerbehebung'],
  ['yacl', 'YetAnotherConfigLib', 'isXander', 'Bibliothek für Einstellungsseiten.', 48_000_000, ['fabric', 'neoforge'], 'Bibliothek'],
  ['architectury', 'Architectury API', 'shedaniel', 'Gemeinsame Basis für Mods auf mehreren Loadern.', 90_000_000, ['fabric', 'forge', 'neoforge'], 'Bibliothek'],
  ['mouse-tweaks', 'Mouse Tweaks', 'YaLTeR', 'Inventar mit Mausrad und Ziehen sortieren.', 85_000_000, ['fabric', 'forge', 'neoforge'], 'Hilfen'],
  ['inventory-profiles', 'Inventory Profiles Next', 'Mirinimi', 'Sortieren, Nachfüllen und Profile fürs Inventar.', 11_000_000, ['fabric', 'forge', 'neoforge'], 'Hilfen'],
  ['controlling', 'Controlling', 'Jaredlll08', 'Tastenbelegung durchsuchen.', 100_000_000, ['fabric', 'forge', 'neoforge'], 'Hilfen'],
  ['jade', 'Jade', 'Snownee', 'Zeigt an, worauf du schaust.', 105_000_000, ['fabric', 'forge', 'neoforge'], 'Hilfen'],
  ['emi', 'EMI', 'emilyploszaj', 'Rezeptanzeige mit Lesezeichen und Verlauf.', 13_000_000, ['fabric', 'forge', 'neoforge'], 'Hilfen'],
  ['chat-heads', 'Chat Heads', 'dzwdz', 'Spielerköpfe neben Chatnachrichten.', 10_000_000, ['fabric', 'forge', 'neoforge'], 'Kleinkram'],
  ['better-ping', 'Better Ping Display', 'Quintinity', 'Ping als Zahl in der Spielerliste.', 8_000_000, ['fabric', 'forge'], 'Kleinkram'],
  ['skin-layers', '3D Skin Layers', 'tr7zw', 'Die zweite Skin-Ebene wird plastisch.', 41_000_000, ['fabric', 'forge', 'neoforge'], 'Grafik'],
  ['clumps', 'Clumps', 'Jaredlll08', 'Erfahrungskugeln verschmelzen.', 98_000_000, ['fabric', 'forge', 'neoforge'], 'Leistung'],
  ['travelers-backpack', "Traveler's Backpack", 'Tiviacz1337', 'Rucksäcke mit Tanks und Werkbank.', 33_000_000, ['fabric', 'forge', 'neoforge'], 'Ausrüstung'],
  ['lootr', 'Lootr', 'noobanidus', 'Jede Kiste hat Beute für jeden Spieler.', 20_000_000, ['fabric', 'forge', 'neoforge'], 'Abenteuer'],
].forEach(([key, title, author, description, downloads, loaders, cat], i) => SEARCH_POOL.push({
  key, title, author, description, downloads, kinds: ['mod'], loaders, categories: [cat],
  sources: i % 3 === 0 ? ['modrinth', 'curseforge'] : ['modrinth'], updated: ago(20 + i * 37), color: ['#3f8f6b', '#5b4a9c', '#2e6f9e', '#b5832d', '#3a7d44', '#356b8c', '#7a5c99', '#a2573a'][i % 8],
}));
// Icons: generated pixel-art SVGs for most entries; a few stay without (fallback letter plate).
SEARCH_POOL.forEach((m, i) => { if (i % 7 !== 3) m.icon_url = pixelIcon(m.key, m.color); });

/** Project id of a pool entry on a source (the real one when the instance mods use it). */
function pidFor(m, source) {
  const known = MOD_POOL[m.key];
  if (known && known[2] === source) return known[3];
  return source === 'modrinth' ? m.key.slice(0, 8) : String(hash32(m.key));
}

function pixelIcon(seed, color) {
  let x = hash32(seed) + 1;
  const rnd = () => ((x = (x * 1103515245 + 12345) >>> 0) / 2 ** 32);
  let cells = '';
  for (let r = 0; r < 8; r++) for (let c = 0; c < 4; c++) {
    if (rnd() < 0.55) {
      const shade = rnd() < 0.3 ? '#fff' : rnd() < 0.5 ? '#0003' : color;
      cells += `<rect x="${c}" y="${r}" width="1" height="1" fill="${shade}"/><rect x="${7 - c}" y="${r}" width="1" height="1" fill="${shade}"/>`;
    }
  }
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="-1 -1 10 10" shape-rendering="crispEdges"><rect x="-1" y="-1" width="10" height="10" fill="#1c2329"/>${cells}</svg>`;
  return 'data:image/svg+xml,' + encodeURIComponent(svg);
}

function sceneImage(seed, n, color) {
  let x = hash32(seed + n) + 3;
  const rnd = () => ((x = (x * 1103515245 + 12345) >>> 0) / 2 ** 32);
  const sky = ['#9cc6e8', '#f2c48d', '#2b3550', '#b9d7c4'][n % 4];
  let hills = '';
  for (let k = 0; k < 3; k++) {
    let d = `M0 ${110 + k * 25}`;
    for (let px = 0; px <= 320; px += 16) d += ` L${px} ${Math.round(90 + k * 25 + rnd() * 30)}`;
    hills += `<path d="${d} L320 180 L0 180Z" fill="${color}" opacity="${0.45 + k * 0.25}"/>`;
  }
  const svg = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 320 180"><rect width="320" height="180" fill="${sky}"/><circle cx="${60 + rnd() * 200}" cy="40" r="16" fill="#fff8"/>${hills}</svg>`;
  return 'data:image/svg+xml,' + encodeURIComponent(svg);
}

const NEWS = [
  { id: 'n1', kind: 'snapshot', version: '25w14a', title: 'Snapshot 25w14a', date: ago(24 * 9), body: 'Neue Glühwürmchen-Büsche, geänderte Laubfarben in Sümpfen und ein neuer Befehl /test. Mods für 1.21.4 laufen hier meist nicht.', url: 'https://www.minecraft.net/de-de/article/minecraft-snapshot-25w14a' },
  { id: 'n2', kind: 'release', version: '1.21.4', title: 'Minecraft 1.21.4 – The Garden Awakens', date: ago(24 * 110), body: 'Blasser Garten, Knarz, Harz-Blöcke. Fabric, Quilt und NeoForge sind bereits verfügbar.', url: 'https://www.minecraft.net/de-de/article/minecraft-java-edition-1-21-4' },
  { id: 'n3', kind: 'launcher', version: '0.1.0', title: 'craftbert 0.1: das Lochbrett', date: ago(2), body: 'Panels frei aufhängen, Themes im Lackierer ändern, Zeitkapsel vor jeder Mod-Änderung. Strg+K öffnet alles.', url: null },
  { id: 'n4', kind: 'release', version: '1.21.1', title: 'Minecraft 1.21.1', date: ago(24 * 220), body: 'Fehlerbehebungen für Tricky Trials. Viele große Modpacks bleiben auf dieser Version.', url: 'https://www.minecraft.net/de-de/article/minecraft-java-edition-1-21-1' },
];

const VERSIONS = [
  ['25w14a', 'snapshot'], ['25w10a', 'snapshot'], ['1.21.4', 'release'], ['1.21.3', 'release'], ['1.21.2', 'release'],
  ['1.21.1', 'release'], ['1.21', 'release'], ['1.20.6', 'release'], ['1.20.4', 'release'], ['1.20.1', 'release'],
  ['1.19.4', 'release'], ['1.19.2', 'release'], ['1.18.2', 'release'], ['1.16.5', 'release'], ['1.12.2', 'release'],
  ['1.8.9', 'release'], ['b1.7.3', 'old_beta'],
].map(([id, kind], i) => ({ id, kind, released: ago(24 * (9 + i * 60)) }));

const LOADER_VERSIONS = {
  fabric: ['0.16.10', '0.16.9', '0.16.7', '0.15.11'],
  quilt: ['0.27.1', '0.27.0', '0.26.4'],
  forge: ['54.0.12', '53.0.33', '47.3.0', '47.2.20'],
  neoforge: ['21.4.111-beta', '21.1.90', '21.1.77', '20.4.237'],
};

const JAVA = [
  { path: '~/.local/share/craftbert/meta/java/java-runtime-delta/bin/java', version: '21.0.5', vendor: 'Mojang (Microsoft)', managed: true },
  { path: '~/.local/share/craftbert/meta/java/java-runtime-gamma/bin/java', version: '17.0.8', vendor: 'Mojang (Microsoft)', managed: true },
  { path: '/usr/lib/jvm/java-21-openjdk/bin/java', version: '21.0.6', vendor: 'OpenJDK', managed: false },
];

const DEFAULT_SETTINGS = {
  data_dir: '~/.local/share/craftbert',
  curseforge_key: '',
  msa_client_id: '7f3c0de2-demo-4b4b-9a51-craftbert',
  default_java: null,
  default_memory_mb: 4096,
  default_jvm_args: '',
  language: 'de',
  instance_looks: true,
  motion: 'system',
  close_on_launch: false,
};

const SETS = [
  { id: 'leistung', name: 'Leistung', mods: ['Sodium', 'Lithium', 'FerriteCore', 'Entity Culling'], instances: ['fabric-basis'] },
  { id: 'karte', name: 'Karte + Hilfen', mods: ["Xaero's Minimap", 'Jade', 'AppleSkin'], instances: [] },
];

// ---------------------------------------------------------------- mock factory

export function createMock() {
  const db = initialDb();
  const listeners = new Map();
  const jobs = new Map();
  const running = new Map();
  let accounts = LS.get('accounts', null) || {
    active: 'acc-steve',
    accounts: [
      { id: 'acc-steve', name: 'Steve_Werkt', uuid: '069a79f4-44e9-4726-a5be-fca90e38aaf5', kind: 'msa', state: 'ok', expires: ago(-20) },
      { id: 'acc-alex', name: 'Alex_Baut', uuid: '853c80ef-3c37-49fd-aa49-938b674adae6', kind: 'msa', state: 'expired', expires: ago(30) },
      { id: 'acc-dev', name: 'Dev', uuid: '00000000-0000-3000-8000-000000000dev', kind: 'offline', state: 'ok', expires: null },
    ],
  };
  const flows = new Map();
  const days = Array.from({ length: 14 }, (_, i) => ({
    date: ago(24 * (13 - i)).slice(0, 10),
    seconds: [0, 3600, 5400, 0, 7200, 1800, 0, 9000, 4200, 0, 2400, 6600, 3000, 2700][i],
  }));

  const emit = (ev, payload) => (listeners.get(ev) || []).slice().forEach((cb) => cb(payload));
  const findInst = (id) => db.instances.find((i) => i.id === id) || err('not_found', `Instanz ${id} gibt es nicht.`);
  const setStatus = (inst, status) => { inst.status = status; emit('instance_state', { id: inst.id, status }); };

  function snapshot(id, reason) {
    const list = (db.snapshots[id] ||= []);
    list.unshift({ id: `${id}-s${Date.now()}`, created: now(), reason, mods_count: (db.mods[id] || []).length, size: 9 * 1024 * 1024 });
  }

  function startJob(title, instanceId, total, unit, stages, onDone, speed = 6_000_000) {
    const job = { id: 'job-' + Math.random().toString(36).slice(2, 8), title, instance_id: instanceId, stage: stages[0],
      done: 0, total, unit, speed_bps: unit === 'bytes' ? speed : null, state: 'running', error: null, started: now() };
    jobs.set(job.id, job);
    emit('job_progress', { ...job });
    const tick = setInterval(() => {
      if (job.state !== 'running') { clearInterval(tick); return; }
      const step = unit === 'bytes' ? job.speed_bps / 5 * (0.6 + Math.random() * 0.8) : Math.max(1, total / 25);
      job.done = Math.min(total, job.done + step);
      job.stage = stages[Math.min(stages.length - 1, Math.floor(job.done / total * stages.length))];
      if (job.done >= total) { job.state = 'done'; clearInterval(tick); }
      emit('job_progress', { ...job });
      if (job.state === 'done') onDone?.();
    }, 200);
    return job;
  }

  const logLine = (id, level, thread, text) => emit('log_line', { instance_id: id, ts: now(), level, thread, text });

  function bootLog(inst, acc) {
    const L = inst.loader.kind;
    const lines = [
      ['INFO', 'main', `Loading Minecraft ${inst.mc_version}${L !== 'vanilla' ? ` with ${L[0].toUpperCase() + L.slice(1)} Loader ${inst.loader.version}` : ''}`],
      ['INFO', 'main', `Setting user: ${acc.name}`],
      ['INFO', 'Render thread', 'Backend library: LWJGL version 3.3.3+5'],
      ...(db.mods[inst.id] || []).filter((m) => m.enabled).slice(0, 6).map((m) => ['INFO', 'main', `Loaded mod ${m.name} ${m.version}`]),
      ['WARN', 'Render thread', 'Missing sound for event: minecraft:item.goat_horn.play'],
      ['INFO', 'Render thread', 'OpenAL initialized on device Built-in Audio Analog Stereo'],
      ['INFO', 'Render thread', 'Sound engine started'],
      ['INFO', 'Render thread', 'Created: 1024x512x4 minecraft:textures/atlas/blocks.png-atlas'],
    ];
    const crash = inst.id === 'atm-ableger';
    if (crash) {
      lines.push(
        ['WARN', 'main', 'Mixin apply for mod oculus failed oculus.mixins.json:MixinLevelRenderer from mod oculus'],
        ['ERROR', 'main', 'org.spongepowered.asm.mixin.transformer.throwables.MixinTransformerError: An unexpected critical error was encountered'],
        ['ERROR', 'main', 'Caused by: InvalidInjectionException: @Inject(renderLevel) has no targets in net.minecraft.client.renderer.LevelRenderer'],
        ['FATAL', 'main', '---- Minecraft Crash Report ---- // Who set us up the TNT?'],
      );
    } else {
      lines.push(['INFO', 'Render thread', 'Loaded 1247 recipes'], ['INFO', 'Server thread', 'Preparing spawn area: 84%'], ['INFO', 'Render thread', 'Joined world „Lochbrett-Welt“']);
    }
    let i = 0;
    const t = setInterval(() => {
      const r = running.get(inst.id);
      if (!r) { clearInterval(t); return; }
      if (i < lines.length) { const [lv, th, tx] = lines[i++]; logLine(inst.id, lv, th, tx); return; }
      if (crash) { clearInterval(t); exit(inst, -1, true); return; }
      if (Math.random() < 0.2) {
        const idle = [['Server thread', 'Saving chunks for level ServerLevel[Lochbrett-Welt]'], ['Server thread', 'ThreadedAnvilChunkStorage: All dimensions are saved'],
          ['Server thread', `${acc.name} hat den Fortschritt [Steinzeit] erzielt`], ['Render thread', 'Reloading ResourceManager: vanilla, fabric'],
          ['Server thread', "Can't keep up! Is the server overloaded? Running 2043ms or 40 ticks behind"], ['Render thread', 'Narrator library successfully loaded']];
        const [th, tx] = idle[Math.floor(Math.random() * idle.length)];
        logLine(inst.id, tx.startsWith("Can't") ? 'WARN' : 'INFO', th, tx);
      }
    }, 350);
  }

  function exit(inst, code, crashed) {
    const r = running.get(inst.id);
    running.delete(inst.id);
    const played = r ? Math.round((Date.now() - r.started) / 1000) : 0;
    inst.playtime_s += played;
    inst.last_played = now();
    days[days.length - 1].seconds += played;
    setStatus(inst, crashed ? 'crashed' : 'ready');
    emit('instance_exit', { id: inst.id, code, crashed, session_s: played });
  }

  const handlers = {
    app_info: () => ({ name: 'craftbert', version: '0.1.0', backend: 'mock', data_dir: settings().data_dir }),
    settings_get: () => settings(),
    settings_set: ({ settings: s }) => { LS.set('settings', { ...settings(), ...s }); return settings(); },
    ui_state_get: () => LS.get('ui', {}),
    ui_state_set: ({ state }) => { LS.set('ui', { ...LS.get('ui', {}), ...state }); return null; },
    open_url: ({ url }) => { window.open(url, '_blank', 'noopener'); return null; },
    open_path: ({ path }) => { console.info('[mock] open_path', path); return null; },
    pick_file: () => null,
    save_file: ({ name, content }) => {
      const a = document.createElement('a');
      a.href = URL.createObjectURL(new Blob([content])); a.download = name; a.click();
      return { path: '~/Downloads/' + name };
    },

    instance_list: () => db.instances.map((i) => ({ ...i, mod_count: (db.mods[i.id] || []).length })),
    instance_create: ({ spec }) => {
      if (!spec.name?.trim()) err('invalid', 'Name fehlt.');
      const id = spec.name.toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-|-$/g, '') + '-' + Math.random().toString(36).slice(2, 5);
      const inst = { id, name: spec.name.trim(), mc_version: spec.mc_version, loader: spec.loader, java: null,
        memory_mb: settings().default_memory_mb, jvm_args: '', icon: spec.icon || null, look: null, group: spec.group || null,
        created: now(), last_played: null, playtime_s: 0, status: 'not_installed' };
      db.instances.push(inst); db.mods[id] = [];
      emit('instances_changed', {});
      return { ...inst, mod_count: 0 };
    },
    instance_update: ({ id, patch }) => {
      const inst = findInst(id);
      Object.assign(inst, patch);
      emit('instances_changed', {});
      return inst;
    },
    instance_clone: ({ id, name, modsMode }) => {
      const src = findInst(id);
      const nid = id + '-ableger-' + Math.random().toString(36).slice(2, 5);
      const inst = { ...structuredClone(src), id: nid, name, created: now(), playtime_s: 0, last_played: null, status: 'ready', cloned_from: id, mods_mode: modsMode };
      db.instances.push(inst);
      db.mods[nid] = structuredClone(db.mods[id] || []);
      db.snapshots[nid] = [];
      snapshot(nid, `Ableger von ${src.name}`);
      emit('instances_changed', {});
      return inst;
    },
    instance_delete: ({ id }) => {
      db.instances = db.instances.filter((i) => i.id !== id);
      emit('instances_changed', {});
      return null;
    },
    instance_open_folder: ({ id }) => { console.info('[mock] open folder', id); return null; },
    versions_list: ({ includeSnapshots }) => VERSIONS.filter((v) => includeSnapshots || v.kind === 'release'),
    loader_versions: ({ loader }) => (LOADER_VERSIONS[loader] || []).map((v, i) => ({ version: v, stable: !v.includes('beta') && i < 3 })),
    java_list: () => JAVA,

    prelaunch_check: ({ id }) => {
      const inst = findInst(id);
      const issues = [];
      const mods = db.mods[id] || [];
      if (id === 'atm-ableger') issues.push({ level: 'warn', code: 'incompatible', text: 'Oculus und Embeddium 1.0.11 vertragen sich laut Modrinth nicht.', mod: 'oculus-1.8.0.jar' });
      if (mods.some((m) => m.source === 'unknown')) issues.push({ level: 'info', code: 'unknown_file', text: 'mystery.jar hat keine bekannte Herkunft.' });
      if (inst.memory_mb < 4096 && mods.length > 20) issues.push({ level: 'warn', code: 'memory', text: 'Wenig Arbeitsspeicher für so viele Mods.' });
      if (inst.mc_version === '1.21.4' && inst.java && inst.java.includes('17')) issues.push({ level: 'error', code: 'java', text: 'Minecraft 1.21.4 braucht Java 21.' });
      return { ok: !issues.some((i) => i.level === 'error'), issues };
    },
    instance_launch: async ({ id, accountId }) => {
      const inst = findInst(id);
      if (running.has(id)) err('already_running', `${inst.name} läuft schon.`);
      const acc = accounts.accounts.find((a) => a.id === (accountId || accounts.active));
      if (!acc) err('no_account', 'Kein Konto ausgewählt. Melde dich im Konto-Panel an.');
      if (acc.state === 'expired') err('auth_expired', `Die Anmeldung von ${acc.name} ist abgelaufen. Melde dich neu an.`);
      if (inst.status === 'not_installed') {
        setStatus(inst, 'preparing');
        await new Promise((res) => startJob(`${inst.name} vorbereiten`, id, 412 * 1024 * 1024, 'bytes',
          ['Versionsdaten', 'Bibliotheken', 'Assets', 'Java 21', 'Loader'], res, 48_000_000));
      }
      running.set(id, { started: Date.now(), pid: 40000 + Math.floor(Math.random() * 9999) });
      setStatus(inst, 'running');
      bootLog(inst, acc);
      return { pid: running.get(id).pid };
    },
    instance_kill: ({ id }) => { const inst = findInst(id); if (running.has(id)) exit(inst, 0, false); return null; },
    log_read: ({ id }) => {
      if (id !== 'atm-ableger') return [];
      return [
        { instance_id: id, ts: ago(1), level: 'INFO', thread: 'main', text: 'Loading Minecraft 1.21.1 with NeoForge 21.1.90' },
        { instance_id: id, ts: ago(1), level: 'WARN', thread: 'main', text: 'Mixin apply for mod oculus failed oculus.mixins.json:MixinLevelRenderer from mod oculus' },
        { instance_id: id, ts: ago(1), level: 'FATAL', thread: 'main', text: '---- Minecraft Crash Report ---- // Who set us up the TNT?' },
      ];
    },
    crash_analyze: ({ id }) => {
      if (id !== 'atm-ableger') return null;
      return {
        suspect: { file: 'oculus-1.8.0.jar', name: 'Oculus', version: '1.8.0' }, confidence: 'high',
        reason: 'Ein Mixin von Oculus findet sein Ziel in LevelRenderer nicht. Das passt nicht zu Embeddium 1.0.11.',
        excerpt: 'MixinTransformerError … oculus.mixins.json:MixinLevelRenderer … InvalidInjectionException',
        report_path: '~/.local/share/craftbert/instances/atm-ableger/minecraft/crash-reports/crash-2026-12-20_09.14.02-client.txt',
      };
    },

    snapshot_list: ({ id }) => db.snapshots[id] || [],
    snapshot_create: ({ id, label }) => { snapshot(id, label || 'Von Hand gesichert'); return db.snapshots[id][0]; },
    snapshot_restore: ({ id, snapshotId }) => {
      const s = (db.snapshots[id] || []).find((x) => x.id === snapshotId) || err('not_found', 'Diese Sicherung gibt es nicht mehr.');
      snapshot(id, `Vor Wiederherstellung (${new Date(s.created).toLocaleString('de-DE')})`);
      db.mods[id] = (db.mods[id] || []).slice(0, s.mods_count);
      emit('mods_changed', { instance_id: id });
      return null;
    },
    snapshot_diff: ({ id, from }) => {
      const s = (db.snapshots[id] || []).find((x) => x.id === from);
      const cur = db.mods[id] || [];
      const extra = cur.slice(s ? s.mods_count : 0);
      return {
        from, to: null,
        added: extra.map((m) => 'mods/' + m.file),
        removed: s && s.reason.startsWith('Vor Update') ? ['mods/sodium-0.6.4.jar'] : [],
        changed: [
          { path: 'config/sodium-options.json', summary: '2 Zeilen geändert' },
          { path: 'instance.toml', summary: 'memory_mb: 4096 → ' + (findInst(id).memory_mb) },
        ],
      };
    },

    mods_search: async ({ query, filter = {} }) => {
      await sleep(250 + Math.random() * 300);
      const cfOff = !settings().curseforge_key;
      const q = (query || '').toLowerCase();
      let hits = SEARCH_POOL.filter((m) => (!q || (m.title + m.description + m.author + m.categories.join(' ')).toLowerCase().includes(q))
        && (!filter.kind || m.kinds.includes(filter.kind))
        && (!filter.loader || !m.kinds.includes('mod') || m.loaders.includes(filter.loader)));
      hits = hits.map((m) => ({
        ...m,
        sources: m.sources.filter((s) => !(cfOff && s === 'curseforge')).map((s) => ({ source: s, project_id: pidFor(m, s), url: s === 'modrinth' ? `https://modrinth.com/project/${m.key}` : `https://www.curseforge.com/minecraft/mc-mods/${m.key}` })),
      })).filter((m) => m.sources.length && (!filter.sources?.length || m.sources.some((s) => filter.sources.includes(s.source))));
      if (filter.sort === 'updated') hits.sort((a, b) => b.updated.localeCompare(a.updated));
      else if (filter.sort !== 'relevance') hits.sort((a, b) => b.downloads - a.downloads);
      const offset = filter.offset || 0, limit = Math.min(filter.limit || 20, 50);
      return { hits: hits.slice(offset, offset + limit), total: hits.length, offset, limit, pages: Math.ceil(hits.length / limit), sources_disabled: cfOff ? ['curseforge'] : [] };
    },
    mods_project: async ({ source, projectId }) => {
      await sleep(250);
      const m = SEARCH_POOL.find((x) => pidFor(x, source) === projectId) || err('not_found', 'Projekt nicht gefunden.');
      const n = hash32(m.key) % 5;
      return {
        id: projectId, slug: m.key, source, title: m.title, author: m.author, description: m.description,
        body: `# ${m.title}\n\n${m.description}\n\n## Funktionen\n\n- Läuft mit ${m.loaders.join(', ') || 'jeder Version'}\n- Einstellbar über **Mod Menu**\n\n![Bild](https://example.invalid/x.png)\n\n[Wiki](https://example.invalid) mit Anleitungen.`,
        body_format: 'markdown', icon_url: m.icon_url || null, downloads: m.downloads, follows: Math.round(m.downloads / 900),
        categories: m.categories, loaders: m.loaders, kind: m.kinds[0],
        gallery: Array.from({ length: n }, (_, i) => ({ url: sceneImage(m.key, i, m.color), title: i === 0 ? 'Übersicht' : null, description: i === 1 ? 'Abends am Fluss' : null })),
        url: `https://modrinth.com/project/${m.key}`, source_url: `https://github.com/example/${m.key}`, issues_url: null, wiki_url: null,
        license: n % 2 ? 'MIT' : 'LGPL-3.0-only', mc_versions: ['1.20.1', '1.20.4', '1.21.1', '1.21.4'], updated: m.updated, created: ago(24 * 900),
      };
    },
    mods_resolve: async ({ instanceId, project }) => {
      await sleep(300);
      const inst = findInst(instanceId);
      const hit = SEARCH_POOL.find((m) => m.key === project.key) || err('not_found', 'Projekt nicht gefunden.');
      const installed = (db.mods[instanceId] || []).some((m) => m.name === hit.title);
      const deps = [];
      if (hit.key === 'iris') deps.push({ title: 'Sodium', version: '0.6.5', source: 'modrinth', reason: 'required', already_installed: (db.mods[instanceId] || []).some((m) => m.name === 'Sodium'), size: 1_200_000 });
      if (hit.key === 'create' && inst.loader.kind === 'fabric') deps.push({ title: 'Fabric API', version: '0.92.2', source: 'modrinth', reason: 'required', already_installed: true, size: 2_100_000 });
      if (hit.key === 'modmenu') deps.push({ title: 'Fabric API', version: '0.119.2', source: 'modrinth', reason: 'required', already_installed: (db.mods[instanceId] || []).some((m) => m.name === 'Fabric API'), size: 2_300_000 });
      if (hit.key === 'waystones') deps.push({ title: 'Balm', version: '21.0.20', source: 'curseforge', reason: 'required', already_installed: false, size: 480_000 });
      if (hit.key === 'fresh-animations') deps.push({ title: 'Entity Texture Features', version: '6.2.9', source: 'modrinth', reason: 'required', already_installed: false, size: 900_000 }, { title: 'Entity Model Features', version: '2.4.1', source: 'modrinth', reason: 'required', already_installed: false, size: 700_000 });
      const conflicts = [];
      if (hit.key === 'iris' && (db.mods[instanceId] || []).some((m) => m.name === 'Embeddium')) conflicts.push({ title: 'Embeddium', reason: 'Iris braucht Sodium, nicht Embeddium.' });
      if (hit.kinds.includes('mod') && inst.loader.kind === 'vanilla') conflicts.push({ title: inst.name, reason: 'Vanilla-Instanzen können keine Mods laden. Lege einen Ableger mit Fabric an.' });
      const src = project.source || hit.sources[0];
      const size = 1_000_000 + (hash32(hit.key) % 9_000_000);
      return {
        instance_id: instanceId, project: { key: hit.key, title: hit.title, source: src, kind: hit.kinds[0] },
        version: { id: 'v-' + hit.key, name: `${hit.title} für ${inst.mc_version}`, file: `${hit.key}-${inst.mc_version}.jar`, size, mc_version: inst.mc_version, loader: inst.loader.kind },
        dependencies: deps, conflicts, already_installed: installed,
        total_size: size + deps.filter((d) => !d.already_installed).reduce((a, d) => a + d.size, 0),
      };
    },
    mods_apply: ({ instanceId, plan }) => {
      findInst(instanceId);
      snapshot(instanceId, `Vor Installation: ${plan.project.title}`);
      const job = startJob(`${plan.project.title} installieren`, instanceId, plan.total_size, 'bytes', ['Herunterladen', 'Prüfen (SHA-1)', 'Einbauen'], () => {
        const list = (db.mods[instanceId] ||= []);
        const add = (title, version, source, project_id = null) => list.push({ file: `${title.toLowerCase().replace(/\W+/g, '-')}-${version}.jar`, name: title, version, source, project_id, kind: plan.project.kind, enabled: true, set: null, update: null });
        add(plan.project.title, '1.0.0', plan.project.source.source || 'modrinth', plan.project.source.project_id || null);
        plan.dependencies.filter((d) => !d.already_installed).forEach((d) => add(d.title, d.version, d.source));
        emit('mods_changed', { instance_id: instanceId, installed: [plan.project.title, ...plan.dependencies.filter((d) => !d.already_installed).map((d) => d.title)] });
        emit('instances_changed', {});
      }, 3_500_000);
      return { job_id: job.id };
    },
    mods_installed: async ({ instanceId }) => { await sleep(80); return db.mods[instanceId] || []; },
    mods_set_enabled: ({ instanceId, file, enabled }) => {
      const m = (db.mods[instanceId] || []).find((x) => x.file === file) || err('not_found', 'Datei fehlt.');
      snapshot(instanceId, `Vor ${enabled ? 'Aktivieren' : 'Deaktivieren'}: ${m.name}`);
      m.enabled = enabled;
      emit('mods_changed', { instance_id: instanceId });
      return null;
    },
    mods_remove: ({ instanceId, file }) => {
      const m = (db.mods[instanceId] || []).find((x) => x.file === file);
      snapshot(instanceId, `Vor Entfernen: ${m?.name || file}`);
      db.mods[instanceId] = (db.mods[instanceId] || []).filter((x) => x.file !== file);
      emit('mods_changed', { instance_id: instanceId });
      emit('instances_changed', {});
      return null;
    },
    mods_check_updates: async ({ instanceId }) => { await sleep(600); return (db.mods[instanceId] || []).filter((m) => m.update).map((m) => ({ file: m.file, name: m.name, from: m.version, to: m.update.version })); },
    mods_update: ({ instanceId, files }) => {
      const list = (db.mods[instanceId] || []).filter((m) => files.includes(m.file) && m.update);
      snapshot(instanceId, `Vor Update: ${list.map((m) => m.name).join(', ')}`);
      const job = startJob(`${list.length} Mod-Updates`, instanceId, list.length * 2_000_000, 'bytes', ['Herunterladen', 'Einbauen'], () => {
        list.forEach((m) => { m.version = m.update.version; m.file = m.update.file; m.update = null; });
        emit('mods_changed', { instance_id: instanceId });
      });
      return { job_id: job.id };
    },
    sets_list: () => SETS,
    sets_save: ({ set }) => { const i = SETS.findIndex((s) => s.id === set.id); if (i >= 0) SETS[i] = set; else SETS.push(set); return set; },
    sets_apply: ({ setId, instanceId }) => {
      const set = SETS.find((s) => s.id === setId);
      snapshot(instanceId, `Vor Baustein: ${set.name}`);
      const job = startJob(`Baustein „${set.name}“`, instanceId, 6_000_000, 'bytes', ['Auflösen', 'Herunterladen', 'Einbauen'], () => {
        const list = (db.mods[instanceId] ||= []);
        set.mods.forEach((n) => { if (!list.some((m) => m.name === n)) list.push({ file: n.toLowerCase().replace(/\W+/g, '-') + '.jar', name: n, version: 'neu', source: 'modrinth', project_id: null, kind: 'mod', enabled: true, set: set.name, update: null }); });
        set.instances.push(instanceId);
        emit('mods_changed', { instance_id: instanceId, installed: set.mods });
      });
      return { job_id: job.id };
    },
    modpack_import: ({ source }) => {
      const name = (source.path || source.name || 'Modpack').split('/').pop().replace(/\.(mrpack|zip)$/i, '');
      const isCf = /\.zip$/i.test(source.path || source.name || '');
      const inst = handlers.instance_create({ spec: { name, mc_version: isCf ? '1.20.1' : '1.21.4', loader: isCf ? { kind: 'forge', version: '47.3.0' } : { kind: 'fabric', version: '0.16.10' }, group: 'Modpacks' } });
      const job = startJob(`Modpack „${name}“ importieren`, inst.id, 96, 'files', ['Index lesen', 'Mods laden', 'Overrides kopieren'], () => {
        db.mods[inst.id] = makeMods(isCf ? ['jei', 'jade', 'create', 'clumps'] : ['fabric-api', 'sodium', 'lithium', 'modmenu', 'ferritecore']);
        snapshot(inst.id, 'Modpack-Import');
        emit('instances_changed', {});
      });
      return { job_id: job.id, instance: inst };
    },
    modpack_export: ({ instanceId }) => ({ path: `~/Downloads/${instanceId}.mrpack` }),
    recipe_export: ({ instanceId }) => {
      const inst = findInst(instanceId);
      return { name: `${inst.id}.craftbert-rezept.json`, content: JSON.stringify({ format: 'craftbert-recipe/1', name: inst.name, mc_version: inst.mc_version, loader: inst.loader, mods: (db.mods[instanceId] || []).map(({ name, version, source, project_id, enabled }) => ({ name, version, source, project_id, enabled })) }, null, 2) };
    },
    recipe_import: ({ source }) => {
      const r = JSON.parse(source.content);
      const inst = handlers.instance_create({ spec: { name: r.name + ' (Rezept)', mc_version: r.mc_version, loader: r.loader } });
      const job = startJob(`Rezept „${r.name}“ nachbauen`, inst.id, r.mods.length || 1, 'files', ['Mods laden'], () => {
        db.mods[inst.id] = r.mods.map((m) => ({ ...m, file: m.name.toLowerCase().replace(/\W+/g, '-') + '.jar', kind: 'mod', set: null, update: null }));
        emit('instances_changed', {});
      });
      return { job_id: job.id, instance: inst };
    },

    jobs_list: () => [...jobs.values()],
    job_cancel: ({ jobId }) => { const j = jobs.get(jobId); if (j && j.state === 'running') { j.state = 'cancelled'; emit('job_progress', { ...j }); } return null; },

    auth_accounts: () => accounts,
    auth_login_start: () => {
      if (!settings().msa_client_id) err('no_client_id', 'Keine Microsoft-Client-ID eingetragen.');
      const flow = { flow_id: 'flow-' + Date.now(), user_code: 'K7QW-M2XD', verification_uri: 'https://www.microsoft.com/link', expires_in: 900, interval: 5 };
      flows.set(flow.flow_id, true);
      const steps = [[7000, 'waiting'], [1400, 'xbox'], [900, 'xsts'], [900, 'minecraft'], [700, 'profile']];
      (async () => {
        for (const [ms, step] of steps) {
          await sleep(ms);
          if (!flows.get(flow.flow_id)) return;
          emit('auth_status', { flow_id: flow.flow_id, state: 'pending', step });
        }
        const acc = { id: 'acc-' + Date.now(), name: 'Kiesel_Grube', uuid: crypto.randomUUID?.() || 'uuid', kind: 'msa', state: 'ok', expires: ago(-24) };
        accounts.accounts.push(acc);
        accounts.active = acc.id;
        LS.set('accounts', accounts);
        emit('auth_status', { flow_id: flow.flow_id, state: 'done', account: acc });
        emit('accounts_changed', {});
      })();
      return flow;
    },
    auth_login_cancel: ({ flowId }) => { flows.set(flowId, false); return null; },
    auth_set_active: ({ accountId }) => { accounts.active = accountId; LS.set('accounts', accounts); emit('accounts_changed', {}); return accounts; },
    auth_remove: ({ accountId }) => {
      accounts.accounts = accounts.accounts.filter((a) => a.id !== accountId);
      if (accounts.active === accountId) accounts.active = accounts.accounts[0]?.id || null;
      LS.set('accounts', accounts); emit('accounts_changed', {}); return accounts;
    },
    auth_add_offline: ({ name }) => {
      if (!/^\w{3,16}$/.test(name || '')) err('invalid', 'Name: 3–16 Zeichen, nur Buchstaben, Ziffern und _.');
      const acc = { id: 'acc-off-' + Date.now(), name, uuid: 'offline-' + name, kind: 'offline', state: 'ok', expires: null };
      accounts.accounts.push(acc); LS.set('accounts', accounts); emit('accounts_changed', {}); return acc;
    },

    news_list: async () => { await sleep(200); return NEWS; },
    stats_get: () => ({
      total_playtime_s: db.instances.reduce((a, i) => a + i.playtime_s, 0),
      instances: db.instances.map((i) => ({ id: i.id, name: i.name, playtime_s: i.playtime_s, sessions: Math.round(i.playtime_s / 4000), last_played: i.last_played })),
      days,
    }),

    themes_list: () => LS.get('themes', []),
    theme_save: ({ theme }) => { const l = LS.get('themes', []).filter((t) => t.id !== theme.id); l.push(theme); LS.set('themes', l); return theme; },
    theme_delete: ({ id }) => { LS.set('themes', LS.get('themes', []).filter((t) => t.id !== id)); return null; },
    layouts_list: () => LS.get('layouts', []),
    layout_save: ({ layout }) => { const l = LS.get('layouts', []).filter((t) => t.id !== layout.id); l.push(layout); LS.set('layouts', l); return layout; },
    layout_delete: ({ id }) => { LS.set('layouts', LS.get('layouts', []).filter((t) => t.id !== id)); return null; },

    plugin_list: async () => {
      const enabled = LS.get('plugins', {});
      const out = [];
      for (const id of ['lagerfeuer', 'startcheck']) {
        try {
          const toml = await (await fetch(`plugins/${id}/plugin.toml`)).text();
          const manifest = parseToml(toml);
          out.push({ id, manifest, entry_url: new URL(`plugins/${id}/${manifest.entry || 'plugin.js'}`, location.href).href, enabled: enabled[id] ?? true });
        } catch (e) { console.warn('[mock] plugin', id, e); }
      }
      return out;
    },
    plugin_set_enabled: ({ id, enabled }) => { LS.set('plugins', { ...LS.get('plugins', {}), [id]: enabled }); return null; },
    plugin_storage_get: ({ id }) => LS.get('plugin.' + id, {}),
    plugin_storage_set: ({ id, data }) => { LS.set('plugin.' + id, data); return null; },
  };

  function settings() { return { ...DEFAULT_SETTINGS, ...LS.get('settings', {}) }; }

  return {
    async invoke(cmd, args) {
      const fn = handlers[cmd];
      if (!fn) err('unknown_command', `Mock kennt den Befehl ${cmd} nicht.`);
      await sleep(30);
      return structuredClone(await fn(args || {}));
    },
    listen(ev, cb) {
      if (!listeners.has(ev)) listeners.set(ev, []);
      listeners.get(ev).push(cb);
      return () => listeners.set(ev, listeners.get(ev).filter((x) => x !== cb));
    },
  };
}

function hash32(s) { let x = 7; for (const c of s) x = (x * 31 + c.charCodeAt(0)) >>> 0; return x % 1_000_000; }
