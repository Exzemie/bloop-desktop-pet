'use strict';
// The chat without a browser (headless.js): the real renderer.js on the small page in page.js, with a pretend main process.
const { test, after } = require('node:test');
const assert = require('node:assert');
const fs = require('fs');
const os = require('os');
const path = require('path');
const net = require('net');
process.argv.push('--companion=chat'); // what preload.js looks for
const createHeadless = require('../headless');

const tmp = fs.mkdtempSync(path.join(os.tmpdir(), 'bloop-headless-'));
after(() => fs.rmSync(tmp, { recursive: true, force: true }));
const { setTimeout: later, setInterval: every } = globalThis;
const sleep = (ms) => new Promise((r) => later(r, ms));
// the page's own timers must not keep the test running
globalThis.setTimeout = (...a) => later(...a).unref();
globalThis.setInterval = (...a) => every(...a).unref();

let n = 0;
async function open(t, { state = {}, answer = 'Hello **there**.' } = {}) {
  const sock = process.platform === 'win32' ? '\\\\.\\pipe\\bloop-test-' + process.pid + '-' + ++n : path.join(tmp, 's' + ++n);
  let peer;
  const server = net.createServer((s) => { peer = s; s.on('error', () => {}); });
  await new Promise((r) => server.listen(sock, r));
  const seen = { lines: [], asked: [], quit: 0, saved: null };
  const h = createHeadless({
    electron: { app: { disableHardwareAcceleration() {}, getPath: () => tmp, quit: () => { seen.quit++; } }, dialog: { showMessageBox: async (...a) => ({ response: a.length }) } },
    tell: (l) => seen.lines.push(l), uiPipe: sock,
  });
  const ai = { running: true, provider: 'ollama', short: 'Ollama', cloud: false, models: ['m1', 'm2'], allModels: ['m1', 'm2'] };
  const given = {
    'state:load': () => state, 'ai:status': () => ai, 'memory:snapshot': () => ({}), 'memory:usage': () => ({ user: 0, memory: 0 }), 'memory:list': () => ({ user: ['likes tea'], memory: [], skills: [] }),
    'ai:config:get': () => ({ provider: 'ollama', temperature: 0.4, providers: [{ id: 'ollama', label: 'Ollama', short: 'Ollama', local: true, keyless: true }] }),
    'ai:chat': async (_e, q) => { seen.asked.push(q); for (const token of answer.match(/.{1,5}/gs)) h._test.webContents.send('ai:token', { id: q.id, token }); return { ok: true, tokens: answer.match(/.{1,5}/gs).length }; },
    'memory:logChat': () => {}, 'apps:config': () => ({ mode: 'whitelist', approved: [], blocked: [] }), 'app:login:get': () => false, 'win:chatSize': (_e, w, hh) => ({ w, h: hh }), 'talk:enable': () => ({ ok: true }),
    'control:get': () => ({ policy: { enabled: false }, platform: process.platform, sessionApproved: [] }), 'app:version': () => ({ version: '1' }), 'input:enable': () => ({ ok: true }), 'obsidian:status': () => ({}),
  };
  for (const [ch, f] of Object.entries(given)) h.ipc.handle(ch, f);
  h.ipc.on('state:save', (_e, s) => { seen.saved = s; });
  h.start();
  t.after(() => { peer && peer.destroy(); server.close(); });
  const view = { msgs: new Map(), rows: new Map() };
  const read = () => {
    for (const l of seen.lines.splice(0)) {
      if (!l.startsWith('view ')) { (seen.other = seen.other || []).push(l); continue; }
      const v = JSON.parse(l.slice(5));
      for (const k of ['msgs', 'rows']) if (v[k]) { const all = new Map([...view[k], ...v[k].set.map((x) => [x.i, x])]); view[k] = new Map(v[k].order.map((i) => [i, all.get(i)])); delete v[k]; }
      Object.assign(view, v);
    }
    return view;
  };
  const until = async (f) => { for (let i = 0; i < 200; i++) { read(); if (f(view)) return; await sleep(20); } assert.fail('never happened: ' + f); };
  const text = (x) => (typeof x === 'string' ? x : (x.k || []).map(text).join(''));
  await until(() => peer);
  return { h, seen, view, until, text, did: h._test.did, msgs: () => [...read().msgs.values()].map((m) => [m.c, text(m)]) };
}

