'use strict';
const test = require('node:test');
const assert = require('node:assert');
const createControl = require('../control');

function make(policy, review) {
  let asked = 0;
  const cfg = { control: policy };
  const c = createControl({
    review,
    dialog: { showMessageBox: async () => { asked++; return { response: 0 }; } },
    screen: { getPrimaryDisplay: () => ({ size: { width: 1920, height: 1080 }, bounds: { x: 0, y: 0 }, scaleFactor: 1 }), dipToScreenPoint: (p) => p },
    clipboard: { readText: () => 'hi' }, getWin: () => null,
    loadIntegrations: () => cfg, saveIntegrations: () => {},
  });
  return { c, asked: () => asked };
}

test('"allow" mode is kept and runs simple actions without asking', async () => {
  const { c, asked } = make({ enabled: true, system: 'allow', autonomy: 'step' });
  assert.strictEqual(c.getPolicy().system, 'allow');
  const r = await c.runTool('read_clipboard', {}, {});
  assert.match(r.text, /UNTRUSTED CLIPBOARD/);
  assert.strictEqual(asked(), 0);
});

test('"allow" never covers risky actions', async () => {
  const { c, asked } = make({ enabled: true, system: 'allow', autonomy: 'step' });
  const r = await c.runTool('sleep_computer', {}, {});
  assert.match(r.text, /Cancelled/);
  assert.strictEqual(asked(), 1);
});

test('wait needs no permission and is clamped', async () => {
  const { c, asked } = make({ enabled: false });
  const r = await c.runTool('wait', { seconds: 0 }, {});
  assert.strictEqual(r.text, 'Waited 0.1 s.');
  assert.strictEqual(asked(), 0);
});

test('drag target outside the screen is rejected before asking', async () => {
  const { c, asked } = make({ enabled: true, mouse: 'always', autonomy: 'step' });
  const r = await c.runTool('mouse_drag', { x: 10, y: 10, to_x: 99999, to_y: 5 }, {});
  assert.match(r.text, /outside the screen/);
  assert.strictEqual(asked(), 0);
});

const task = (request) => ({ task: { approved: false, denied: false, request }, model: 'm', provider: 'ollama' });

test('safety check: a yes skips the dialog and is noted in the result', async () => {
  const seen = [];
  const { c, asked } = make({ enabled: true, screen: 'always', autonomy: 'step', aiReview: true }, async (q) => { seen.push(q); return true; });
  const r = await c.runTool('list_windows', {}, task('what windows are open?'));
  assert.match(r.text, /Approved automatically/);
  assert.strictEqual(asked(), 0);
  assert.strictEqual(seen[0].request, 'what windows are open?');
  assert.strictEqual(seen[0].provider, 'ollama');
});

test('safety check: no, error, or toggle off all fall back to asking', async () => {
  for (const [aiReview, review] of [[true, async () => false], [true, async () => { throw new Error('down'); }], [false, async () => true]]) {
    const { c, asked } = make({ enabled: true, screen: 'always', autonomy: 'step', aiReview }, review);
    await c.runTool('list_windows', {}, task('what windows are open?'));
    assert.strictEqual(asked(), 1);
  }
});

test('safety check is never consulted for risky actions or without a request', async () => {
  let calls = 0;
  const review = async () => { calls++; return true; };
  const { c, asked } = make({ enabled: true, system: 'always', autonomy: 'step', aiReview: true }, review);
  await c.runTool('sleep_computer', {}, task('put my computer to sleep'));
  await c.runTool('read_clipboard', {}, {});
  await c.runTool('read_clipboard', {}, task('what did I copy?')); // clipboard reads always ask a person
  assert.strictEqual(calls, 0);
  assert.strictEqual(asked(), 3);
});

test('safety check can approve a whole task', async () => {
  const { c, asked } = make({ enabled: true, screen: 'once', autonomy: 'task', aiReview: true }, async () => true);
  const ctx = task('what windows are open?');
  const r = await c.runTool('list_windows', {}, ctx);
  assert.ok(ctx.task.approved);
  assert.match(r.text, /approved this task automatically/);
  assert.strictEqual(asked(), 0);
});

