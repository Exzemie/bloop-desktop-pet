'use strict';
// Bloop's chat without a browser. When the Rust pet opens the chat (--ui), renderer.js runs here, in the main process, on the
// small page in page.js, and the Rust chat window (rust/src/chat.rs) draws what is on it. That saves the whole browser engine.
//   here -> Rust: lines on stdout. "bloop:view <json>" is what changed on the page; the others are for the pet itself.
//   Rust -> here: lines of JSON through the pipe named by --ui: what the user did.
const fs = require('fs');
const path = require('path');
const vm = require('vm');
const { Doc, plain } = require('./page');

// electron: the real module. tell(line): prints "bloop:<line>". data(): the profile folder.
module.exports = function createHeadless({ electron, tell, uiPipe }) {
  const { app, BrowserWindow } = electron;
  let saved = {};
  try { saved = JSON.parse(fs.readFileSync(path.join(app.getPath('userData'), 'state.json'), 'utf8')).settings || {}; } catch { /* first run */ }
  if (app.commandLine) {
    // nothing here is drawn; only the Whisper speech models want the graphics chip
    if (!(saved.copilotTalk && /^whisper/.test(saved.voiceModel))) { app.disableHardwareAcceleration(); app.commandLine.appendSwitch('in-process-gpu'); }
    app.commandLine.appendSwitch('disable-features', 'SpareRendererForSitePerProcess'); // no page is likely to follow
  }
  const handlers = new Map(), pageSide = new Map();
  const report = (e) => console.error('page:', (e && e.stack) || e);
  const guard = (f) => (...a) => { try { const r = f(...a); if (r && typeof r.catch === 'function') r.catch(report); return r; } catch (e) { report(e); return undefined; } };

  // ---- what main.js gets instead of ipcMain, the window and dialogs with that window as their parent
  const ipc = {
    handle: (ch, f) => handlers.set(ch, f),
    on: (ch, f) => handlers.set(ch, f),
  };
  const webContents = {
    send: (ch, ...a) => { for (const f of pageSide.get(ch) || []) guard(f)({}, ...structuredClone(a)); },
    executeJavaScript: async (code) => vm.runInContext(code, ctx),
    isDestroyed: () => false, on() {}, once() {}, setWindowOpenHandler() {},
  };
  let bounds = { x: 0, y: 0, width: 360, height: 580 }, focused = true;
  const own = {
    webContents, isDestroyed: () => false, isVisible: () => true, isMinimized: () => false, isFocused: () => focused,
    blur: () => { focused = false; tell('blur'); },
    getBounds: () => ({ ...bounds }), setBounds: (b) => { bounds = { ...bounds, ...b }; },
  };
  const win = new Proxy(own, { get: (o, k) => (k in o ? o[k] : () => undefined) }); // moving, resizing, staying on top: Rust's job
  const parentless = (name) => async (...a) => {
    tell('dialog 1'); // the chat stops staying on top, so the question is not underneath it
    try { return await electron.dialog[name](...a.filter((x) => x && x !== win)); } finally { tell('dialog 0'); }
  };
  const dialog = { showMessageBox: parentless('showMessageBox'), showOpenDialog: parentless('showOpenDialog') };

  // ---- what the page gets instead of a browser
  const ipcRenderer = {
    invoke: async (ch, ...a) => { if (!handlers.has(ch)) throw new Error('no handler for ' + ch); return structuredClone(await handlers.get(ch)({ sender: webContents }, ...structuredClone(a))); },
    send: (ch, ...a) => { if (handlers.has(ch)) guard(handlers.get(ch))({ sender: webContents }, ...structuredClone(a)); },
    on: (ch, f) => pageSide.set(ch, [...(pageSide.get(ch) || []), f]),
  };
  // A change shows at once, but a stream of them (an answer coming in) at most every FRAME ms: smooth enough to read along.
  const FRAME = 80;
  let dirty = null, flushed = 0;
  const next = () => Math.max(12, flushed + FRAME - performance.now());
  const doc = new Doc({ touch: () => { dirty = dirty || setTimeout(flush, next()); }, guard });
  const storeFile = () => path.join(app.getPath('userData'), 'chat-store.json');
  const store = () => { try { return JSON.parse(fs.readFileSync(storeFile(), 'utf8')); } catch { return {}; } };
  const localStorage = {
    getItem: (k) => { const v = store()[k]; return v === undefined ? null : v; },
    setItem: (k, v) => fs.writeFileSync(storeFile(), JSON.stringify({ ...store(), [k]: String(v) })),
    removeItem: (k) => { const s = store(); if (k in s) { delete s[k]; fs.writeFileSync(storeFile(), JSON.stringify(s)); } },
  };
  // Speech to text needs WebAssembly in a real page, so a hidden window runs the worker while it is wanted (voice-preload.js).
  class Worker {
    constructor() {
      this.win = new BrowserWindow({ show: false, webPreferences: { preload: path.join(__dirname, 'voice-preload.js'), contextIsolation: true, nodeIntegration: false, sandbox: true, backgroundThrottling: false } });
      this.ready = this.win.loadFile(path.join(__dirname, 'voice.html'));
      this.win.webContents.on('ipc-message', (_e, ch, data) => { if (ch === 'voice' && this.onmessage) guard(this.onmessage)({ data }); });
      this.win.webContents.on('render-process-gone', () => { if (this.onmessage) guard(this.onmessage)({ data: { type: 'error', text: 'the speech model stopped' } }); });
    }
    postMessage(m) { this.ready.then(() => this.win.webContents.send('voice', m)).catch(report); }
    terminate() { this.win.destroy(); }
  }
  const css = fs.readFileSync(path.join(__dirname, 'style.css'), 'utf8');
  const palettes = {}; // theme -> its colors
  function colors() {
    const theme = doc.body.dataset.theme || 'classic';
    if (!palettes[theme]) {
      const block = (css.match(new RegExp('body\\[data-theme="' + theme + '"\\] \\{([^}]*)\\}')) || css.match(/:root, body[^{]*\{([^}]*)\}/))[1];
      palettes[theme] = Object.fromEntries([...block.matchAll(/--([a-z]+): (#[0-9a-f]{6})/g)].map(([, k, v]) => [k, v]));
    }
    return { ...palettes[theme], ...(doc.body.style['--accent'] ? { accent: doc.body.style['--accent'] } : {}) };
  }
  const window = {
    document: doc, localStorage, navigator: { clipboard: null, mediaDevices: { getUserMedia: async () => { throw new Error('Rust records'); } } },
    addEventListener: (t, f) => doc.addEventListener('window:' + t, f), innerWidth: 360, innerHeight: 580, screenX: 0, screen: { availWidth: 1920 },
    setTimeout: (f, ms, ...a) => setTimeout(guard(f), ms, ...a), setInterval: (f, ms, ...a) => setInterval(guard(f), ms, ...a), clearTimeout, clearInterval,
    requestAnimationFrame: (f) => setTimeout(guard(f), next()), performance, console, fetch, URL, AbortSignal, AbortController, structuredClone, Worker,
    AudioContext: require('./sound')((wav) => tell('play ' + wav.toString('base64'))),
    Notification: class { constructor(_t, o) { tell('notify ' + JSON.stringify(o.body)); } },
    getComputedStyle: () => ({ getPropertyValue: (k) => colors()[k.slice(2)] || '' }),
  };
  window.window = window.self = window.globalThis = window;
  const ctx = vm.createContext(window);
  const ask = (code) => vm.runInContext(code, ctx);

  // ---- the page, as Rust needs it
  let sent = {}; // part -> what the chat window has, as JSON; it forgets everything when it closes
  const told = {}; // the same for the pet
  const byId = (id) => doc.getElementById(id);
  const shown = (id) => !byId(id).classList.contains('hidden');
  let commands = [], downs = 0, awake = null;
  let typed = ''; // what is in the message box on Rust's side
  function part(out, key, value) { const s = JSON.stringify(value); if (sent[key] !== s) { sent[key] = s; out.push(`"${key}":${s}`); } }
  // A list of rows: only the ones that changed go over.
  function rows(out, key, el) {
    const had = sent[key] || new Map(), now = new Map(), set = [];
    for (const n of el.children) { if (n.classList.contains('hidden')) continue; const s = n.json || (n.json = JSON.stringify(plain(n))); now.set(n.uid, s); if (had.get(n.uid) !== s) set.push(s); }
    const order = [...now.keys()];
    if (set.length || order.join() !== [...had.keys()].join()) out.push(`"${key}":{"order":[${order}],"set":[${set}]}`);
    sent[key] = now;
  }
  function flush() {
    dirty = null; flushed = performance.now();
    if (!doc.body) return;
    const out = [], sel = byId('model-select'), box = byId('chat-input'), pet = byId('pet');
    part(out, 'open', shown('chat'));
    if (!shown('chat')) { sent = { open: sent.open }; typed = ''; } else {
    if (!sent.commands) part(out, 'commands', commands); // they never change
    part(out, 'colors', colors());
    part(out, 'head', { dot: byId('status-dot').className, status: byId('status-text').textContent, title: byId('status-text').title, models: shown('model-select') ? sel.options.map((o) => o.value) : [], model: sel.value });
    part(out, 'busy', byId('send').textContent === '■');
    part(out, 'hint', box.placeholder);
    if (box.value !== typed) { typed = box.value; out.push('"input":' + JSON.stringify(typed)); }
    rows(out, 'msgs', byId('messages'));
    part(out, 'down', downs); // the page wants its newest message seen
    part(out, 'settings', shown('settings'));
    if (shown('settings')) rows(out, 'rows', byId('settings-body')); else delete sent.rows;
    }
    if (out.length) tell(`view {${out}}`);
    // for the pet
    const line = (k, s) => { if (told[k] !== s) { told[k] = s; if (s !== null) tell(k + ' ' + s); } };
    line('pose', awake() ? (/\bs-(\w+)/.exec(pet.className) || [, 'idle'])[1] : null);
    line('say', JSON.stringify(shown('bubble') ? byId('bubble').textContent : ''));
    line('mouth', pet.classList.contains('talking') ? '1' : '0');
    line('pomo', shown('pomo') ? byId('pomo-phase').textContent + '  ' + byId('pomo-time').textContent : '');
    line('working', shown('stop-badge') ? '1' : '0');
  }

  const find = (i) => [...byId('chat').walk()].find((n) => n.uid === i);
  const did = {
    send: (m) => { typed = ''; byId('chat-input').value = m.v; byId('chat-form').requestSubmit(); },
    stop: () => byId('send').fire('click'),
    gear: () => byId('chat-gear').fire('click'),
    close: () => byId('chat-close').fire('click'),
    esc: () => doc.fire('keydown', { key: 'Escape' }),
    toggle: () => ask('toggleChat()'),
    // from the pet: something to say in the chat, a pick from its menu, and what the last coding agent reported (for /agent)
    tell: (m) => ask('addMsg')('pet', m.v),
    menu: (m) => webContents.send('menu:action', m.v),
    peek: (m) => ask(`setPeek(${!!m.v})`),
    ping: (m) => ask('(p) => { lastAgentPing = p; }')({ status: m.status, agent: m.agent, at: m.at }),
    panic: () => handlers.get('control:stop')({ sender: webContents }),
    model: (m) => { byId('model-select').value = m.v; byId('model-select').fire('change'); },
    // the size of today's window, which also holds the pet
    size: (m) => ask(`appState.settings.chatW = ${+m.w}; appState.settings.chatH = ${+m.h}; save()`),
    focus: (m) => { focused = !!m.v; },
    click: (m) => { const n = find(m.i); if (n && !n.disabled) n.fire('click'); },
    // a slider or a color sends "input" while it moves and "change" at the end; the others send both at once
    input: (m) => { const n = find(m.i); if (n) { n.value = m.v; n.fire('input'); } },
    change: (m) => { const n = find(m.i); if (n) { n.value = m.v; n.fire('input'); n.fire('change'); } },
    enter: (m) => { const n = find(m.i); did.change(m); if (n) n.fire('keydown', { key: 'Enter' }); },
  };
  function start() {
    vm.runInContext('(function (require, process) {' + fs.readFileSync(path.join(__dirname, 'preload.js'), 'utf8') + '\n})', ctx)(() => ({ ipcRenderer, contextBridge: { exposeInMainWorld: (k, v) => { window[k] = v; } } }), process);
    doc.load(fs.readFileSync(path.join(__dirname, 'index.html'), 'utf8'));
    for (const f of ['md.js', 'fx.js', 'smooth.js', 'cat.js', 'renderer.js']) vm.runInContext(fs.readFileSync(path.join(__dirname, f), 'utf8'), ctx, { filename: f });
    // The Rust pet moves, looks around, listens to music and makes remarks by itself, so the page's own versions rest.
    window.gotRemarks = (list) => tell('remarks ' + JSON.stringify(list));
    window.wentDown = () => { downs++; doc.touch(); };
    ask(`loop = pollCursor = async () => {}; scheduleRemark = syncRoam = () => {};
      const scrolls = scrollDown; scrollDown = (now) => { if (now) wentDown(); scrolls(now); };
      startMusic = async (m) => { if (m) appState.settings.listenMode = m; appState.settings.listen = true; save(); return { ok: true, mode: appState.settings.listenMode || 'system' }; };
      stopMusic = (keep) => { if (!keep) appState.settings.listen = false; save(); };
      toggleListen = async () => { if (music.on) stopMusic(); else await startMusic(); };
      Object.defineProperty(music, 'on', { get: () => !!appState.settings.listen, set() {} });
      window.pet.media.start = () => {};
      // painting the pet needs today's window; a running timer goes on there
      openPainter = () => {
        if (busy) { showSettings(false); addMsg('pet', 'Let me finish this first, then ask me again.'); return; }
        closeChat(); putChatAway(); window.pet.handover('paint'); window.pet.handover('done');
      };`);
    commands = ask('COMMANDS.map((c) => [c[0], c[1] || "", c[2]])');
    awake = ask('() => chatOpen || busy');
    let buf = '';
    const pipe = require('net').connect(uiPipe);
    pipe.setEncoding('utf8');
    pipe.on('error', () => app.quit());
    pipe.on('close', () => app.quit()); // the chat window is gone, so nobody can see us any more
    pipe.on('data', (d) => {
      buf += d;
      for (let nl; (nl = buf.indexOf('\n')) >= 0;) {
        const line = buf.slice(0, nl); buf = buf.slice(nl + 1);
        guard(() => { const m = JSON.parse(line); if (Object.hasOwn(did, m.e)) did[m.e](m); })();
      }
    });
  }
  return { ipc, win, dialog, start, _test: { doc, ask, did, flush, webContents } };
};
