'use strict';
// The real Electron, working for the chat that runs inside the Rust pet (rust/src/js.rs, rust/js/host.js): windows with a web page
// (Bloop Browser, speech to text) and installing an update. Orders come as lines of JSON through the pipe named by --pipe, and
// answers go back as "bloop:" lines on stdout. It leaves when the pipe closes.
const { app, BrowserWindow } = require('electron');
const net = require('net');
const path = require('path');

const pipe = (process.argv.find((a) => a.startsWith('--pipe=')) || '').slice(7);
const tell = (o) => process.stdout.write('bloop:' + JSON.stringify(o) + '\n');
const sound = (v) => (v && typeof v === 'object' && !Array.isArray(v)
  ? (typeof v.f32 === 'string' ? new Float32Array(new Uint8Array(Buffer.from(v.f32, 'base64')).buffer) : Object.fromEntries(Object.entries(v).map(([k, x]) => [k, sound(x)]))) : v);
const isWeb = (url) => { try { return ['http:', 'https:'].includes(new URL(url).protocol); } catch { return false; } };
const ours = (file) => path.join(__dirname, path.basename(String(file))); // only files of the app itself
const CALLS = ['setBounds', 'restore', 'setAlwaysOnTop', 'show', 'moveTop', 'focus'];

const windows = new Map(); // number -> window
let updater = null;

function open(part, { preload, webPreferences, ...options }) {
  const win = new BrowserWindow({ ...options, webPreferences: { backgroundThrottling: (webPreferences || {}).backgroundThrottling !== false,
    contextIsolation: true, nodeIntegration: false, sandbox: true, webSecurity: true, allowRunningInsecureContent: false, ...(preload ? { preload: ours(preload) } : {}) } });
  const page = win.webContents;
  const now = () => tell({ part, address: page.getURL(), size: win.getSize() });
  win.setMenuBarVisibility(true);
  page.setWindowOpenHandler(() => ({ action: 'deny' }));
  page.on('will-navigate', (e, target) => { if (!isWeb(target)) e.preventDefault(); });
  page.on('did-navigate', now);
  page.on('did-navigate-in-page', now);
  win.on('resize', now);
  page.on('ipc-message', (_e, ...args) => tell({ part, event: 'ipc-message', args }));
  page.on('render-process-gone', () => tell({ part, event: 'render-process-gone' }));
  win.on('closed', () => { windows.delete(part); tell({ part, event: 'closed' }); });
  windows.set(part, win);
}

async function run(win, what, args) {
  const page = win.webContents;
  if (what === 'loadURL') { if (!isWeb(args[0])) throw new Error('Only normal http/https websites can be opened.'); await page.loadURL(args[0]); } else if (what === 'loadFile') await win.loadFile(ours(args[0]));
  else if (what === 'js') return page.executeJavaScript(args[0], true);
  else if (what === 'back') page.navigationHistory.goBack();
  else if (what === 'send') page.send(...args.map(sound));
  else if (CALLS.includes(what)) win[what](...args);
  return undefined;
}

async function update(part) {
  try {
    ({ autoUpdater: updater } = require('electron-updater'));
    updater.autoDownload = false;
    updater.on('download-progress', (p) => tell({ part, percent: p.percent || 0 }));
    await updater.checkForUpdates();
    await updater.downloadUpdate();
    tell({ part, ready: true });
  } catch (e) { tell({ part, error: String((e && e.message) || e) }); }
}

async function order({ part, n, what, args = [], options }) {
  const win = windows.get(part);
  if (what === 'window') open(part, options);
  else if (what === 'update') update(part);
  else if (what === 'install') { if (updater) updater.quitAndInstall(); } else if (what === 'close') { if (win) win.destroy(); } else {
    try {
      if (!win) throw new Error('The window is closed.');
      const value = await run(win, what, args);
      tell({ part, n, value, ...(win.isDestroyed() ? {} : { address: win.webContents.getURL(), size: win.getSize() }) });
    } catch (e) { tell({ part, n, error: String((e && e.message) || e) }); }
  }
}

app.on('window-all-closed', () => { /* the chat says when to go */ });
app.whenReady().then(() => {
  let text = '';
  const line = net.connect(pipe);
  line.setEncoding('utf8');
  line.on('data', (d) => {
    const all = (text + d).split('\n');
    text = all.pop();
    for (const l of all) if (l) order(JSON.parse(l));
  });
  line.on('error', () => app.exit(0));
  line.on('close', () => app.exit(0));
});