test('in a task the safety check approved, each Enter goes to the check with what was typed', async () => {
  const seen = [];
  // approve the task, refuse the Enter (a "yes" would press a real Enter key during the test)
  const review = async (q) => { seen.push(q.action); return !/Press Enter/.test(q.action); };
  const { c, asked } = make({ enabled: true, keyboard: 'once', autonomy: 'task', submit: 'task', aiReview: true }, review);
  const ctx = task('search youtube for lofi');
  ctx.task.lastTyped = 'lofi';
  const r = await c.runTool('press_keys', { keys: 'enter' }, ctx);
  assert.ok(ctx.task.byReview);
  assert.match(seen[1], /Press Enter to submit what was just typed: "lofi"/);
  assert.match(r.text, /Cancelled/);
  assert.strictEqual(asked(), 1);
});

test('step by step, or in a task the user approved, Enter also goes to the check; "ask every time" never does', async () => {
  for (const [autonomy, submit, approved, wantCheck] of [['step', 'task', false, true], ['task', 'task', false, true], ['task', 'always', true, false]]) {
    const seen = [];
    // refuse the Enter itself (a "yes" would press a real Enter key during the test)
    const review = async (q) => { seen.push(q.action); return !/Press Enter/.test(q.action); };
    const { c, asked } = make({ enabled: true, keyboard: 'allow', autonomy, submit, aiReview: true }, review);
    const ctx = task('rename this layer to Sky');
    ctx.task.lastTyped = 'Sky';
    if (approved) ctx.task.approved = true;
    await c.runTool('press_keys', { keys: 'enter' }, ctx);
    assert.strictEqual(seen.some((a) => /Press Enter to submit what was just typed: "Sky"/.test(a)), wantCheck, autonomy + '/' + submit);
    assert.strictEqual(asked(), 1, 'a refused Enter still asks the user');
  }
});

test('Enter blocked in Settings is never sent to the safety check', async () => {
  let calls = 0;
  const { c } = make({ enabled: true, keyboard: 'once', autonomy: 'task', submit: 'off', aiReview: true }, async () => { calls++; return true; });
  const ctx = task('search youtube for lofi');
  ctx.task.approved = true; // as if the user clicked "Allow this task"
  const r = await c.runTool('press_keys', { keys: 'enter' }, ctx);
  assert.match(r.text, /blocked/); // submit: off still wins, and nothing was pressed
  assert.strictEqual(calls, 0);
});

test('max steps per task defaults to 40 and is kept between 10 and 200', () => {
  assert.strictEqual(make({ enabled: true }).c.getPolicy().maxSteps, 40);
  assert.strictEqual(make({ enabled: true, maxSteps: 75 }).c.getPolicy().maxSteps, 75);
  assert.strictEqual(make({ enabled: true, maxSteps: 5000 }).c.getPolicy().maxSteps, 200);
  assert.strictEqual(make({ enabled: true, maxSteps: 1 }).c.getPolicy().maxSteps, 10);
  assert.strictEqual(make({ enabled: true, maxSteps: '99' }).c.getPolicy().maxSteps, 40);
});

// A screen whose cursor the test moves: pos.x/pos.y, or a function of how many times it was read.
function withCursor(policy, cursor) {
  const cfg = { control: policy };
  return createControl({
    dialog: { showMessageBox: async () => ({ response: 0 }) },
    screen: { getPrimaryDisplay: () => ({ size: { width: 1920, height: 1080 }, bounds: { x: 0, y: 0 }, scaleFactor: 1 }), dipToScreenPoint: (p) => p, getCursorScreenPoint: cursor },
    clipboard: { readText: () => '' }, getWin: () => null,
    loadIntegrations: () => cfg, saveIntegrations: () => {},
  });
}

