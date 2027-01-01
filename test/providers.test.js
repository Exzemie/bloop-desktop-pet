'use strict';
// providers.js against small fake servers on 127.0.0.1: no real keys, no network, no cost.
const test = require('node:test');
const assert = require('node:assert/strict');
const os = require('node:os');
const fs = require('node:fs');
const path = require('node:path');
const createProviders = require('../providers.js');

const TOOLS = [{ type: 'function', function: { name: 'get_local_time', description: 'Get the time.', parameters: { type: 'object', properties: {} } } }];

function makeProviders() {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'bloop-prov-'));
  const app = { getPath: () => dir };
  // a stand-in for the OS keychain: reversible, but not plain text
  const safeStorage = { isAsyncEncryptionAvailable: async () => true, encryptStringAsync: async (s) => Buffer.from([...s].reverse().join('')), decryptStringAsync: async (b) => ({ result: [...b.toString()].reverse().join(''), shouldReEncrypt: false }) };
  const writeJsonAtomic = (f, d) => fs.writeFileSync(f, JSON.stringify(d));
  return { P: createProviders({ app, safeStorage, writeJsonAtomic }), dir };
}

const fakeServer = require('../scripts/fake-ai-server.js');

async function collect(gen) {
  const out = { text: '', thinking: '', calls: null, raw: null };
  for await (const o of gen) {
    if (o.message && o.message.content) out.text += o.message.content;
    if (o.message && o.message.thinking) out.thinking += o.message.thinking;
    if (o.message && o.message.tool_calls) out.calls = o.message;
    if (o.raw) out.raw = o.raw;
    if (o.message && o.message.tool_calls) break; // the chat loop stops reading here too
  }
  return out;
}

test('keys are stored encrypted and never returned', () => {
  const { P, dir } = makeProviders();
  P.setConfig({ provider: 'openai' });
  return P.setKey('openai', 'bad').then(() => {
    const file = fs.readFileSync(path.join(dir, 'ai-config.json'), 'utf8');
    assert.ok(!file.includes('"bad"'));
    const pub = JSON.stringify(P.publicConfig());
    assert.ok(!/"data"/.test(pub));
  });
});

test('OpenAI-compatible: tool call streamed in pieces, then the answer; tool ids line up', async () => {
  const { srv, seen, url } = await fakeServer();
  try {
    const { P } = makeProviders();
    P.setConfig({ provider: 'custom', base: { custom: url + '/v1' } });
    const st = await P.status();
    assert.equal(st.running, true);
    assert.deepEqual(st.allModels, ['fake-large', 'fake-small']); // embeddings filtered out
    const conv = [{ role: 'system', content: 'sys' }, { role: 'user', content: 'time?' }];
    const first = await collect(P.stream({ model: 'fake-large', messages: conv, tools: TOOLS }));
    assert.equal(first.calls.tool_calls[0].function.name, 'get_local_time');
    assert.deepEqual(first.calls.tool_calls[0].function.arguments, {});
    conv.push({ role: 'assistant', content: '', tool_calls: first.calls.tool_calls }, { role: 'tool', tool_name: 'get_local_time', content: '12:00' });
    const second = await collect(P.stream({ model: 'fake-large', messages: conv, tools: TOOLS }));
    assert.equal(second.text, 'It is noon.');
    const sent = seen.filter((x) => x.url.endsWith('/chat/completions'))[1].body.messages;
    assert.equal(sent[2].tool_calls[0].id, 'call_abc');
    assert.equal(sent[3].tool_call_id, 'call_abc');
    assert.equal(P.usageToday().by.custom.req, 2);
  } finally { srv.close(); }
});

