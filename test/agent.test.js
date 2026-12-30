'use strict';
// Drives the chat loop (agent.js) with a scripted fake AI: no Electron, no network.
const test = require('node:test');
const assert = require('node:assert/strict');
const createAgent = require('../agent.js');

const tool = (name) => ({ type: 'function', function: { name, description: name, parameters: { type: 'object', properties: {} } } });
const TOOLS = ['search_web', 'open_website', 'create_note', 'get_local_time', 'memory', 'skill', 'search_chats', 'schedule_task', 'mouse_click'].map(tool);
const say = (text) => () => [{ message: { content: text } }, { done: true }];
const call = (name, args = {}) => () => [{ message: { content: '', tool_calls: [{ function: { name, arguments: args } }] } }, { done: true }];

function setup(script, { cloud = true, toolDelay = 0, mcp, runTool, policy = { enabled: false }, controlExtra = {} } = {}) {
  const seen = []; // what the AI was sent each round
  const ran = []; // tools that ran: [name, args, extra]
  class ProviderError extends Error {}
  const providers = {
    CATALOG: [{ id: 'fake' }], ProviderError, active: () => 'fake', isCloud: () => cloud, checkLimit: () => null, load: () => ({ cloudVision: false }),
    caps: async () => ({ tools: true, vision: false, thinking: false, known: true }),
    async *stream(req) {
      if (req.signal && req.signal.aborted) throw new Error('aborted'); // like a real provider's fetch
      seen.push(JSON.parse(JSON.stringify({ model: req.model, messages: req.messages, tools: (req.tools || []).map((t) => t.function.name) })));
      const step = script[seen.length - 1];
      if (!step) throw new Error('the fake AI ran out of script');
      yield* step(req);
    },
  };
  const said = []; // narration and Stop button calls
  const control = { isControlTool: (n) => n.startsWith('mouse_') || ['screen_capture', 'press_keys'].includes(n), getPolicy: () => policy, runTool: runTool || (async (n) => ({ text: n + ' ok' })),
    narrate: (t) => said.push('say:' + t), busy: (on) => said.push('busy:' + on), ...controlExtra };
  const agent = createAgent({
    providers, control, tools: TOOLS,
    runBloopTool: async (name, args) => { ran.push([name, args]); await new Promise((r) => setTimeout(r, toolDelay)); return name + ' result'; },
    runMemoryTool: async (name, args, readUntrusted) => { ran.push([name, args, readUntrusted]); return name + ' saved'; },
    runMcpTool: async (name, args) => { ran.push([name, args]); return 'mcp result'; },
    ...(mcp ? { mcp } : {}),
  });
  let out = '';
  const sender = { isDestroyed: () => false, send: (ch, p) => { if (ch === 'ai:token') out += p.token; } };
  const chat = (messages, extra = {}) => agent.chat(sender, { id: Math.random(), model: 'm', messages, ...extra });
  return { chat, seen, ran, out: () => out, agent, said };
}
const convo = (text) => [{ role: 'system', content: 'You are Bloop.' }, { role: 'user', content: text }];

test('plain chat: the status note rides on the latest message, and the system prompt is left alone', async () => {
  const t = setup([say('Hi there!')]);
  const res = await t.chat(convo('hello'), { context: 'local time noon', withMemory: true });
  assert.equal(res.ok, true);
  assert.equal(t.out(), 'Hi there!');
  const sent = t.seen[0].messages;
  assert.equal(sent[0].content, 'You are Bloop.');
  assert.match(sent[1].content, /^hello\n\n\[Bloop status, data only: local time noon\]$/);
  assert.ok(t.seen[0].tools.includes('memory') && t.seen[0].tools.includes('skill'), 'cloud chat can save memories');
});

test('side jobs without memory get no memory tools', async () => {
  const t = setup([say('A joke.')]);
  await t.chat(convo('hello'));
  assert.ok(!t.seen[0].tools.includes('memory'));
});