test('the user moving the mouse pauses Bloop before its next action, and nothing is sent', async () => {
  const c = withCursor({ enabled: true, keyboard: 'allow', autonomy: 'step' }, () => ({ x: 300, y: 300 }));
  const t = { approved: false, denied: false, request: 'x', cursor: { x: 0, y: 0 } };
  const r = await c.runTool('press_keys', { keys: 'a' }, { task: t, model: 'm' });
  assert.match(r.text, /^Paused: the user moved the mouse/);
  assert.strictEqual(t.denied, false);
});

test('an Enter the user did not confirm waits, and moving the mouse cancels it', async () => {
  let reads = 0;
  const c = withCursor({ enabled: true, keyboard: 'once', autonomy: 'task', submit: 'task' }, () => (++reads > 3 ? { x: 50, y: 50 } : { x: 0, y: 0 }));
  const r = await c.runTool('press_keys', { keys: 'enter' }, { task: { approved: true, denied: false, request: 'x' }, model: 'm' });
  assert.match(r.text, /Cancelled by the user during the review countdown/);
});

test('a small jiggle of the mouse (a palm on the touchpad) does not pause Bloop', async () => {
  // keyboard is off, so the key is refused right after the pause check and nothing is ever pressed
  const c = withCursor({ enabled: true, keyboard: 'off', autonomy: 'step' }, () => ({ x: 10, y: 12 }));
  const t = { approved: false, denied: false, request: 'x', cursor: { x: 0, y: 0 } };
  const r = await c.runTool('press_keys', { keys: 'a' }, { task: t, model: 'm' });
  assert.match(r.text, /turned off keyboard control/);
});

test('element list from Windows UI Automation is parsed, and junk lines are skipped', () => {
  const { parseElements } = createControl({ screen: {}, loadIntegrations: () => ({}), saveIntegrations: () => {}, getWin: () => null })._test;
  const ui = parseElements('W\t0\t0\t800\t600\r\nE\tButton\tSave\t10\t20\t80\t30\nE\tEdit\t\t5\t5\t0\t10\ngarbage\nE\tHyperlink\t Docs \t1\t2\t3\t4\n');
  assert.deepStrictEqual(ui.win, { l: 0, t: 0, r: 800, b: 600, hwnd: '', covered: false, title: '' });
  const pinned = parseElements('W\t0\t0\t800\t600\t132456\t1\tNotes - Editor\nE\tButton\tSave\t10\t20\t80\t30');
  assert.deepStrictEqual([pinned.win.hwnd, pinned.win.covered, pinned.win.title], ['132456', true, 'Notes - Editor'], 'background mode: the window handle, whether it is covered, its title');
  assert.deepStrictEqual(ui.items.map((e) => [e.type, e.name]), [['Button', 'Save'], ['Hyperlink', 'Docs']]); // zero width dropped
  assert.strictEqual(parseElements('E\tButton\tx\t1\t1\t5\t5'), null, 'no window line, no list');
});

test('click_element with a number that is not in the latest screenshot asks for a new one', async () => {
  const { c, asked } = make({ enabled: true, mouse: 'allow', autonomy: 'step' });
  const r = await c.runTool('click_element', { n: 3 }, {});
  assert.match(r.text, /no element 3 in the latest screenshot/);
  assert.strictEqual(asked(), 0);
});

test('background mode is on by default and can be turned off', () => {
  const { sanitize } = createControl({ screen: {}, loadIntegrations: () => ({}), saveIntegrations: () => {}, getWin: () => null })._test;
  assert.strictEqual(sanitize({}).background, true);
  assert.strictEqual(sanitize({ background: false }).background, false);
  assert.strictEqual(sanitize({ background: 'yes' }).background, true, 'junk keeps the default');
});

