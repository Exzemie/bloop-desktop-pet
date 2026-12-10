'use strict';
// Talks to a tiny fake MCP server (a real child process speaking JSON-RPC over stdio).
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const createMcp = require('../mcp.js');

const FAKE_SERVER = `
const rl = require('readline').createInterface({ input: process.stdin });
const send = (o) => process.stdout.write(JSON.stringify(o) + '\\n');
rl.on('line', (line) => {
  const m = JSON.parse(line);
  if (m.method === 'initialize') send({ jsonrpc: '2.0', id: m.id, result: { protocolVersion: m.params.protocolVersion, capabilities: { tools: {} }, serverInfo: { name: 'fake', version: '1' } } });
  else if (m.method === 'tools/list' && !m.params.cursor) send({ jsonrpc: '2.0', id: m.id, result: { tools: [{ name: 'echo', description: 'Echo text back', inputSchema: { type: 'object', properties: { text: { type: 'string' } } }, annotations: { readOnlyHint: true } }], nextCursor: 'p2' } });
  else if (m.method === 'tools/list') send({ jsonrpc: '2.0', id: m.id, result: { tools: [{ name: 'send email', description: 'Send an email', inputSchema: { type: 'object', properties: {} } }] } });
  else if (m.method === 'tools/call' && m.params.name === 'echo') send({ jsonrpc: '2.0', id: m.id, result: { content: [{ type: 'text', text: 'echo: ' + m.params.arguments.text }] } });
  else if (m.method === 'tools/call') send({ jsonrpc: '2.0', id: m.id, result: { content: [{ type: 'text', text: 'no mailbox' }], isError: true } });
});
`;

function setup(servers) {
  const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'bloop-mcp-'));
  fs.writeFileSync(path.join(dir, 'fake-server.js'), FAKE_SERVER);
  const file = path.join(dir, 'mcp.json');
  if (servers) fs.writeFileSync(file, JSON.stringify({ mcpServers: servers(dir) }));
  return createMcp({ file, clientVersion: 'test' });
}

test('MCP: starts a server, lists its tools (all pages), calls them, and stops', async () => {
  const mcp = setup((dir) => ({ 'My Mail': { command: process.execPath, args: [path.join(dir, 'fake-server.js')] }, off: { command: 'nope', disabled: true } }));
  try {
    const st = await mcp.start();
    assert.deepEqual(st, [{ name: 'My_Mail', tools: 2, error: null }]);
    assert.deepEqual(mcp.tools().map((t) => t.function.name), ['mcp_My_Mail_echo', 'mcp_My_Mail_send_email']);
    assert.match(mcp.tools()[0].function.description, /^\[MCP server "My_Mail"\] Echo/);
    assert.equal(mcp.find('mcp_My_Mail_echo').tool.readOnly, true);
    assert.equal(mcp.find('mcp_My_Mail_send_email').tool.readOnly, false);
    assert.deepEqual(await mcp.call('mcp_My_Mail_echo', { text: 'hi' }), { text: 'echo: hi', isError: false });
    assert.deepEqual(await mcp.call('mcp_My_Mail_send_email', {}), { text: 'no mailbox', isError: true });
    assert.match((await mcp.call('mcp_nope_x', {})).text, /not available/);
    assert.deepEqual(mcp.serverNames(), ['My_Mail']);
  } finally { mcp.stopAll(); }
  assert.deepEqual(mcp.tools(), []);
});

test('MCP: a server that cannot start, and a broken config, are reported instead of crashing', async () => {
  const bad = setup(() => ({ broken: { command: path.join(os.tmpdir(), 'no-such-program-' + Date.now() + '.exe') } }));
  const st = await bad.start();
  assert.equal(st[0].name, 'broken');
  assert.ok(st[0].error, 'has an error');
  assert.deepEqual(bad.tools(), []);
  bad.stopAll();

  const none = setup(null);
  assert.deepEqual(await none.start(), []);
  fs.writeFileSync(none.file, '{ not json');
  assert.match((await none.start())[0].error, /not valid JSON/);
  fs.rmSync(none.file);
  assert.match(fs.readFileSync(none.ensureConfig(), 'utf8'), /"disabled": true/);
});