test('Anthropic: thinking + tool use, raw blocks replayed unchanged with the tool result', async () => {
  const { srv, seen, url } = await fakeServer();
  try {
    const { P } = makeProviders();
    P.setConfig({ provider: 'anthropic', base: { anthropic: url } });
    const k = await P.setKey('anthropic', 'test-key-0000');
    assert.equal(k.ok, true);
    const conv = [{ role: 'system', content: 'You are Bloop.' }, { role: 'user', content: 'time?' }];
    const first = await collect(P.stream({ model: 'claude-opus-5-5', messages: conv, tools: TOOLS, wantThink: true }));
    assert.equal(first.thinking, 'The user wants the time.');
    assert.equal(first.calls.tool_calls[0].id, 'toolu_1');
    conv.push({ role: 'assistant', content: '', tool_calls: first.calls.tool_calls, _raw: first.calls._raw }, { role: 'tool', tool_name: 'get_local_time', content: '12:00' });
    const second = await collect(P.stream({ model: 'claude-opus-5-5', messages: conv, tools: TOOLS }));
    assert.equal(second.text, 'It is noon.');
    const reqs = seen.filter((x) => x.url.endsWith('/v1/messages'));
    const b1 = reqs[0].body, b2 = reqs[1].body;
    // the SDK sends the key as a bearer token (older versions used x-api-key)
    assert.ok(reqs[0].headers['x-api-key'] === 'test-key-0000' || reqs[0].headers.authorization === 'Bearer test-key-0000');
    assert.match(String(reqs[0].headers['anthropic-beta']), /thinking-binding-controls-2026-08-01/);
    assert.match(String(reqs[0].headers['anthropic-beta']), /server-side-fallback-2026-07-01/);
    assert.equal(b1.system, 'You are Bloop.');
    assert.equal(b1.fallbacks, 'default');
    assert.equal(b1.thinking.type, 'adaptive');
    assert.equal(b1.thinking.display, 'summarized');
    assert.equal(b1.temperature, undefined);
    assert.equal(b1.tools[0].input_schema.type, 'object');
    assert.equal(b1.tools[0].eager_input_streaming, true);
    const asst = b2.messages[1];
    assert.equal(asst.role, 'assistant');
    assert.equal(asst.content[0].type, 'thinking');
    assert.equal(asst.content[0].signature, 'SIG123');
    assert.equal(b2.messages[2].content[0].type, 'tool_result');
    assert.equal(b2.messages[2].content[0].tool_use_id, 'toolu_1');
    // tool requests leave thinking to Claude; plain chat asks for low effort
    assert.equal(b1.output_config, undefined);
    await collect(P.stream({ model: 'claude-opus-5-5', messages: [{ role: 'user', content: 'hi' }], tools: null }));
    assert.equal(seen.filter((x) => x.url.endsWith('/v1/messages'))[2].body.output_config.effort, 'low');
    // cache reads are counted on their own, so /usage can show them
    assert.equal(P.usageToday().by.anthropic.cached, 90);
    assert.equal(P.usageToday().by.anthropic.in, 210);
  } finally { srv.close(); }
});

test('Anthropic: tries again when the server is busy, and says so when an answer breaks off', async () => {
  const http = require('node:http');
  let n = 0;
  const ev = (o) => 'data: ' + JSON.stringify(o) + '\n\n';
  const srv = http.createServer((req, res) => {
    n++;
    if (n === 1) { res.writeHead(529, { 'retry-after': '0' }); return res.end('{"type":"error","error":{"message":"Overloaded"}}'); }
    res.writeHead(200, { 'content-type': 'text/event-stream' });
    res.write(ev({ type: 'message_start', message: { usage: {} } }) + ev({ type: 'content_block_start', index: 0, content_block: { type: 'text', text: '' } }) + ev({ type: 'content_block_delta', index: 0, delta: { type: 'text_delta', text: 'hi' } }));
    res.end(n === 2 ? ev({ type: 'message_delta', delta: { stop_reason: 'end_turn' }, usage: { output_tokens: 1 } }) + ev({ type: 'message_stop' }) : '');
  });
  await new Promise((r) => srv.listen(0, '127.0.0.1', r));
  try {
    const { P } = makeProviders();
    P.setConfig({ provider: 'anthropic', base: { anthropic: 'http://127.0.0.1:' + srv.address().port } });
    P.load().keys.anthropic = { data: Buffer.from('k').toString('base64') };
    const ask = () => collect(P.stream({ model: 'claude-opus-5-5', messages: [{ role: 'user', content: 'x' }], tools: null }));
    const a = await ask();
    assert.equal(a.text, 'hi');
    assert.deepEqual(a.raw, [{ type: 'text', text: 'hi' }]);
    await assert.rejects(ask(), /broke off/);
    assert.equal(n, 3);
  } finally { srv.close(); }
});

