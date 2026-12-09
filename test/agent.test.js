'use strict';
// Drives the chat loop (agent.js) with a scripted fake AI: no Electron, no network.
const test = require('node:test');
const assert = require('node:assert/strict');
const createAgent = require('../agent.js');

const tool = (name) => ({ type: 'function', function: { name, description: name, parameters: { type: 'object', properties: {} } } });
const TOOLS = ['search_web', 'open_website', 'create_note', 'get_local_time', 'memory', 'skill', 'search_chats', 'schedule_task', 'mouse_click'].map(tool);
const say = (text) => () => [{ message: { content: text } }, { done: true }];
const call = (name, args = {}) => () => [{ message: { content: '', tool_calls: [{ function: { name, arguments: args } }] } }, { done: true }];

function setup(script, { cloud = true } = {}) {
  const seen = []; // what the AI was sent each round
  const ran = []; // tools that ran: [name, args, extra]
  class ProviderError extends Error {}
  const providers = {
    CATALOG: [{ id: 'fake' }], ProviderError, active: () => 'fake', isCloud: () => cloud, checkLimit: () => null, load: () => ({ cloudVision: false }),
    caps: async () => ({ tools: true, vision: false, thinking: false, known: true }),
    async *stream(req) {
      seen.push(JSON.parse(JSON.stringify({ model: req.model, messages: req.messages, tools: (req.tools || []).map((t) => t.function.name) })));
      const step = script[seen.length - 1];
      if (!step) throw new Error('the fake AI ran out of script');
      yield* step(req);
    },
  };
  const control = { isControlTool: (n) => n.startsWith('mouse_'), getPolicy: () => ({ enabled: false }), runTool: async (n) => ({ text: n + ' ok' }) };
  const agent = createAgent({
    providers, control, tools: TOOLS,
    runBloopTool: async (name, args) => { ran.push([name, args]); return name + ' result'; },
    runMemoryTool: async (name, args, readUntrusted) => { ran.push([name, args, readUntrusted]); return name + ' saved'; },
  });
  let out = '';
  const sender = { isDestroyed: () => false, send: (ch, p) => { if (ch === 'ai:token') out += p.token; } };
  const chat = (messages, extra = {}) => agent.chat(sender, { id: Math.random(), model: 'm', messages, ...extra });
  return { chat, seen, ran, out: () => out, agent };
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