test('a question is answered, drawn and remembered for the next opening', async (t) => {
  const c = await open(t);
  await c.until((v) => v.open && v.msgs.size && /READY/.test(v.head.status));
  assert.deepStrictEqual(c.view.head.models, ['m1', 'm2']);
  assert.match(c.view.colors.bg, /^#[0-9a-f]{6}$/);
  c.did.send({ v: 'hi' });
  await c.until((v) => v.msgs.size === 3 && !v.busy);
  assert.deepStrictEqual(c.msgs().slice(-2), [['msg user', 'hi'], ['msg pet', 'Hello there.']]);
  assert.strictEqual(c.seen.asked[0].messages.at(-1).content, 'hi');
  c.h._test.ask('putChatAway()');
  const again = await open(t);
  await again.until((v) => v.msgs.size === 3);
  assert.ok(JSON.stringify([...again.view.msgs.values()].at(-1)).includes('"t":"b"'), 'still formatted');
});

test('every setting is offered, and changing one is saved', async (t) => {
  const c = await open(t, { state: { settings: { aiSaveChats: false } } });
  await c.until((v) => v.open && v.msgs.size);
  c.did.gear();
  await c.until((v) => v.settings && v.rows.size > 60);
  const row = (label) => [...c.view.rows.values()].find((r) => r.k && c.text(r.k[0]) === label);
  c.did.change({ i: row('Theme').k[1].i, v: 'paper' });
  await c.until((v) => v.colors.bg === '#f4f1ea');
  assert.strictEqual(c.seen.saved.theme, 'paper');
  c.did.click({ i: row('Show AI reasoning in chat').k[1].i });
  await c.until(() => c.seen.saved.settings.showThinking === true);
  c.did.esc();
  await c.until((v) => !v.settings && v.open);
});

test('commands work, and none of them needs something the small page lacks', async (t) => {
  const errors = [];
  t.mock.method(console, 'error', (...a) => errors.push(a.join(' ')));
  const c = await open(t, { state: { settings: { aiSaveChats: false, sound: true } } });
  await c.until((v) => v.msgs.size && v.commands);
  for (const cmd of ['/todo add milk', '/todo list', '/help', '/feed', '/trick wave', '/theme ember', '/look fox', '/status', '/roll 2d6', '/pin note', '/think on', '/listen off', '/timer 25m tea', '/remind list', '/wear crown', '/name Sam', '/nonsense']) c.did.send({ v: cmd });
  await c.until(() => c.msgs().some((m) => /nonsense/.test(m[1])) && c.seen.saved && c.seen.saved.name === 'Sam');
  await sleep(100);
  assert.ok(c.msgs().some((m) => /milk/.test(m[1])));
  assert.deepStrictEqual(errors, []);
  assert.ok(c.seen.other.some((l) => l.startsWith('play UklGR')), 'its chirp is a WAV file');
});

test('Copy and the Save / Skip question work', async (t) => {
  const c = await open(t, { state: { settings: { aiSaveChats: false } }, answer: 'So:\n```js\nlet a = 1;\n```\n' });
  const got = {};
  c.h.ipc.handle('clipboard:write', (_e, text) => { got.copied = text; return true; });
  c.h.ipc.on('ask:answer', (_e, id, ok) => { got.answer = [id, ok]; });
  await c.until((v) => v.msgs.size && /READY/.test(v.head.status));
  c.did.send({ v: 'code' });
  const button = (label) => { let hit; const look = (n) => { if (n.t === 'button' && new RegExp('^' + label, 'i').test(c.text(n))) hit = n; (n.k || []).forEach(look); }; c.view.msgs.forEach(look); return hit; };
  await c.until((v) => !v.busy && button('Copy'));
  c.did.click({ i: button('Copy').i });
  await c.until(() => button('Copied'));
  assert.strictEqual(got.copied, 'let a = 1;');
  const seenDown = c.view.down;
  c.h._test.webContents.send('ask:inline', { id: 7, title: 'Remember this?', detail: 'likes tea' });
  await c.until(() => button('Save'));
  assert.ok(c.view.down > seenDown, 'scrolls to it');
  c.did.click({ i: button('Save').i });
  await c.until(() => got.answer);
  assert.deepStrictEqual(got.answer, [7, true]);
});

test('dialogs open without the pretend window as their parent, and closing the chat leaves', async (t) => {
  const c = await open(t, { state: { settings: { aiSaveChats: false } } });
  await c.until((v) => v.open && v.msgs.size);
  assert.deepStrictEqual(await c.h.dialog.showMessageBox(c.h.win, { message: 'x' }), { response: 1 });
  let done = 0;
  c.h.ipc.on('companion:done', () => done++);
  c.did.close();
  await c.until((v) => v.open === false && done);
});

test('the pet can speak in the chat, use its menu, turn peek mode off and pass on what an agent reported', async (t) => {
  const c = await open(t, { state: { settings: { aiSaveChats: false, peek: true }, care: { hunger: 60, affection: 50, bond: 0, fed: 0, last: Date.now() } } });
  await c.until((v) => v.msgs.size);
  c.did.tell({ v: 'Codex is done.' });
  c.did.menu({ v: 'feed' });
  c.did.peek({ v: false });
  c.did.ping({ status: 'done', agent: 'codex', at: Date.now() });
  c.did.send({ v: '/agent' });
  await c.until(() => c.msgs().some((m) => /done from Codex/.test(m[1])) && c.msgs().some((m) => m[1] === 'Codex is done.'));
  assert.strictEqual(c.seen.saved.settings.peek, false);
  assert.ok(c.seen.saved.care.hunger < 30 && c.seen.saved.care.fed === 1);
});

test('makes up remarks for the pet and leaves', async (t) => {
  const i = process.argv.indexOf('--companion=chat');
  process.argv[i] = '--companion=remarks';
  t.after(() => { process.argv[i] = '--companion=chat'; });
  const c = await open(t, { answer: '1. "Ducks have regional accents."\n- Stretch your toes!\n\n* What gets wetter as it dries?\n' });
  let done = 0;
  c.h.ipc.on('companion:done', () => done++);
  await c.until(() => done);
  const line = c.seen.other.find((l) => l.startsWith('remarks '));
  assert.deepStrictEqual(JSON.parse(line.slice(8)), ['Ducks have regional accents.', 'Stretch your toes!', 'What gets wetter as it dries?']);
  assert.ok(!c.view.open, 'without showing a chat');
});