test('safety check provider: a provider id is kept, anything else is dropped; old model-only settings still load', () => {
  const { sanitize } = createControl({ screen: {}, loadIntegrations: () => ({}), saveIntegrations: () => {}, getWin: () => null })._test;
  assert.deepStrictEqual([sanitize({ reviewProvider: 'groq', reviewModel: 'llama-3.1-8b-instant' }).reviewProvider, sanitize({ reviewProvider: 'groq', reviewModel: 'llama-3.1-8b-instant' }).reviewModel], ['groq', 'llama-3.1-8b-instant']);
  assert.strictEqual(sanitize({ reviewProvider: 'http://evil' }).reviewProvider, '');
  assert.strictEqual(sanitize({ reviewModel: 'accounts/fireworks/models/gpt-oss-120b' }).reviewModel, 'accounts/fireworks/models/gpt-oss-120b');
  assert.deepStrictEqual([sanitize({ reviewModel: 'gemma4:e2b' }).reviewProvider, sanitize({ reviewModel: 'gemma4:e2b' }).reviewModel], ['', 'gemma4:e2b']);
});

// Computer control with a fake screen stream: grabs records what was asked for, `changed` is what the stream reports.
function looking(policy = {}) {
  const grabs = [], st = { changed: null };
  const d = { id: 1, size: { width: 1920, height: 1080 }, bounds: { x: 0, y: 0, width: 1920, height: 1080 }, scaleFactor: 1 };
  const c = createControl({
    dialog: { showMessageBox: async () => ({ response: 0 }) }, clipboard: {}, getWin: () => null,
    screen: { getPrimaryDisplay: () => d, getAllDisplays: () => [d], getCursorScreenPoint: () => ({ x: 5, y: 5 }), getDisplayNearestPoint: () => d, dipToScreenPoint: (p) => p },
    modelCaps: async () => ({ vision: true }),
    grabFrame: async (id, o) => { grabs.push(o); return o.check ? { changed: st.changed } : { b64: 'PIC', changed: st.changed, marked: false }; },
    loadIntegrations: () => ({ control: { enabled: true, screen: 'allow', mouse: 'always', autonomy: 'step', ...policy } }), saveIntegrations: () => {},
  });
  return { c, grabs, st };
}

test('x and y: Gemma, Gemini and Qwen 3 use a 0-1000 grid, other models picture pixels', async () => {
  const { c } = looking();
  assert.deepStrictEqual(['@cf/google/gemma-4-26b-a4b-it', 'gemini-3-flash', 'qwen/qwen3.8-27b', 'gpt-5', 'claude-haiku-5-5', 'qwen2.5vl'].map(c._test.usesGrid), [true, true, true, false, false, false]);
  const grid = await c.runTool('screen_capture', {}, { model: 'gemma4:e2b' });
  assert.match(grid.text, /run from 0 to 1000/);
  // y 868 on the grid is a real place; as pixels it is below a 1024x576 picture
  assert.doesNotMatch((await c.runTool('mouse_click', { x: 293, y: 868 }, { model: 'gemma4:e2b' })).text, /outside the screen/);
  const px = await c.runTool('screen_capture', {}, { model: 'gpt-5' });
  assert.match(px.text, /It is 1024x576 pixels/);
  assert.match((await c.runTool('mouse_click', { x: 293, y: 868 }, { model: 'gpt-5' })).text, /outside the screen/);
});

test('zoom: shows that part of the last picture, sharper, and x/y then count inside it', async () => {
  const { c, grabs } = looking();
  await c.runTool('screen_capture', {}, { model: 'gpt-5' });
  const r = await c.runTool('screen_capture', { x: 512, y: 288, width: 256, height: 144 }, { model: 'gpt-5' });
  assert.match(r.text, /zoomed into the part/);
  const z = grabs[grabs.length - 1];
  assert.deepStrictEqual(z.region, { x: 512, y: 288, w: 256, h: 144 });
  assert.ok(z.pw > 480 && z.pw <= 960, 'larger than on the real screen, at most twice');
  // a zoom inside the zoom is measured on the zoomed picture
  await c.runTool('screen_capture', { x: 0, y: 0, width: z.pw / 2, height: z.ph / 2 }, { model: 'gpt-5' });
  assert.deepStrictEqual(grabs[grabs.length - 1].region, { x: 512, y: 288, w: 128, h: 72 });
});