test('a rejected key is not kept, and the error says what to do', async () => {
  const { srv, url } = await fakeServer();
  try {
    const { P } = makeProviders();
    P.setConfig({ base: { openai: url + '/v1' } });
    const r = await P.setKey('openai', 'bad');
    assert.equal(r.ok, false);
    assert.match(r.error, /rejected the API key/);
    assert.equal(P.publicConfig().providers.find((p) => p.id === 'openai').hasKey, false);
  } finally { srv.close(); }
});

test('daily cloud limit stops requests', () => {
  const { P } = makeProviders();
  P.setConfig({ dailyLimit: 2 });
  assert.equal(P.checkLimit('openai'), null);
  P.record('openai', 0, 0, 2);
  assert.match(P.checkLimit('openai'), /today's cloud limit/);
  assert.equal(P.checkLimit('ollama'), null); // local brains are never limited
});

test('translation: missing tool results are filled in, conversation starts with the user', () => {
  const { P } = makeProviders();
  const conv = [
    { role: 'system', content: 's' },
    { role: 'assistant', content: 'hello from history' },
    { role: 'user', content: 'go', images: ['/9j/AAAA'] },
    { role: 'assistant', content: '', tool_calls: [{ function: { name: 'a', arguments: {} } }, { function: { name: 'b', arguments: '{"x":1}' } }] },
    { role: 'tool', tool_name: 'a', content: 'ok' },
    { role: 'user', content: 'next' },
  ];
  const A = P.toAnthropic(conv);
  assert.equal(A.messages[0].role, 'user');
  assert.equal(A.messages[0].content[0].source.media_type, 'image/jpeg');
  const results = A.messages[2].content.filter((b) => b.type === 'tool_result');
  assert.equal(results.length, 2);
  assert.deepEqual(A.messages[1].content[1].input, { x: 1 });
  const O = P.toOpenAI(conv);
  assert.equal(O.filter((m) => m.role === 'tool').length, 2);
  assert.equal(O[2].content[1].image_url.url.slice(0, 23), 'data:image/jpeg;base64,');
});

test('catalog: unique ids, https addresses for cloud providers, and the newer fast providers are offered', () => {
  const { CATALOG } = require('../providers.js');
  const ids = CATALOG.map((p) => p.id);
  assert.strictEqual(new Set(ids).size, ids.length);
  for (const p of CATALOG.filter((x) => !x.local && x.id !== 'custom' && !x.needsAccount)) {
    assert.match(p.base, /^https:\/\/[^/]+\.[a-z]+(\/|$)/, p.id);
    assert.match(p.keyUrl, /^https:\/\//, p.id);
    assert.ok(/^[a-z]{1,20}$/.test(p.id), p.id + ' fits the safety check setting');
  }
  for (const id of ['groq', 'cerebras', 'fireworks', 'nvidia', 'huggingface', 'sambanova']) assert.ok(ids.includes(id), id);
  assert.strictEqual(CATALOG.find((p) => p.id === 'fireworks').base, 'https://api.fireworks.ai/inference/v1');
});

test('Cloudflare: models come from the account\'s search endpoint, text models only, and tool support is read from the catalog', async () => {
  const http = require('node:http');
  const acct = '0123456789abcdef0123456789abcdef';
  const seen = [];
  const srv = http.createServer((req, res) => {
    seen.push({ url: req.url, auth: req.headers.authorization });
    const page = new URL(req.url, 'http://x').searchParams.get('page');
    const result = page === '1' ? [
      { name: '@cf/meta/llama-3.3-70b-instruct-fp8-fast', task: { name: 'Text Generation' }, properties: [{ property_id: 'function_calling', value: 'true' }] },
      { name: '@cf/meta/llama-3.1-8b-instruct', task: { name: 'Text Generation' }, properties: [{ property_id: 'context_window', value: '8000' }] },
      { name: '@cf/google/gemma-4-26b-a4b-it', task: { name: 'Text Generation' }, properties: [{ property_id: 'function_calling', value: 'true' }, { property_id: 'reasoning', value: 'true' }, { property_id: 'vision', value: 'true' }] },
      { name: '@cf/acme/flags-off', task: { name: 'Text Generation' }, properties: [{ property_id: 'vision', value: 'false' }, { property_id: 'reasoning', value: 'false' }] },
      { name: 'not-a-model-id', task: { name: 'Text Generation' } },
    ] : [];
    res.setHeader('Content-Type', 'application/json');
    res.end(JSON.stringify({ success: true, errors: [], messages: [], result }));
  });
  await new Promise((r) => srv.listen(0, '127.0.0.1', r));
  try {
    const { P } = makeProviders();
    P.setConfig({ provider: 'cloudflare' });
    assert.strictEqual((await P.status()).needsKey, true, 'no token yet');
    const early = await P.setKey('cloudflare', 'cfut_test');
    assert.ok(early.ok && early.unchecked && /Account ID/.test(early.warning), 'a token saved before the account ID is kept, with a hint');
    assert.strictEqual((await P.status()).needsBase, true, 'no account ID yet');
    P.setConfig({ base: { cloudflare: 'http://127.0.0.1:' + srv.address().port + '/client/v4/accounts/' + acct + '/ai/v1' } });
    const r = await P.setKey('cloudflare', 'cfut_test');
    assert.strictEqual(r.ok, true);
    assert.strictEqual(r.models, 4);
    const m = await P.listModels('cloudflare');
    assert.deepStrictEqual(m.ids, ['@cf/meta/llama-3.3-70b-instruct-fp8-fast', '@cf/meta/llama-3.1-8b-instruct', '@cf/google/gemma-4-26b-a4b-it', '@cf/acme/flags-off']);
    assert.match(seen[0].url, new RegExp('^/client/v4/accounts/' + acct + '/ai/models/search\\?task=Text%20Generation&per_page=100&page=1$'));
    assert.strictEqual(seen[0].auth, 'Bearer cfut_test');
    assert.strictEqual((await P.caps('@cf/meta/llama-3.3-70b-instruct-fp8-fast', 'cloudflare')).tools, true);
    assert.strictEqual((await P.caps('@cf/meta/llama-3.1-8b-instruct', 'cloudflare')).tools, false);
    const g = await P.caps('@cf/google/gemma-4-26b-a4b-it', 'cloudflare');
    assert.deepStrictEqual([g.tools, g.vision, g.thinking], [true, true, true], 'reasoning and vision come from the catalog');
    const off = await P.caps('@cf/acme/flags-off', 'cloudflare');
    assert.deepStrictEqual([off.vision, off.thinking], [false, false], 'a flag set to false is not read as true');
  } finally { srv.close(); }
});

test('reasoning effort: sent to reasoning models only (Max becomes high), and dropped when a provider refuses it', async () => {
  const { srv, seen, url } = await fakeServer();
  try {
    const { P } = makeProviders();
    P.setConfig({ provider: 'custom', base: { custom: url + '/v1' }, effort: 'max' });
    const conv = [{ role: 'user', content: 'hi' }];
    await collect(P.stream({ model: 'qwen3-fake', messages: conv }));
    await collect(P.stream({ model: 'fake-large', messages: conv }));
    const bodies = seen.filter((x) => x.url.endsWith('/chat/completions')).map((x) => x.body);
    assert.equal(bodies[0].reasoning_effort, 'high');
    assert.equal(bodies[1].reasoning_effort, undefined, 'a model that does not reason gets nothing');
  } finally { srv.close(); }
  // a provider that rejects the field: Bloop asks again without it
  const http = require('node:http');
  const got = [];
  const strict = http.createServer((req, res) => {
    let s = ''; req.on('data', (d) => { s += d; }); req.on('end', () => {
      const b = JSON.parse(s || '{}'); got.push(b);
      if ('reasoning_effort' in b) { res.statusCode = 400; res.end(JSON.stringify({ error: { message: 'Unrecognized request argument supplied: reasoning_effort' } })); return; }
      res.setHeader('Content-Type', 'text/event-stream');
      res.end('data: {"choices":[{"delta":{"content":"ok"}}]}\n\ndata: [DONE]\n\n');
    });
  });
  await new Promise((r) => strict.listen(0, '127.0.0.1', r));
  try {
    const { P } = makeProviders();
    P.setConfig({ provider: 'custom', base: { custom: 'http://127.0.0.1:' + strict.address().port + '/v1' }, effort: 'low' });
    const out = await collect(P.stream({ model: 'gpt-oss-20b', messages: [{ role: 'user', content: 'hi' }] }));
    assert.equal(out.text, 'ok');
    assert.deepEqual(got.map((b) => b.reasoning_effort), ['low', undefined]);
  } finally { strict.close(); }
});

test('reasoning Off: "none" for OpenAI-style APIs, low for gpt-oss, thinking switched off on Cloudflare', async () => {
  const { srv, seen, url } = await fakeServer();
  try {
    const { P } = makeProviders();
    P.setConfig({ provider: 'custom', base: { custom: url + '/v1' }, effort: 'off' });
    const conv = [{ role: 'user', content: 'hi' }];
    await collect(P.stream({ model: 'qwen3-fake', messages: conv }));
    await collect(P.stream({ model: 'gpt-oss-20b', messages: conv }));
    const bodies = seen.filter((x) => x.url.endsWith('/chat/completions')).map((x) => x.body);
    assert.equal(bodies[0].reasoning_effort, 'none');
    assert.equal(bodies[1].reasoning_effort, 'low');
    P.setConfig({ provider: 'cloudflare', base: { cloudflare: url + '/client/v4/accounts/0123456789abcdef0123456789abcdef/ai/v1' } });
    await P.setKey('cloudflare', 'cfut_test');
    await collect(P.stream({ model: '@cf/qwen/qwen3-fake', messages: conv }));
    const cf = seen.filter((x) => x.url.endsWith('/chat/completions')).pop().body;
    assert.deepEqual(cf.chat_template_kwargs, { enable_thinking: false });
    assert.equal(cf.reasoning_effort, undefined);
  } finally { srv.close(); }
});

test('usage: a running total repeated in every chunk is counted once, also when the reply is cut off; Cloudflare gets a session label', async () => {
  const http = require('node:http');
  const labels = [];
  const srv = http.createServer((req, res) => {
    labels.push(req.headers['x-session-affinity']);
    req.resume();
    res.setHeader('Content-Type', 'text/event-stream');
    for (let i = 1; i <= 4; i++) res.write('data: ' + JSON.stringify({ choices: [{ delta: { content: 'x' } }], usage: { prompt_tokens: 1000, completion_tokens: i, prompt_tokens_details: { cached_tokens: 600 } } }) + '\n\n');
    res.end('data: [DONE]\n\n');
  });
  await new Promise((r) => srv.listen(0, '127.0.0.1', r));
  const at = 'http://127.0.0.1:' + srv.address().port;
  try {
    const { P } = makeProviders();
    P.setConfig({ provider: 'custom', base: { custom: at + '/v1' } });
    const conv = [{ role: 'user', content: 'hi' }];
    await collect(P.stream({ model: 'm', messages: conv }));
    let u = P.usageToday().by.custom;
    assert.deepEqual([u.req, u.in, u.out, u.cached], [1, 1000, 4, 600]);
    for await (const o of P.stream({ model: 'm', messages: conv })) if (o.message) break;
    u = P.usageToday().by.custom;
    assert.deepEqual([u.req, u.in], [2, 2000]);
    assert.equal(labels.filter(Boolean).length, 0, 'only Cloudflare gets the label');
    P.setConfig({ provider: 'cloudflare', base: { cloudflare: at + '/client/v4/accounts/0123456789abcdef0123456789abcdef/ai/v1' } });
    await P.setKey('cloudflare', 'cfut_test');
    labels.length = 0;
    await collect(P.stream({ model: '@cf/x/y', messages: conv }));
    await collect(P.stream({ model: '@cf/x/y', messages: conv }));
    const own = labels.slice(-2);
    assert.match(own[0], /^[0-9a-f-]{36}$/);
    assert.equal(own[0], own[1]);
  } finally { srv.close(); }
});
