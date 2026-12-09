'use strict';
/**
 * MCP (Model Context Protocol) client: lets Bloop use tools from MCP servers the user installs, such as a calendar,
 * GitHub or home automation. Servers are listed in mcp.json in the app's data folder, in the same format Claude
 * Desktop uses:
 *   { "mcpServers": { "github": { "command": "npx", "args": ["-y", "@modelcontextprotocol/server-github"], "env": {} } } }
 * Each server runs as a child process and speaks JSON-RPC over stdin/stdout, one message per line.
 * Their tools reach the AI as mcp_<server>_<tool>. What they return is untrusted data.
 */
const fs = require('fs');
const path = require('path');
const { spawn } = require('child_process');

const PROTOCOL = '2025-06-18';
const INIT_MS = 30000;
const CALL_MS = 120000;
const EXAMPLE = { mcpServers: { example: { command: 'npx', args: ['-y', '@modelcontextprotocol/server-everything'], env: {}, disabled: true } } };

const safeName = (s) => String(s || '').replace(/[^A-Za-z0-9_-]+/g, '_').replace(/^_+|_+$/g, '');

// One running server.
function connect(name, cfg, { clientVersion = '0' } = {}) {
  const win = process.platform === 'win32';
  const args = (Array.isArray(cfg.args) ? cfg.args : []).map(String);
  // npx, uvx and friends are .cmd files on Windows, which only start through the shell; quote args with spaces
  const viaShell = win && !/\.exe$/i.test(String(cfg.command));
  const child = spawn(String(cfg.command), viaShell ? args.map((a) => (/[\s"]/.test(a) ? '"' + a.replace(/"/g, '\\"') + '"' : a)) : args, {
    env: { ...process.env, ...(cfg.env && typeof cfg.env === 'object' ? cfg.env : {}) },
    cwd: cfg.cwd || undefined, stdio: ['pipe', 'pipe', 'pipe'], windowsHide: true, shell: viaShell,
  });
  const pending = new Map();
  let seq = 0, buf = '', stderr = '', closed = null;
  const fail = (why) => { closed = closed || why; for (const p of pending.values()) p.reject(new Error(closed)); pending.clear(); };
  child.on('error', (e) => fail('could not start: ' + e.message));
  child.on('exit', (code) => fail('stopped (exit code ' + code + ')' + (stderr.trim() ? ': ' + stderr.trim().split('\n').pop().slice(0, 200) : '')));
  child.stderr.on('data', (d) => { stderr = (stderr + d).slice(-2000); });
  child.stdout.on('data', (d) => {
    buf += d;
    let nl;
    while ((nl = buf.indexOf('\n')) >= 0) {
      const line = buf.slice(0, nl).trim();
      buf = buf.slice(nl + 1);
      if (!line) continue;
      let msg; try { msg = JSON.parse(line); } catch { continue; }
      if (msg.id != null && pending.has(msg.id) && !msg.method) {
        const p = pending.get(msg.id); pending.delete(msg.id);
        if (msg.error) p.reject(new Error(String(msg.error.message || 'error ' + msg.error.code))); else p.resolve(msg.result || {});
      } else if (msg.id != null && msg.method) {
        // the server asks us something (sampling, roots…): Bloop offers none of that
        send({ jsonrpc: '2.0', id: msg.id, ...(msg.method === 'ping' ? { result: {} } : { error: { code: -32601, message: 'Bloop does not support ' + msg.method } }) });
      }
    }
  });
  function send(obj) { if (!closed) child.stdin.write(JSON.stringify(obj) + '\n'); }
  function request(method, params, ms) {
    if (closed) return Promise.reject(new Error(closed));
    const id = ++seq;
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => { pending.delete(id); reject(new Error(method + ' timed out')); }, ms);
      pending.set(id, { resolve: (v) => { clearTimeout(timer); resolve(v); }, reject: (e) => { clearTimeout(timer); reject(e); } });
      send({ jsonrpc: '2.0', id, method, params });
    });
  }
  async function start() {
    await request('initialize', { protocolVersion: PROTOCOL, capabilities: {}, clientInfo: { name: 'bloop', version: clientVersion } }, INIT_MS);
    send({ jsonrpc: '2.0', method: 'notifications/initialized' });
    const tools = [];
    let cursor;
    do {
      const r = await request('tools/list', cursor ? { cursor } : {}, INIT_MS);
      tools.push(...(Array.isArray(r.tools) ? r.tools : []));
      cursor = r.nextCursor;
    } while (cursor && tools.length < 500);
    return tools;
  }
  async function call(tool, args) {
    const r = await request('tools/call', { name: tool, arguments: args && typeof args === 'object' ? args : {} }, CALL_MS);
    const parts = (Array.isArray(r.content) ? r.content : []).map((c) =>
      c.type === 'text' ? String(c.text) : c.type === 'resource' && c.resource && c.resource.text ? String(c.resource.text) : '[' + c.type + ' content not shown]');
    if (!parts.length && r.structuredContent) parts.push(JSON.stringify(r.structuredContent));
    return { text: parts.join('\n') || '(no output)', isError: !!r.isError };
  }
  const stop = () => { closed = closed || 'stopped'; try { child.kill(); } catch { /* gone */ } };
  return { name, start, call, stop, get closed() { return closed; } };
}