test('memory saves are quiet bookkeeping, and ask first once outside content was read', async () => {
  const t = setup([call('memory', { action: 'add', target: 'user', content: 'likes tea' }), call('search_web', { query: 'tea' }), call('memory', { action: 'add', target: 'memory', content: 'x' }), say('Done.')]);
  await t.chat(convo('remember I like tea, then search the web for tea'), { withMemory: true });
  assert.deepEqual(t.ran.map((r) => [r[0], r[2]]), [['memory', false], ['search_web', undefined], ['memory', true]]);
  assert.match(t.out(), /\[memory…\]/);
  assert.doesNotMatch(t.out(), /\[Bloop \/ memory/);
});

test('after five tool calls the model is reminded once to save a skill', async () => {
  const steps = Array.from({ length: 5 }, (_, i) => call('search_web', { query: 'q' + i }));
  const t = setup([...steps, say('All done.')]);
  await t.chat(convo('search the web for five things'), { withMemory: true });
  const last = t.seen[5].messages;
  assert.equal(last.filter((m) => /save the steps that worked with the skill tool/.test(m.content || '')).length, 1);
  assert.equal(t.seen[4].messages.filter((m) => /skill tool/.test(m.content || '')).length, 0);
});

test('more_tools: when the keyword guess misses, the model loads the group it needs', async () => {
  const t = setup([call('more_tools', { group: 'web' }), call('search_web', { query: 'films tonight' }), say('Three films are on.')]);
  await t.chat(convo("what's on at the cinema?"), { withMemory: true });
  assert.ok(!t.seen[0].tools.includes('search_web') && t.seen[0].tools.includes('more_tools'));
  assert.ok(t.seen[1].tools.includes('search_web') && t.seen[1].tools.includes('open_website'));
  assert.deepEqual(t.ran.map((r) => r[0]), ['search_web']);
  assert.match(t.out(), /\[more_tools…\]/);
});

test('noTools sends no tools at all (side jobs such as summaries)', async () => {
  const t = setup([say('summary')]);
  await t.chat(convo('search the web and remember everything'), { noTools: true });
  assert.deepEqual(t.seen[0].tools, []);
});

test('tool picking: schedule words bring the schedule tool, plain local chat sends none', () => {
  const { agent } = setup([]);
  const names = (text, cloud) => agent.selectTools(text, false, false, cloud).map((t) => t.function.name);
  assert.ok(names('every weekday at 8:00 tell me the weather', false).includes('schedule_task'));
  assert.deepEqual(names('tell me a story about a cat', false), []);
  assert.ok(names('i love jazz', false).includes('memory'));
  assert.ok(names('we talked about my trip yesterday', false).includes('search_chats'));
});

test('a tool waiting on the user (a confirmation) does not trip the "model stopped responding" timer', async () => {
  const before = process.env.BLOOP_STALL_MS;
  process.env.BLOOP_STALL_MS = '50';
  try {
    const t = setup([call('search_web', { query: 'slow' }), say('Done.')], { toolDelay: 200 });
    const res = await t.chat(convo('search the web for slow things'));
    assert.equal(res.ok, true, res.error);
    assert.match(t.out(), /Done\.$/);
  } finally { if (before == null) delete process.env.BLOOP_STALL_MS; else process.env.BLOOP_STALL_MS = before; }
});

test('MCP tools come only when their server is named (or loaded), and run through runMcpTool', async () => {
  const mcp = { tools: () => [tool('mcp_github_list_issues')], serverNames: () => ['github'] };
  const t = setup([call('mcp_github_list_issues', { repo: 'x' }), say('Two open issues.')], { mcp });
  assert.ok(!t.agent.selectTools('tell me a joke', false, false, true).some((x) => x.function.name.startsWith('mcp_')));
  assert.ok(t.agent.selectTools('any new GitHub issues?', false, false, false).some((x) => x.function.name === 'mcp_github_list_issues'));
  await t.chat(convo('any new GitHub issues?'), { withMemory: true });
  assert.deepEqual(t.ran, [['mcp_github_list_issues', { repo: 'x' }]]);
  const u = setup([call('more_tools', { group: 'mcp' }), say('ok')], { mcp });
  await u.chat(convo('search the web for issues'), { withMemory: true });
  assert.ok(u.seen[1].tools.includes('mcp_github_list_issues'));
});

// Stuck check: stop only when Bloop really is going round in circles, not when it repeats on purpose.
const STUCK = /keep repeating the same action/;
const screens = (...frames) => { let i = 0; return async (n, args) => n === 'screen_capture' ? { text: 'Screenshot attached.', image: frames[Math.min(i++, frames.length - 1)] } : { text: n + ' ok' }; };
test('stuck check: looking at the screen again and again is not a loop', async () => {
  const t = setup([call('screen_capture'), call('mouse_click', { x: 5, y: 5 }), call('screen_capture'), call('screen_capture'), say('Done.')], { runTool: screens('a', 'b', 'c'), cloud: false });
  await t.chat(convo('click the button'));
  assert.doesNotMatch(t.out(), STUCK);
  assert.match(t.out(), /Done\./);
});
test('stuck check: pressing the same key a few times in a row is on purpose', async () => {
  const keys = Array.from({ length: 4 }, () => call('press_keys', { keys: 'backspace' }));
  const t = setup([...keys, say('Cleared.')]);
  await t.chat(convo('clear the word'));
  assert.doesNotMatch(t.out(), STUCK);
});
test('stuck check: the same click on a screen that keeps changing is progress', async () => {
  const round = (i) => [call('mouse_click', { x: 9, y: 9 }), call('screen_capture')];
  const t = setup([call('screen_capture'), ...round(), ...round(), ...round(), say('Paged through.')], { runTool: screens('p1', 'p2', 'p3', 'p4'), cloud: false });
  await t.chat(convo('click next three times'));
  assert.doesNotMatch(t.out(), STUCK);
});
test('stuck check: the same click on an unchanged screen three times stops', async () => {
  const round = () => [call('mouse_click', { x: 9, y: 9 }), call('screen_capture')];
  const t = setup([call('screen_capture'), ...round(), ...round(), ...round(), say('never')], { runTool: screens('same'), cloud: false });
  await t.chat(convo('click the button'));
  assert.match(t.out(), STUCK);
});
test('stuck check: the same failing action three times stops', async () => {
  const fail = async () => ({ text: 'Error: That point is outside the screen.' });
  const t = setup([call('mouse_click', { x: 2000, y: 9 }), call('mouse_click', { x: 2000, y: 9 }), call('mouse_click', { x: 2000, y: 9 }), say('never')], { runTool: fail });
  await t.chat(convo('click the button'));
  assert.match(t.out(), STUCK);
});

test('task mode stops after the user\'s max steps', async () => {
  const steps = Array.from({ length: 12 }, (_, i) => call('mouse_click', { x: i, y: i }));
  const t = setup(steps, { policy: { enabled: true, autonomy: 'task', maxSteps: 10 } });
  await t.chat(convo('click around'));
  assert.match(t.out(), /I stopped after 10 steps/);
});

test('a short follow-up gives the safety check the requests before it; a full request stands alone', async () => {
  const seen = [];
  const runTool = async (n, args, ctx) => { seen.push(ctx.task.request); return { text: n + ' ok' }; };
  const history = (...texts) => [{ role: 'system', content: 'You are Bloop.' }, ...texts.flatMap((t, i) => (i ? [{ role: 'assistant', content: 'ok' }] : []).concat({ role: 'user', content: t }))];
  let t = setup([call('mouse_click', { x: 1, y: 1 }), say('Done.')], { runTool });
  await t.chat(history('Complete the wordle, it\'s on my screen', 'again', 'another one'));
  assert.equal(seen.pop(), 'Earlier requests, oldest first: "Complete the wordle, it\'s on my screen", "again"\nNow: another one');
  t = setup([call('mouse_click', { x: 1, y: 1 }), say('Done.')], { runTool });
  await t.chat(history('Complete the wordle, it\'s on my screen', 'Now open my downloads folder and sort the files by date, newest first please'));
  assert.equal(seen.pop(), 'Now open my downloads folder and sort the files by date, newest first please');
});

test('live view: after the model has looked once, each action gets a fresh screenshot without asking', async () => {
  const t = setup([call('mouse_click', { x: 1, y: 1 }), call('screen_capture'), call('mouse_click', { x: 5, y: 5 }), say('Done.')], { runTool: screens('a', 'b'), cloud: false });
  await t.chat(convo('click the button'));
  const shots = (i) => t.seen[i].messages.filter((m) => m.images);
  assert.equal(shots(1).length, 0, 'no automatic look before the model has looked itself');
  assert.match(shots(3)[0].content, /taken automatically/);
  assert.deepEqual(shots(3)[0].images, ['b']);
});

test('live view: typing and simple keys get no automatic screenshot, Enter does', async () => {
  const t = setup([call('screen_capture'), call('press_keys', { keys: 'backspace' }), call('press_keys', { keys: 'enter' }), say('Done.')], { runTool: screens('a', 'b'), cloud: false });
  await t.chat(convo('delete a letter and submit'));
  const shots = (i) => t.seen[i].messages.filter((m) => m.images);
  assert.deepEqual(shots(2)[0].images, ['a'], 'after backspace the model still has only its own look');
  assert.match(shots(3)[0].content, /taken automatically/);
});

// Steering: a message typed while Bloop works joins the running request.
test('steering: a message sent during a task reaches the next round, and the safety check sees it', async () => {
  let t, seenTask;
  const step1 = () => { assert.equal(t.agent.steer(7, 'use the blue one'), true); return [{ message: { content: 'Clicking the button. Then I check.', tool_calls: [{ function: { name: 'mouse_click', arguments: { x: 1, y: 1 } } }] } }, { done: true }]; };
  t = setup([step1, say('Done.')], { cloud: false, runTool: async (n, a, ctx) => { seenTask = ctx.task; return { text: n + ' ok' }; } });
  await t.chat(convo('click the button'), { id: 7 });
  assert.ok(t.seen[1].messages.some((m) => m.role === 'user' && /use the blue one/.test(m.content)));
  assert.match(seenTask.request, /Then the user added: "use the blue one"/);
  assert.deepEqual(t.said, ['say:Clicking the button.', 'busy:true', 'busy:false']);
  assert.equal(t.agent.steer(7, 'too late'), false, 'a finished request takes no more messages');
});
test('steering: a message sent while the final answer is written keeps the request going', async () => {
  let t;
  const step1 = () => { t.agent.steer(8, 'and make it blue'); return [{ message: { content: 'All done.' } }, { done: true }]; };
  t = setup([step1, say('Made it blue too.')], { cloud: false });
  await t.chat(convo('paint it'), { id: 8 });
  assert.match(t.out(), /All done\.\n\nMade it blue too\./);
  assert.ok(t.seen[1].messages.some((m) => /and make it blue/.test(m.content)));
  assert.deepEqual(t.said, [], 'no computer control, so no Stop button');
});

test('live view: the automatic screenshot carries its notes (where the click landed, whether anything changed)', async () => {
  const runTool = async (n) => (n === 'screen_capture' ? { text: 'Screenshot attached. The small red ring shows where your last click landed.', image: 'img' } : { text: n + ' ok' });
  const t = setup([call('screen_capture'), call('mouse_click', { x: 5, y: 5 }), say('Done.')], { runTool, cloud: false });
  await t.chat(convo('click it'));
  const auto = t.seen[2].messages.find((m) => m.images);
  assert.match(auto.content, /taken automatically.*red ring shows where your last click landed/s);
});

test('cloud screenshots off: the list of what can be clicked is withheld too, since it is screen content', async () => {
  const runTool = async (n) => (n === 'screen_capture' ? { text: 'This model cannot see images, so here is what can be clicked: 1 button "Pay Alice"', elements: '1 button "Pay Alice"' } : { text: n + ' ok' });
  const t = setup([call('screen_capture'), say('ok')], { runTool, cloud: true }); // the fake provider has cloudVision off
  await t.chat(convo('what is on my screen'));
  const toolMsg = t.seen[1].messages.find((m) => m.role === 'tool');
  assert.match(toolMsg.content, /Screenshot NOT sent/);
  assert.doesNotMatch(JSON.stringify(t.seen[1].messages), /Pay Alice/);
});

test('instant commands run with no model call; anything else still goes to the model', async () => {
  const instant = require('../instant.js');
  const hits = [];
  const controlExtra = { instantMatch: (x) => instant.match(x, { platform: 'win32' }), runInstant: async (h) => { hits.push(h); return h.label + '.'; } };
  const t = setup([say('Sure.')], { policy: { enabled: true }, controlExtra });
  const res = await t.chat(convo('please scroll down'));
  assert.equal(res.ok, true);
  assert.equal(t.seen.length, 0, 'the model was never called');
  assert.equal(hits[0].tool, 'mouse_scroll');
  assert.equal(t.out(), 'Scrolled down.');
  assert.deepEqual(t.said, ['busy:true', 'busy:false']);
  await t.chat(convo('scroll down and click Save'));
  assert.equal(t.seen.length, 1, 'a task goes to the model');
  const off = setup([say('ok')], { policy: { enabled: false }, controlExtra });
  await off.chat(convo('scroll down'));
  assert.equal(off.seen.length, 1, 'with computer control off nothing runs instantly');
});

test('a model thinking in circles is stopped and asked again with thinking off; a looping reply is cut off', async () => {
  const flags = [];
  const circle = async function* (req) {
    flags.push(req.noReasoning);
    for (let i = 0; i < 40; i++) yield { message: { thinking: 'Wait, let me count the letters in the word again carefully. ' } };
    yield { message: { content: 'never reached' }, done: true };
  };
  const answer = async function* (req) { flags.push(req.noReasoning); yield { message: { content: 'The answer is 3.' }, done: true }; };
  const t = setup([circle, answer]);
  const res = await t.chat(convo('how many r in strawberry'));
  assert.equal(res.ok, true);
  assert.equal(t.out(), 'The answer is 3.');
  assert.deepEqual(flags, [false, true], 'the retry asks for no thinking');

  const parrot = async function* () { for (let i = 0; i < 40; i++) yield { message: { content: 'I will click the button now. ' } }; yield { done: true }; };
  const t2 = setup([parrot]);
  await t2.chat(convo('click it'));
  assert.match(t2.out(), /kept repeating itself, so I stopped it/);
  assert.ok(t2.out().length < 1200, 'stopped early instead of running on');
});

test('only the newest look at the screen is sent again, list included, and an unchanged screen adds just a note', async () => {
  let n = 0;
  const runTool = async (name) => {
    if (name !== 'screen_capture') return { text: 'Clicked.' };
    n++;
    return n === 3 ? { text: 'Nothing on the screen changed.', same: true } : { text: 'Screenshot attached.\nWhat can be clicked:\n1 button "Look' + n + '"', image: 'IMG' + n, elements: 'x' };
  };
  const t = setup([call('screen_capture'), call('mouse_click', { x: 1, y: 1 }), call('mouse_click', { x: 2, y: 2 }), say('Done.')], { cloud: false, runTool, policy: { enabled: true, autonomy: 'task' } });
  const res = await t.chat(convo('click the button for me'));
  assert.equal(res.ok, true);
  assert.equal(t.seen.length, 4);
  const sent = t.seen.map((r) => JSON.stringify(r.messages));
  assert.ok(sent[1].includes('IMG1') && sent[1].includes('Look1'));
  assert.ok(sent[2].includes('IMG2') && sent[2].includes('Look2') && !sent[2].includes('IMG1') && !sent[2].includes('Look1'), 'the older look is gone, picture and list');
  assert.ok(sent[3].includes('IMG2') && sent[3].includes('Look2') && sent[3].includes('Nothing on the screen changed'), 'unchanged: the last picture stays, with a note');
});

test('a computer task gets the control tools, not every tool; the rest load with more_tools', () => {
  const { agent } = setup([]);
  const names = agent.selectTools('play my workout playlist', true, true, true).map((t) => t.function.name);
  assert.ok(['mouse_click', 'open_website', 'more_tools', 'memory'].every((n) => names.includes(n)));
  assert.ok(!names.includes('create_note') && !names.includes('schedule_task'));
  assert.ok(agent.selectTools('open spotify and save a note about it for me', true, true, true).some((t) => t.function.name === 'create_note'), 'a group the request names comes along');
});

test('computer task: long thinking is cut off for that step, with its notes kept, and the next step may think again', async () => {
  const flags = [];
  const long = (what) => async function* (req) {
    flags.push(req.noReasoning);
    for (let i = 0; i < 900; i++) yield { message: { thinking: what + i + ' ' } };
    yield { message: { content: 'never reached' }, done: true };
  };
  const act = (x) => async function* (req) { flags.push(req.noReasoning); yield { message: { content: '', tool_calls: [{ function: { name: 'mouse_click', arguments: { x, y: 1 } } }] } }; yield { done: true }; };
  const done = async function* (req) { flags.push(req.noReasoning); yield { message: { content: 'All done.' }, done: true }; };
  const t = setup([long('alpha'), act(1), long('beta'), act(2), done], { runTool: async () => ({ text: 'Clicked.' }), policy: { enabled: true, autonomy: 'task' } });
  const res = await t.chat(convo('click the button for me'));
  assert.equal(res.ok, true);
  assert.deepEqual(flags, [false, true, false, true, false]);
  const sent = t.seen.map((r) => JSON.stringify(r.messages));
  assert.match(sent[1], /My notes so far: …[^"]*alpha\d+/);
  assert.match(sent[1], /Take the next action now/);
  assert.ok(sent[3].includes('beta') && !sent[3].includes('alpha'), 'only the newest notes stay');

  // a plain question may think as long as it likes
  const free = async function* () { for (let i = 0; i < 900; i++) yield { message: { thinking: 'gamma' + i + ' ' } }; yield { message: { content: '42' }, done: true }; };
  const q = setup([free]);
  await q.chat(convo('what is six times seven'));
  assert.equal(q.out(), '42');
  assert.equal(q.seen.length, 1);
});

test('"on screen" is a computer task, and a follow-up gets the kinds of tools just used instead of all of them', async () => {
  const { agent } = setup([]);
  const names = (text, recent) => agent.selectTools(text, recent, true, true).map((t) => t.function.name);
  for (const got of [names('do the wordle on screen', true), names('try again', new Set(['mouse_click', 'screen_capture']))]) {
    assert.ok(got.includes('mouse_click') && got.includes('memory') && got.includes('more_tools'));
    assert.ok(!got.includes('create_note') && !got.includes('schedule_task'));
  }
  assert.ok(names('now add milk to it', new Set(['create_note'])).includes('create_note'));

  // a look shows one line in the chat, because the chat is sent again with every later message
  const t = setup([call('screen_capture'), say('Done.')], { cloud: false, runTool: async () => ({ text: 'Screenshot attached.\nLong notes about the window', image: 'IMG' }), policy: { enabled: true, autonomy: 'task' } });
  await t.chat(convo('do the wordle on screen'));
  assert.ok(t.out().includes('↳ Screenshot attached.') && !t.out().includes('Long notes'));
});

test('clicks that lead nowhere: the AI is told, then Bloop stops; typing in between starts the count again', async () => {
  const clicksThen = (n) => Array.from({ length: n }, (_, i) => call('mouse_click', { x: 100 + i, y: 50 }));
  const notes = (t) => t.seen.map((r) => r.messages.filter((m) => /Bloop system note: .*(clicks changed nothing|clicks in a row)/.test(String(m.content))).length);
  const run = async (script, changes) => {
    let k = 0;
    const runTool = async (name) => (name !== 'screen_capture' ? { text: name === 'type_text' ? 'Typed.' : 'Clicked.' } : k++ && !changes ? { text: 'Nothing on the screen changed.', same: true } : { text: 'Screenshot attached.', image: 'IMG' + k });
    const t = setup([call('screen_capture'), ...script, say('All done.')], { cloud: false, runTool, policy: { enabled: true, autonomy: 'task', maxSteps: 60 } });
    await t.chat(convo('click the button for me'));
    return t;
  };
  const dead = await run(clicksThen(12), false);
  assert.match(dead.out(), /several times and nothing changed, so I stopped/);
  assert.equal(dead.seen.length, 7, 'one look and six clicks');
  assert.equal(notes(dead)[4], 1, 'told after the third');
  assert.match(dead.out(), /Clicked at x=100, y=50\./);

  const busy = await run(clicksThen(40), true);
  assert.match(busy.out(), /30 times in a row without finishing, so I stopped/);
  assert.equal(notes(busy)[10], 0);
  assert.equal(notes(busy)[11], 1, 'told after the tenth');

  const fine = await run([...clicksThen(8), call('type_text', { text: 'crane' }), ...clicksThen(8)], true);
  assert.match(fine.out(), /All done\./);
  assert.ok(notes(fine).every((n) => n === 0));
});
