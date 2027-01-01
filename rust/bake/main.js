'use strict';
// electron rust/bake/main.js --state=<state.json> --out=<file> --dpi=<1.5>
// Run by the Rust pet when the look, theme, size or screen scaling is not the one it has pictures for.
const { app, BrowserWindow } = require('electron');
const fs = require('fs');
const os = require('os');
const path = require('path');

const arg = (n) => { const a = process.argv.find((x) => x.startsWith(`--${n}=`)); return a && a.slice(n.length + 3); };
app.setPath('userData', path.join(os.tmpdir(), 'bloop-bake')); // never the real profile, which a running Bloop has locked

// The faces and little tricks are defined in renderer.js, a page script; take them from there so there is one copy.
const source = fs.readFileSync(path.join(__dirname, '../../renderer.js'), 'utf8');
function table(name, close) {
  const m = source.match(new RegExp(`const ${name} = ([\\s\\S]*?${close});`));
  if (!m) throw new Error(name + ' not found in renderer.js');
  return new Function('return ' + m[1])();
}

// The look's own voice, from the page's code, as one WAV at full volume (base64).
function chirp(look, sound) {
  const from = source.indexOf('let actx = null;'), to = source.indexOf('function chirp()');
  if (from < 0 || to < from) throw new Error('the voices were not found in renderer.js');
  let at = 0, out = null;
  const Ctx = require('../../sound')(() => {});
  class Now extends Ctx { constructor() { super(); out = this; } get currentTime() { return at; } }
  const later = (f, ms) => { at = ms / 1000; f(); at = 0; }; // the second woof
  const voices = new Function('AudioContext', 'appState', 'setTimeout', source.slice(from, to) + '; return VOICE;')(Now, { settings: { sound: true, volume: 1 } }, later);
  (voices[look.style === 'cat' ? 'meow' : sound] || voices.blip)();
  return require('../../sound').wav(out.voices).toString('base64');
}

const LOOKING = [-1, 0, 1].flatMap((ey) => [-1, 0, 1].map((ex) => ({ '--ex': ex, '--ey': ey })));
const STRETCHED = [0, 0.1, 0.2, 0.3].map((s) => ({ '--sy': 1 + s, '--sx': 1 - s * 0.6 }));

// Dancing: on the ground, then each height swayed left and right. HEIGHTS in rust/src/main.rs has the same numbers.
const BOUNCE = [{}, ...[1, 2, 3.5, 5].flatMap((up) => [-1, 1].map((side) => ({ '--gx': side * Math.min(1, up / 2), '--gy': up })))];

function poses(extras) {
  const pose = (name, o = {}) => ({ name, cls: 's-' + name, face: name, loopMs: [4000, 4000], minMs: 0, variants: [{}], ...o });
  return [
    pose('idle', { loopMs: [16000, 7000], variants: LOOKING }),
    pose('walk', { variants: LOOKING }), pose('chase', { variants: LOOKING }),
    pose('sleep', { loopMs: [3000, 10000] }),
    pose('drag', { variants: STRETCHED }),
    pose('talk', { cls: 's-idle talking', face: 'idle' }), // the mouth moves while a bubble shows
    pose('groove', { loopMs: [2200, 2200], variants: BOUNCE }),
    pose('wobble', { cls: 's-happy wobble', face: 'happy' }),
    ...['zoomies', 'dance', 'jump', 'spin', 'happy', 'purr', 'stretch', 'think',
      'eat', 'sad', 'love', 'disco', 'overheat', 'knead', 'paper'].map((n) => pose(n)),
    ...extras.map(([n, ms]) => pose(n, { minMs: ms })),
  ];
}

app.whenReady().then(async () => {
  let saved = {};
  try { saved = JSON.parse(fs.readFileSync(arg('state'), 'utf8')); } catch { /* first run: the default look */ }
  const look = { style: 'cat', fur: 'white', pattern: 'solid', ...(saved.look || {}) };
  const scale = Math.max(0.5, Math.min(2, Number((saved.settings || {}).scale) || 1));
  const extras = table('EXTRAS', '\\]');
  const win = new BrowserWindow({ show: false, webPreferences: { backgroundThrottling: false } });
  win.webContents.on('console-message', (e) => console.error(e.message));
  await win.loadFile(path.join(__dirname, 'index.html'));
  // what these pictures were made for; the Rust pet compares it with state.json
  const key = { v: 4, look: saved.look || table('DEFAULTS', '\\}').look, theme: saved.theme || 'classic', accent: saved.accent || null, scale, dpi: Number(arg('dpi')) || 1 };
  const job = { key, look, theme: saved.theme || 'classic', accent: saved.accent || '', k: scale * key.dpi, expr: table('EXPR', '\\}'), extras, words: { quips: table('QUIPS', '\\}'), lines: table('LOCAL_LINES', '\\]'), fed: table('FED_LINES', '\\]'), levels: table('BOND_LEVELS', '\\]'), agents: table('AGENT_LABELS', '\\}'), chirp: chirp(look, await win.webContents.executeJavaScript(`(CAT.SPECIES[${JSON.stringify(look.style)}] || {}).sound`)) }, poses: poses(extras) };
  const bake = async (all) => Buffer.from(await win.webContents.executeJavaScript(`bake(${JSON.stringify({ ...job, poses: all })})`));
  // all poses take seconds, so the first one, just standing there, goes ahead to <out>.quick
  const [idle, ...rest] = job.poses;
  fs.writeFileSync(arg('out') + '.part', await bake([{ ...idle, variants: [LOOKING[4]] }]));
  fs.renameSync(arg('out') + '.part', arg('out') + '.quick');
  win.webContents.reload();
  await new Promise((ok) => win.webContents.once('did-finish-load', ok));
  fs.writeFileSync(arg('out'), await bake([idle, ...rest]));
  app.exit(0);
}).catch((e) => { console.error(e); app.exit(1); });