module.exports = function createMcp({ file, clientVersion }) {
  let servers = []; // { name, conn, tools: [{ name, def, readOnly }], error }

  function readConfig() {
    let j; try { j = JSON.parse(fs.readFileSync(file, 'utf8')); } catch (e) { return { error: e.code === 'ENOENT' ? null : 'mcp.json is not valid JSON: ' + e.message, servers: {} }; }
    return { servers: (j && typeof j.mcpServers === 'object' && j.mcpServers) || {} };
  }

  async function start() {
    stopAll();
    const { servers: cfg, error } = readConfig();
    if (error) { servers = [{ name: 'mcp.json', error, tools: [] }]; return status(); }
    servers = Object.entries(cfg).filter(([, c]) => c && c.command && !c.disabled).slice(0, 20).map(([name]) => ({ name: safeName(name), tools: [], error: 'starting…' }));
    await Promise.all(Object.entries(cfg).filter(([, c]) => c && c.command && !c.disabled).slice(0, 20).map(async ([raw, c]) => {
      const s = servers.find((x) => x.name === safeName(raw));
      try {
        s.conn = connect(s.name, c, { clientVersion });
        const tools = await s.conn.start();
        s.tools = tools.filter((t) => t && t.name).map((t) => ({
          name: t.name,
          readOnly: !!(t.annotations && t.annotations.readOnlyHint),
          def: { type: 'function', function: {
            name: ('mcp_' + s.name + '_' + safeName(t.name)).slice(0, 64),
            description: ('[MCP server "' + s.name + '"] ' + String(t.description || t.title || t.name)).replace(/\s+/g, ' ').slice(0, 400),
            parameters: t.inputSchema && typeof t.inputSchema === 'object' ? t.inputSchema : { type: 'object', properties: {} },
          } },
        }));
        s.error = null;
      } catch (e) { s.error = String(e.message || e); if (s.conn) s.conn.stop(); }
    }));
    return status();
  }
  function stopAll() { for (const s of servers) if (s.conn) s.conn.stop(); servers = []; }
  const live = () => servers.filter((s) => s.conn && !s.conn.closed && !s.error);
  const tools = () => live().flatMap((s) => s.tools.map((t) => t.def));
  const serverNames = () => live().map((s) => s.name);
  function find(fullName) {
    for (const s of live()) for (const t of s.tools) if (t.def.function.name === fullName) return { server: s, tool: t };
    return null;
  }
  async function call(fullName, args) {
    const hit = find(fullName);
    if (!hit) return { text: 'Error: that MCP tool is not available (its server may have stopped; /mcp reload restarts them).', isError: true };
    return hit.server.conn.call(hit.tool.name, args);
  }
  function status() {
    return servers.map((s) => ({ name: s.name, tools: s.tools.length, error: s.error || (s.conn && s.conn.closed) || null }));
  }
  function ensureConfig() {
    if (!fs.existsSync(file)) { fs.mkdirSync(path.dirname(file), { recursive: true }); fs.writeFileSync(file, JSON.stringify(EXAMPLE, null, 2) + '\n'); }
    return file;
  }
  return { start, stopAll, tools, serverNames, find, call, status, ensureConfig, file };
};
module.exports.connect = connect;