test('nothing changed: a note instead of a picture, but only while the AI still has the last one', async () => {
  const { c, st } = looking();
  const ctx = { model: 'gpt-5', settle: true, hasPicture: true };
  assert.ok((await c.runTool('screen_capture', {}, ctx)).image, 'the first look is always a picture');
  st.changed = 0;
  const same = await c.runTool('screen_capture', {}, ctx);
  assert.ok(same.same && !same.image);
  assert.match(same.text, /Nothing on the screen changed/);
  assert.ok((await c.runTool('screen_capture', {}, { ...ctx, hasPicture: false })).image);
  st.changed = 0.1;
  assert.ok((await c.runTool('screen_capture', {}, ctx)).image);
});

test('steps sent together: a click is skipped once the screen changed a lot; wait can watch for a change', async () => {
  const { c, st } = looking({ mouse: 'allow' });
  await c.runTool('screen_capture', {}, { model: 'gpt-5' });
  st.changed = 0.6;
  assert.match((await c.runTool('mouse_click', { x: 5, y: 5 }, { model: 'gpt-5', afterStep: true })).text, /^Skipped: the screen changed a lot/);
  assert.match((await c.runTool('wait', { seconds: 5, until_change: true }, { model: 'gpt-5' })).text, /The screen changed after/);
  st.changed = 0;
  assert.match((await c.runTool('wait', { seconds: 1, until_change: true }, { model: 'gpt-5' })).text, /did not change/);
});

test('background typing: Enter in the text goes as a key press in order, the same way as the letters (Wordle: "crane" + Enter)', () => {
  const { PS_BG } = looking().c._test;
  const chars = PS_BG.slice(PS_BG.indexOf('public static void Chars('), PS_BG.indexOf('public static bool Front('));
  assert.match(chars, /ch == \(char\)10 \? \(char\)13 : ch/);
  assert.match(chars, /char\.IsLetterOrDigit\(c\) \|\| c == \(char\)13/);
  assert.doesNotMatch(chars, /PostMessage/, 'posted and sent messages do not keep their order');
});

test('an on-screen keyboard is not offered as buttons, and a board of tiles is read as text', () => {
  const { splitKeyboard, boardText, PS_ELEMENTS } = looking().c._test;
  const btn = (name) => ({ type: 'Button', name });
  const keys = [...'qwertyuiopasdfghjkl'].map((c) => btn(c === 'e' ? 'e absent' : c === 'i' ? 'i present in another position' : 'add ' + c));
  const r = splitKeyboard([btn('Settings'), ...keys, btn('enter')]);
  assert.deepEqual(r.items.map((e) => e.name), ['Settings', 'enter']);
  assert.match(r.keyboard, /type_text enters a whole word/);
  assert.match(r.keyboard, /e absent, i present in another position/);
  const few = [btn('A'), btn('B'), btn('x'), btn('Save a copy')]; // a few letter buttons are ordinary buttons
  assert.deepEqual(splitKeyboard(few), { items: few, keyboard: '' });

  const tile = (row, col, name) => ({ type: 'Image', name, l: 100 + col * 60, t: 200 + row * 60, w: 56, h: 56 });
  const pics = [{ type: 'Image', name: 'Logo', l: 0, t: 0, w: 300, h: 90 }];
  for (let row = 0; row < 3; row++) for (let col = 4; col >= 0; col--) pics.push(tile(row, col, (col + 1) + ', ' + (row ? 'empty' : 'CRANE'[col] + ', absent')));
  const text = boardText(pics);
  assert.match(text, /row 1: 1, C, absent; 2, R, absent; 3, A, absent; 4, N, absent; 5, E, absent\nrow 2: empty\nrow 3: empty$/);
  assert.ok(!text.includes('Logo'));
  assert.equal(boardText(pics.slice(0, 6)), '', 'a few pictures are not a board');
  assert.ok(PS_ELEMENTS.includes('$C::Image'));
});

test('Stop ends a wait at once', async () => {
  const { c } = looking();
  const t = Date.now();
  setTimeout(() => c.panic(), 100);
  assert.match((await c.runTool('wait', { seconds: 5 }, { model: 'gpt-5' })).text, /^Stopped by the user/);
  assert.ok(Date.now() - t < 1000);
});
