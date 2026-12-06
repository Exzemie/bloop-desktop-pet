'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const createAgentWatch = require('../agentwatch.js');
const { classify, lastState } = createAgentWatch;

const asst = (block, stop) => ({ type: 'assistant', message: { role: 'assistant', stop_reason: stop, content: [block] } });
const user = (content) => ({ type: 'user', message: { role: 'user', content } });

test('classify: what each kind of entry means', () => {
  assert.equal(classify(user('fix the bug')), 'thinking');
  assert.equal(classify(user([{ type: 'tool_result', content: 'ok' }])), 'thinking');
  assert.equal(classify(asst({ type: 'thinking', thinking: '' }, 'tool_use')), 'thinking');
  assert.equal(classify(asst({ type: 'tool_use', name: 'Bash', input: {} }, 'tool_use')), 'tool');
  assert.equal(classify(asst({ type: 'text', text: 'Let me look.' }, 'tool_use')), 'writing');
  assert.equal(classify(asst({ type: 'text', text: 'All done.' }, 'end_turn')), 'done');
  assert.equal(classify(user([{ type: 'text', text: '[Request interrupted by user]' }])), 'idle');
  assert.equal(classify(user('<local-command-stdout>Set model</local-command-stdout>')), 'idle');
});

test('classify: bookkeeping entries say nothing', () => {
  for (const type of ['pr-link', 'last-prompt', 'custom-title', 'mode', 'file-history-snapshot']) assert.equal(classify({ type }), null);
  assert.equal(classify(null), null);
});

test('lastState reads only the tail and ignores trailing bookkeeping and a half-written line', () => {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'bloop-aw-'));
  const f = path.join(dir, 's.jsonl');
  const big = user([{ type: 'tool_result', content: 'x'.repeat(400000) }]); // a huge line before the end
  fs.writeFileSync(f, [big, asst({ type: 'tool_use', name: 'Read', input: {} }, 'tool_use'), { type: 'pr-link' }].map((e) => JSON.stringify(e)).join('\n') + '\n{"type":"assistant","mess');
  assert.equal(lastState(f, fs.statSync(f).size), 'tool');
});

test('the watcher reports states as a session moves, announces done once, then goes idle', async () => {
  const root = fs.mkdtempSync(path.join(os.tmpdir(), 'bloop-aw-root-'));
  fs.mkdirSync(path.join(root, 'proj'));
  const f = path.join(root, 'proj', 'a.jsonl');
  const add = (e) => fs.appendFileSync(f, JSON.stringify(e) + '\n');
  add(asst({ type: 'text', text: 'earlier turn' }, 'end_turn')); // an old finished turn must not announce anything
  const seen = [];
  const w = createAgentWatch({ root, send: (s) => seen.push(s) });
  w.start();
  assert.deepEqual(seen, []);
  const step = async (e) => { add(e); await new Promise((r) => setTimeout(r, 1700)); };
  await step(user('go'));
  await step(asst({ type: 'tool_use', name: 'Bash', input: {} }, 'tool_use'));
  await step(user([{ type: 'tool_result', content: 'ok' }]));
  await step(asst({ type: 'text', text: 'Finished.' }, 'end_turn'));
  w.stop();
  assert.deepEqual(seen, ['thinking', 'tool', 'thinking', 'done']);
});
