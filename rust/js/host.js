'use strict';
// What the chat's JavaScript (main.js, headless.js, agent.js, providers.js, control.js ...) expects from Node and Electron, for the
// small engine inside the Rust pet (rust/src/js.rs). Only what that code uses is here. The work itself is done in Rust:
//   __call(name, json) -> json       answers at once; throws { message, code }
//   __start(name, json, bytes) -> id starts something that reports back through __event(id, kind, data)
//   __tell(id, json, bytes)          more for something that is running
// Runs once as a function: (root, files) => run, where files has the app's own scripts by name.
(function (root, files) {
  const call = (name, ...a) => {
    const r = JSON.parse(__call(name, JSON.stringify(a)));
    if (r.error !== undefined) throw Object.assign(new Error(r.error), { code: r.code });
    return r.ok;
  };
  const report = (e) => __log(String((e && e.stack && (e.message || '') + '\n' + e.stack) || e));
  const safely = (f, ...a) => { try { return f(...a); } catch (e) { report(e); return undefined; } };

  // ---- events from Rust
  const running = new Map(); // id -> handler(kind, data)
  const start = (name, args, on, bytes) => { const id = __start(name, JSON.stringify(args), bytes); running.set(id, on); return id; };
  const tell = (id, what, bytes) => __tell(id, JSON.stringify(what), bytes);
  root.__event = (id, kind, data) => { const on = running.get(id); if (on) safely(on, kind, data); };
  const once = (name, ...args) => new Promise((done, fail) => {
    const id = start(name, args, (kind, data) => { running.delete(id); if (kind === 'fail') fail(new Error(data)); else done(data === undefined ? undefined : JSON.parse(data)); });
  });

  // ---- timers
  const timers = new Map();
  let lastTimer = 0;
  const addTimer = (f, ms, every, a) => {
    ms = Math.max(1, Math.min(0x7fffffff, Number(ms) || 0));
    const id = ++lastTimer, t = { f, a, at: __now() + ms, every: every ? ms : 0 };
    timers.set(id, t);
    return { id, ref() { return this; }, unref() { return this; }, [Symbol.toPrimitive]: () => id };
  };
  const clear = (t) => { if (t != null) timers.delete(typeof t === 'object' ? t.id : t); };
  // Runs what is due; answers in how many ms the next one is.
  root.__tick = () => {
    const now = __now();
    for (const [id, t] of [...timers].filter((x) => x[1].at <= now).sort((a, b) => a[1].at - b[1].at || a[0] - b[0])) {
      if (!timers.has(id)) continue;
      if (t.every) t.at = Math.max(now, t.at + t.every); else timers.delete(id);
      safely(t.f, ...t.a);
    }
    let next = Infinity;
    for (const t of timers.values()) next = Math.min(next, t.at);
    return Math.max(0, Math.min(3600000, next - __now()));
  };

  // ---- bytes and text
  const bytesOf = (v) => (v instanceof Uint8Array ? v : v instanceof ArrayBuffer ? new Uint8Array(v) : ArrayBuffer.isView(v) ? new Uint8Array(v.buffer, v.byteOffset, v.byteLength) : new Uint8Array(__utf8(String(v).toWellFormed())));
  class Buffer extends Uint8Array {
    static from(v, enc) {
      if (typeof v === 'string') {
        if (enc === 'base64') return new Buffer(__unb64(v));
        if (enc === 'utf16le') { const b = new Buffer(v.length * 2); for (let i = 0; i < v.length; i++) { const c = v.charCodeAt(i); b[i * 2] = c & 255; b[i * 2 + 1] = c >> 8; } return b; }
        return new Buffer(__utf8(v.toWellFormed()));
      }
      if (v instanceof ArrayBuffer) return new Buffer(v);
      const b = new Buffer(v.length); b.set(v); return b;
    }
    static alloc(n) { return new Buffer(n); }
    static isBuffer(b) { return b instanceof Buffer; }
    static concat(list) { const out = new Buffer(list.reduce((n, b) => n + b.length, 0)); let at = 0; for (const b of list) { out.set(b, at); at += b.length; } return out; }
    toString(enc, from = 0, to = this.length) { const part = this.subarray(from, to); return enc === 'base64' ? __b64(part) : __text(part); }
  }
  class TextDecoder {
    decode(v, { stream } = {}) {
      let b = v ? bytesOf(v) : new Uint8Array(0);
      if (this.rest) { b = Buffer.concat([this.rest, b]); this.rest = null; }
      if (stream) { // a letter cut in two waits for its other half
        let n = 0;
        for (let i = 1; i <= Math.min(3, b.length); i++) { const c = b[b.length - i]; if ((c & 0xc0) === 0x80) continue; if (c >= 0xc0 && i < (c >= 0xf0 ? 4 : c >= 0xe0 ? 3 : 2)) n = i; break; }
        if (n) { this.rest = b.slice(b.length - n); b = b.subarray(0, b.length - n); }
      }
      return __text(b);
    }
  }
  class TextEncoder { encode(s) { return new Uint8Array(__utf8(String(s).toWellFormed())); } }
  function structuredClone(v, seen = new Map()) {
    if (typeof v === 'function' || typeof v === 'symbol') throw new Error('could not be cloned');
    if (v === null || typeof v !== 'object') return v;
    if (seen.has(v)) return seen.get(v);
    const keep = (c) => { seen.set(v, c); return c; };
    if (v instanceof Date) return keep(new Date(v.getTime()));
    if (v instanceof ArrayBuffer) return keep(v.slice(0));
    if (v instanceof Buffer) return keep(new Uint8Array(v));
    if (ArrayBuffer.isView(v)) return keep(v.slice());
    if (v instanceof Error) return keep(Object.assign(new Error(v.message), { name: v.name, stack: v.stack }));
    if (v instanceof Map) { const c = keep(new Map()); for (const [k, x] of v) c.set(structuredClone(k, seen), structuredClone(x, seen)); return c; }
    if (v instanceof Set) { const c = keep(new Set()); for (const x of v) c.add(structuredClone(x, seen)); return c; }
    const c = keep(Array.isArray(v) ? new Array(v.length) : {});
    for (const k of Object.keys(v)) c[k] = structuredClone(v[k], seen);
    return c;
  }

  // ---- dates. The engine uses today's distance from UTC for every date on Windows, which is an hour off across a clock change,
  // so local times are worked out here from the distance on the day itself.
  const Real = Date;
  const offset = (t) => (Number.isFinite(t) ? call('offset', t) : NaN) * 60000;
  const toLocal = (t) => new Real(t + offset(t)); // its UTC fields are the local ones
  const fromLocal = (l) => { const t = l - offset(l); return l - offset(t); };
  class LocalDate extends Real {
    constructor(...a) {
      if (a.length > 1) { const [y, m, d = 1, h = 0, min = 0, s = 0, ms = 0] = a; super(fromLocal(Real.UTC(y, m, d, h, min, s, ms))); }
      else if (a.length) super(typeof a[0] === 'string' ? LocalDate.parse(a[0]) : a[0]);
      else super();
    }
    // no time zone in the text means local time, except for a bare 2026-12-31
    static parse(s) { const zone = /(?:Z|GMT|UTC|[+-]\d\d:?\d\d)\s*(?:\(.*\))?$/i.test(s) || /^\d{4}(-\d\d){0,2}$/.test(s); return zone ? Real.parse(s) : fromLocal(Real.parse(s + (/^\d{4}-\d\d-\d\dT/.test(s) ? 'Z' : ' GMT'))); }
    getTimezoneOffset() { return -offset(this.getTime()) / 60000; }
    toString() {
      if (isNaN(this)) return 'Invalid Date';
      const o = -this.getTimezoneOffset(), two = (n) => String(Math.floor(n)).padStart(2, '0');
      return toLocal(this.getTime()).toUTCString().replace(/^(\w+), (\d+) (\w+) (\d+) (.*) GMT$/, '$1 $3 $2 $4 $5') + ' GMT' + (o < 0 ? '-' : '+') + two(Math.abs(o) / 60) + two(Math.abs(o) % 60);
    }
    toDateString() { return this.toString().slice(0, 15); }
    toLocaleString(_l, o) {
      const d = toLocal(this.getTime()), day = DAYS[d.getUTCDay()], month = MONTHS[d.getUTCMonth()], rest = ` ${d.getUTCDate()}, ${d.getUTCFullYear()}`;
      const time = call('clock', d.getUTCHours(), d.getUTCMinutes()); // 12 or 24 hours, as set in Windows
      return o && o.dateStyle === 'full' ? `${day}, ${month}${rest} at ${time}` : `${month.slice(0, 3)}${rest}, ${time}`;
    }
    toLocaleTimeString() { const d = toLocal(this.getTime()); return call('clock', d.getUTCHours(), d.getUTCMinutes()); }
    toLocaleDateString(_l, o) { const d = toLocal(this.getTime()); return o && o.weekday ? DAYS[d.getUTCDay()].slice(0, 3) : `${MONTHS[d.getUTCMonth()].slice(0, 3)} ${d.getUTCDate()}, ${d.getUTCFullYear()}`; }
  }
  const DAYS = ['Sunday', 'Monday', 'Tuesday', 'Wednesday', 'Thursday', 'Friday', 'Saturday'];
  const MONTHS = ['January', 'February', 'March', 'April', 'May', 'June', 'July', 'August', 'September', 'October', 'November', 'December'];
  for (const part of ['FullYear', 'Month', 'Date', 'Day', 'Hours', 'Minutes', 'Seconds', 'Milliseconds']) {
    Object.defineProperty(LocalDate.prototype, 'get' + part, { value() { return toLocal(this.getTime())['getUTC' + part](); } });
    if (part !== 'Day') Object.defineProperty(LocalDate.prototype, 'set' + part, { value(...a) { const l = toLocal(this.getTime()); l['setUTC' + part](...a); return this.setTime(fromLocal(l.getTime())); } });
  }

  // ---- stopping, addresses, the web
  class AbortSignal {
    constructor() { this.aborted = false; this.reason = undefined; this.list = []; this.onabort = null; }
    addEventListener(_t, f) { this.list.push(f); }
    removeEventListener(_t, f) { this.list = this.list.filter((x) => x !== f); }
    throwIfAborted() { if (this.aborted) throw this.reason; }
    static timeout(ms) { const c = new AbortController(); addTimer(() => c.abort(Object.assign(new Error('The operation was aborted due to timeout'), { name: 'TimeoutError' })), ms, false, []); return c.signal; }
  }
  class AbortController {
    constructor() { this.signal = new AbortSignal(); }
    abort(reason) {
      const s = this.signal;
      if (s.aborted) return;
      s.aborted = true;
      s.reason = reason === undefined ? Object.assign(new Error('This operation was aborted'), { name: 'AbortError' }) : reason;
      for (const f of [s.onabort, ...s.list]) if (f) safely(f, { type: 'abort', target: s });
    }
  }
  // Read by the same rules as a browser (the url crate), since main.js decides by it what may be opened.
  class URL {
    constructor(text, base) { Object.assign(this, call('url', String(text).toWellFormed(), base === undefined ? null : String(base))); }
    get searchParams() { const q = call('query', this.href); return { get: (k) => { const hit = q.find((x) => x[0] === k); return hit ? hit[1] : null; } }; }
    toString() { return this.href; }
    toJSON() { return this.href; }
  }
  const low = (h) => Object.fromEntries(Object.entries(h || {}).map(([k, v]) => [k.toLowerCase(), v]));
  function fetch(url, { method = 'GET', headers, body, signal } = {}) {
    return new Promise((done, fail) => {
      if (signal && signal.aborted) { fail(signal.reason); return; }
      const parts = [], waits = [];
      let over = null, res = null, seen = false; // over: { done } or { error }
      const give = () => { while (waits.length && (parts.length || over)) { const w = waits.shift(); if (parts.length) w.done({ done: false, value: parts.shift() }); else if (over.error) w.fail(over.error); else w.done({ done: true, value: undefined }); } };
      const finish = (error) => { if (over) return; over = { error }; running.delete(id); if (signal) signal.removeEventListener('abort', stop); if (!res && error) fail(error); give(); };
      const stop = () => { tell(id, 'stop'); parts.length = 0; finish(signal.reason); };
      const id = start('http', [method, String(url), Object.entries(headers || {})], (kind, data) => {
        if (kind === 'head') {
          const { status, headers: h } = JSON.parse(data), all = low(h);
          const read = () => new Promise((d, f) => { seen = true; waits.push({ done: d, fail: f }); give(); });
          const bytes = async () => { const got = []; for (;;) { const r = await read(); if (r.done) return Buffer.concat(got); got.push(r.value); } };
          const cancel = async () => { if (!over) { tell(id, 'stop'); parts.length = 0; finish(); } };
          res = { status, ok: status >= 200 && status < 300, url: String(url), headers: { get: (k) => (all[k.toLowerCase()] === undefined ? null : all[k.toLowerCase()]) },
            body: { getReader: () => ({ read, cancel, releaseLock() {} }), cancel }, get bodyUsed() { return seen; },
            text: async () => __text(await bytes()), json: async () => JSON.parse(__text(await bytes())), arrayBuffer: async () => (await bytes()).buffer };
          done(res);
        } else if (kind === 'data') { parts.push(new Uint8Array(data)); give(); } else if (kind === 'end') finish(); else finish(Object.assign(new TypeError('fetch failed'), { cause: Object.assign(new Error(data), { code: data.split(':')[0] }) }));
      }, body == null ? undefined : bytesOf(body));
      if (signal) signal.addEventListener('abort', stop);
    });
  }

  // ---- Node's modules
  class Emitter {
    on(t, f) { const e = this.events || (this.events = {}); (e[t] || (e[t] = [])).push(f); return this; }
    once(t, f) { const g = (...a) => { this.off(t, g); f(...a); }; return this.on(t, g); }
    off(t, f) { if (this.events && this.events[t]) this.events[t] = this.events[t].filter((x) => x !== f); return this; }
    emit(t, ...a) { const l = (this.events && this.events[t]) || []; for (const f of [...l]) safely(f, ...a); return l.length > 0; }
    setEncoding() { this.text = new TextDecoder(); }
    data(bytes) { this.emit('data', this.text ? this.text.decode(bytes, { stream: true }) : Buffer.from(bytes)); }
  }
  const path = (() => {
    const split = (p) => { const m = /^([A-Za-z]:|\\\\[^\\/]+[\\/][^\\/]+)?([\\/])?/.exec(p); return { drive: (m[1] || '').replace(/\//g, '\\'), abs: !!m[2] || /^\\\\/.test(p), rest: p.slice(m[0].length) }; };
    const normalize = (p) => {
      const { drive, abs, rest } = split(p), out = [];
      for (const x of rest.split(/[\\/]+/)) { if (!x || x === '.') continue; if (x === '..' && out.length && out[out.length - 1] !== '..') out.pop(); else if (x !== '..' || !abs) out.push(x); }
      return drive + (abs ? '\\' : '') + out.join('\\') || '.';
    };
    const resolve = (...list) => {
      let p = '';
      for (const x of list.map(String).filter(Boolean)) { const s = split(x); p = s.abs && s.drive ? x : s.abs ? split(p || call('cwd')).drive + x : s.drive && s.drive.toLowerCase() !== split(p).drive.toLowerCase() ? x + '\\' : (p || call('cwd')) + '\\' + s.rest; }
      return normalize(p || call('cwd'));
    };
    const basename = (p, ext) => { const b = p.replace(/[\\/]+$/, '').split(/[\\/]/).pop().replace(/^[A-Za-z]:/, ''); return ext && b !== ext && b.endsWith(ext) ? b.slice(0, -ext.length) : b; };
    return {
      sep: '\\', normalize, resolve, basename,
      join: (...a) => normalize(a.filter(Boolean).join('\\')),
      isAbsolute: (p) => split(p).abs,
      extname: (p) => { const m = /[^.](\.[^.]*)$/.exec(basename(p)); return m ? m[1] : ''; },
      dirname: (p) => { const { drive, abs, rest } = split(p), parts = rest.split(/[\\/]+/).filter(Boolean); parts.pop(); return drive + (abs ? '\\' : '') + parts.join('\\') || '.'; },
      relative(from, to) {
        const a = resolve(from).split('\\').filter(Boolean), b = resolve(to).split('\\').filter(Boolean);
        if (a[0].toLowerCase() !== b[0].toLowerCase()) return resolve(to);
        let n = 0; while (n < a.length && n < b.length && a[n].toLowerCase() === b[n].toLowerCase()) n++;
        return [...a.slice(n).map(() => '..'), ...b.slice(n)].join('\\');
      },
    };
  })();
  const HERE = 'app:'; // where the app's own files are: inside this program
  const own = (p) => { const s = String(p); return s.startsWith(HERE) ? s.slice(HERE.length).replace(/^[\\/]+/, '').replace(/\\/g, '/') : null; };
  const info = (r) => ({ size: r.size, mtimeMs: r.time, mtime: new LocalDate(r.time), isFile: () => r.file, isDirectory: () => r.dir, isSymbolicLink: () => r.link });
  const flagOf = (o) => (o && typeof o === 'object' && o.flag) || 'w';
  const fs = {
    readFileSync(p, enc) {
      const name = own(p), text = enc && (enc.encoding || enc);
      if (name !== null) { if (!(name in files)) throw Object.assign(new Error('ENOENT: ' + name), { code: 'ENOENT' }); return files[name]; }
      return text ? call('read', String(p)) : Buffer.from(call('readBytes', String(p)), 'base64');
    },
    writeFileSync: (p, data, o) => call('write', String(p), String(data).toWellFormed(), flagOf(o)),
    appendFileSync: (p, data) => call('write', String(p), String(data).toWellFormed(), 'a'),
    existsSync: (p) => { const name = own(p); return name !== null ? name in files : call('exists', String(p)); },
    statSync: (p) => info(call('stat', String(p), true)),
    lstatSync: (p) => info(call('stat', String(p), false)),
    readdirSync: (p, o) => { const l = call('list', String(p)); return o && o.withFileTypes ? l.map((r) => ({ name: r.name, ...info(r) })) : l.map((r) => r.name); },
    mkdirSync: (p) => call('mkdir', String(p)),
    unlinkSync: (p) => call('unlink', String(p)),
    rmSync: (p) => { try { call('remove', String(p)); } catch (e) { if (e.code !== 'ENOENT') throw e; } },
    renameSync: (a, b) => call('rename', String(a), String(b)),
    copyFileSync: (a, b) => call('copy', String(a), String(b)),
  };
  function spawn(file, args = [], o = {}) {
    const child = new Emitter();
    child.stdout = new Emitter(); child.stderr = new Emitter(); child.stdin = new Emitter();
    const env = Object.fromEntries(Object.entries(o.env || {}).filter(([k, v]) => v !== undefined && process.env[k] !== v).map(([k, v]) => [k, String(v)]));
    const id = start('spawn', [String(file), args.map(String), { env, cwd: o.cwd || null, shell: !!o.shell, show: o.windowsHide === false, quiet: o.stdio === 'ignore' }], (kind, data) => {
      if (kind === 'pid') { child.pid = +data; child.emit('spawn'); } else if (kind === 'out') child.stdout.data(data); else if (kind === 'err') child.stderr.data(data); else {
        running.delete(id);
        if (kind === 'fail') child.emit('error', Object.assign(new Error(data), { code: data.split(':')[0] }));
        else { child.exitCode = data === undefined ? null : +data; child.emit('exit', child.exitCode, null); child.emit('close', child.exitCode, null); }
      }
    });
    child.stdin.write = (s) => { tell(id, 'write', bytesOf(s)); return true; };
    child.stdin.end = (s) => { if (s !== undefined) child.stdin.write(s); tell(id, 'end'); };
    child.kill = () => { child.killed = true; tell(id, 'stop'); return true; };
    child.unref = child.ref = () => child;
    return child;
  }
  function execFile(file, args, o, done) {
    const child = spawn(file, args, o), out = [], err = [];
    let over = false, late = false;
    const timer = o.timeout ? addTimer(() => { late = true; child.kill(); }, o.timeout, false, []) : null;
    const finish = (e) => { if (over) return; over = true; clear(timer); done(e, Buffer.concat(out).toString(), Buffer.concat(err).toString()); };
    child.stdout.on('data', (d) => out.push(d));
    child.stderr.on('data', (d) => err.push(d));
    child.on('error', finish);
    child.on('exit', (code) => finish(code === 0 && !late ? null : Object.assign(new Error('Command failed: ' + file + (late ? ' (took too long)' : '')), { code: late ? null : code, killed: late })));
    return child;
  }
  function connect(name) { // a named pipe
    const c = new Emitter();
    const id = start('pipe', [name], (kind, data) => { if (kind === 'data') c.data(data); else { running.delete(id); if (kind === 'fail') c.emit('error', new Error(data)); c.emit('close'); } });
    return c;
  }

  // ---- Electron
  const app = new Emitter();
  let quitting = false;
  Object.assign(app, {
    isPackaged: call('packaged'),
    commandLine: null,
    getPath: (n) => call('folder', n), getAppPath: () => call('appFolder'), getVersion: () => JSON.parse(files['package.json']).version,
    requestSingleInstanceLock: () => true, // the pet starts one of us at a time
    whenReady: () => Promise.resolve(),
    quit: () => { if (!quitting) { quitting = true; app.emit('will-quit'); __quit(0); } },
    exit: (code) => __quit(code || 0), relaunch() {},
    getLoginItemSettings: () => ({ openAtLogin: call('login') }),
    setLoginItemSettings: ({ openAtLogin }) => call('setLogin', !!openAtLogin),
  });
  const inside = (r, p) => p.x >= r.x && p.y >= r.y && p.x < r.x + r.width && p.y < r.y + r.height;
  const away = (r, p) => Math.hypot(Math.max(r.x - p.x, 0, p.x - r.x - r.width), Math.max(r.y - p.y, 0, p.y - r.y - r.height));
  const nearest = (list, p, rect) => list.find((d) => inside(rect(d), p)) || [...list].sort((a, b) => away(rect(a), p) - away(rect(b), p))[0];
  // Positions in the chat's code are in units of 1/96 inch: each screen keeps its real corner, and its size is divided by its scaling.
  const displays = () => call('displays').map((d) => ({ id: d.id, scaleFactor: d.scale, real: d.real, primary: d.primary,
    bounds: { x: d.real.x, y: d.real.y, width: Math.round(d.real.width / d.scale), height: Math.round(d.real.height / d.scale) },
    size: { width: Math.round(d.real.width / d.scale), height: Math.round(d.real.height / d.scale) },
    workArea: { x: d.real.x + (d.work.x - d.real.x) / d.scale, y: d.real.y + (d.work.y - d.real.y) / d.scale, width: Math.round(d.work.width / d.scale), height: Math.round(d.work.height / d.scale) } }));
  const screen = new Emitter();
  Object.assign(screen, {
    getAllDisplays: displays,
    getPrimaryDisplay: () => { const l = displays(); return l.find((d) => d.primary) || l[0]; },
    getDisplayNearestPoint: (p) => nearest(displays(), p, (d) => d.bounds),
    getDisplayMatching: (r) => nearest(displays(), { x: r.x + r.width / 2, y: r.y + r.height / 2 }, (d) => d.bounds),
    dipToScreenPoint: (p) => { const d = nearest(displays(), p, (x) => x.bounds); return { x: Math.round(d.real.x + (p.x - d.real.x) * d.scaleFactor), y: Math.round(d.real.y + (p.y - d.real.y) * d.scaleFactor) }; },
    screenToDipPoint: (p) => { const d = nearest(displays(), p, (x) => x.real); return { x: Math.round(d.real.x + (p.x - d.real.x) / d.scaleFactor), y: Math.round(d.real.y + (p.y - d.real.y) / d.scaleFactor) }; },
    getCursorScreenPoint: () => screen.screenToDipPoint(call('cursor')),
  });
  const plainDialog = (o) => (o && typeof o === 'object' ? o : {});
  const dialog = {
    showMessageBox: (...a) => { const o = plainDialog(a[a.length - 1]); return once('ask', { type: o.type || 'none', title: o.title || 'Bloop', message: o.message || '', detail: o.detail || '', buttons: o.buttons || ['OK'], first: o.defaultId || 0, cancel: o.cancelId || 0 }); },
    showOpenDialog: (...a) => { const o = plainDialog(a[a.length - 1]); return once('choose', { title: o.title || '', folder: (o.properties || []).includes('openDirectory'), filters: (o.filters || []).map((f) => [f.name, f.extensions.map((e) => '*.' + e).join(';')]) }).then((p) => ({ canceled: !p, filePaths: p ? [p] : [] })); },
  };
  const hotkeys = [];
  const globalShortcut = { register: (keys, f) => { const id = start('hotkey', [keys], () => f()); hotkeys.push(id); return true; }, unregisterAll: () => { for (const id of hotkeys.splice(0)) { tell(id, 'stop'); running.delete(id); } } };
  const safeStorage = {
    isAsyncEncryptionAvailable: async () => call('canProtect'),
    encryptStringAsync: async (s) => Buffer.from(call('protect', String(s)), 'base64'),
    decryptStringAsync: async (b) => ({ result: call('unprotect', Buffer.from(b).toString('base64')), shouldReEncrypt: false }),
  };
  // A real web page (Bloop Browser, speech to text) needs the real Electron: helper.js has the window and does what it is told.
  // All of them share one Electron, because two with the same profile folder would lock each other out of it.
  let helperId = 0, lastPart = 0;
  const parts = new Map(); // number -> hear(message), or hear(null) when the helper is gone
  function helper(what, hear) {
    const part = ++lastPart;
    parts.set(part, hear);
    const first = !helperId;
    if (first) {
      const id = helperId = start('helper', [], (kind, data) => {
        if (kind === 'line') { const m = JSON.parse(data), f = parts.get(m.part); if (f) safely(f, m); return; }
        running.delete(id);
        if (helperId !== id) return;
        helperId = 0;
        const all = [...parts.values()];
        parts.clear();
        for (const f of all) safely(f, null);
      });
    }
    tell(helperId, { part, ...what });
    return part;
  }
  function helperDone(part) {
    if (!parts.delete(part)) return;
    if (parts.size) tell(helperId, { part, what: 'close' }); else { tell(helperId, 'stop'); helperId = 0; }
  }
  class BrowserWindow extends Emitter {
    constructor(options) {
      super();
      this.gone = false; this.waits = new Map(); this.n = 0; this.address = ''; this.size = [options.width || 800, options.height || 600];
      const { preload } = options.webPreferences || {};
      this.part = helper({ what: 'window', options: { ...options, preload: preload ? own(preload) : '' } }, (m) => { if (m) this.hear(m); else this.end(); });
      const page = this.webContents = new Emitter();
      Object.assign(page, {
        executeJavaScript: (code) => this.ask('js', code), getURL: () => this.address, goBack: () => { this.ask('back').catch(() => {}); },
        send: (ch, ...a) => { this.ask('send', ch, ...a.map((v) => this.pack(v))).catch(() => {}); }, setWindowOpenHandler() {}, isDestroyed: () => this.gone,
      });
      const all = ['setBounds', 'restore', 'setAlwaysOnTop', 'show', 'moveTop', 'focus'];
      for (const k of all) this[k] = (...a) => { this.ask(k, ...a).catch(() => {}); };
    }
    // sound goes over as text
    pack(v) { return v instanceof Float32Array ? { f32: __b64(bytesOf(v)) } : v && typeof v === 'object' && !Array.isArray(v) ? Object.fromEntries(Object.entries(v).map(([k, x]) => [k, this.pack(x)])) : v; }
    ask(what, ...args) { if (this.gone) return Promise.reject(new Error('The window is closed.')); return new Promise((done, fail) => { this.waits.set(++this.n, { done, fail }); tell(helperId, { part: this.part, n: this.n, what, args }); }); }
    hear(m) {
      if (m.address !== undefined) this.address = m.address;
      if (m.size) this.size = m.size;
      if (m.event === 'closed') { this.end(); return; }
      if (m.event) { this.webContents.emit(m.event, {}, ...(m.args || [])); return; }
      const w = this.waits.get(m.n);
      this.waits.delete(m.n);
      if (w) { if (m.error !== undefined) w.fail(new Error(m.error)); else w.done(m.value); }
    }
    end() { if (this.gone) return; this.gone = true; helperDone(this.part); this.webContents.emit('render-process-gone', {}); this.emit('closed'); for (const w of this.waits.values()) w.fail(new Error('The window is closed.')); this.waits.clear(); }
    loadURL(url) { return this.ask('loadURL', url); }
    loadFile(file) { return this.ask('loadFile', own(file)); }
    isDestroyed() { return this.gone; }
    isMinimized() { return false; }
    getSize() { return this.size; }
    setMenuBarVisibility() {}
    destroy() { this.end(); }
  }
  const electron = {
    app, screen, dialog, globalShortcut, safeStorage, BrowserWindow, session: {}, Menu: {}, Tray: null, nativeImage: {}, ipcMain: null,
    shell: { openExternal: (u) => once('open', String(u)).then(() => undefined), openPath: (p) => once('open', String(p)).then(() => '', (e) => e.message) },
    clipboard: { readText: () => call('clipboard'), writeText: (t) => call('setClipboard', String(t).toWellFormed()) },
    powerMonitor: Object.assign(new Emitter(), { getSystemIdleTime: () => call('idle') }),
    desktopCapturer: { getSources: async () => { throw new Error('the screen is read by the Rust helper'); } },
  };
  // Downloading and starting the installer is electron-updater's work, so it runs in the real app.
  const autoUpdater = new Emitter();
  Object.assign(autoUpdater, {
    checkForUpdates: async () => null,
    downloadUpdate: () => new Promise((done, fail) => {
      autoUpdater.part = helper({ what: 'update' }, (m) => {
        if (!m) fail(new Error('the updater stopped')); else if (m.percent !== undefined) autoUpdater.emit('download-progress', { percent: m.percent }); else if (m.error !== undefined) fail(new Error(m.error)); else if (m.ready) done();
      });
    }),
    quitAndInstall: () => tell(helperId, { part: autoUpdater.part, what: 'install' }),
  });

  const process = { platform: 'win32', argv: call('argv'), env: call('env'), pid: call('pid'), execPath: call('exe'), resourcesPath: '', stdout: { write: (s) => __out(String(s).toWellFormed()) } };
  const say = (...a) => __log(a.map((x) => (x instanceof Error ? (x.message || '') + '\n' + x.stack : typeof x === 'object' ? JSON.stringify(x) : String(x))).join(' '));
  const console = { log: say, info: say, warn: say, error: say, debug() {} };

  const builtin = {
    fs, path, electron, os: { homedir: () => process.env.USERPROFILE || '', tmpdir: () => process.env.TEMP || '' },
    child_process: { spawn, execFile, exec: (cmd, o, done) => execFile(cmd, [], { ...o, shell: true }, done) },
    net: { connect }, http: {}, crypto: { randomUUID: () => call('uuid') }, 'electron-updater': { autoUpdater },
    // The page's scripts share this engine's one global scope; what headless.js gives them is found behind it.
    vm: { createContext: (w) => { Object.setPrototypeOf(root, w); return w; }, runInContext: (code, _ctx, o) => __eval(code, (o && o.filename) || 'page') },
  };
  const loaded = {};
  function require(name) {
    if (name in builtin) return builtin[name];
    const file = name.replace(/^(\.\.?\/)+/, '').replace(/(\.js|\.json)?$/, (e) => e || '.js');
    if (loaded[file]) return loaded[file].exports;
    if (!(file in files)) throw Object.assign(new Error("Cannot find module '" + name + "'"), { code: 'MODULE_NOT_FOUND' });
    const module = loaded[file] = { exports: {} };
    if (file.endsWith('.json')) { module.exports = JSON.parse(files[file]); return module.exports; }
    __eval('(function (exports, require, module, __filename, __dirname) {' + files[file] + '\n})', file)(module.exports, require, module, HERE + '\\' + file, HERE);
    return module.exports;
  }

  const globals = { Buffer, TextDecoder, TextEncoder, structuredClone, Date: LocalDate, AbortSignal, AbortController, URL, fetch, process, console,
    setTimeout: (f, ms, ...a) => addTimer(f, ms, false, a), setInterval: (f, ms, ...a) => addTimer(f, ms, true, a), setImmediate: (f, ...a) => addTimer(f, 0, false, a), clearTimeout: clear, clearInterval: clear };
  for (const [k, v] of Object.entries(globals)) Object.defineProperty(root, k, { value: v, writable: true, configurable: true, enumerable: false });
  return require;
})
