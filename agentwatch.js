'use strict';
/*
 * Lets Bloop follow Claude Code (the CLI, the desktop app's Code tab and the editor extensions) with no setup.
 * Claude Code appends every step of a session to a file under ~/.claude/projects/<project>/<session>.jsonl. Bloop
 * looks only at the newest entry of the most recently active files, to learn what kind of step it is:
 *   thinking  the model is working out its next move (a prompt or tool result just came in, or it is thinking)
 *   tool      it is running a tool (reading, editing, running a command...)
 *   writing   it is writing part of its reply
 *   done      it finished its turn
 * Nothing from the files is kept or sent anywhere: only that one word. Off unless you turn it on (/agent watch on).
 *
 * What it cannot see: "waiting for your approval" (the file just stops) and the Claude chat tab (not on disk).
 */
const fs = require('fs');
const os = require('os');
const path = require('path');

const TICK_MS = 1500;        // how often the live files are checked
const SCAN_MS = 20000;       // how often the folder is searched for new sessions
const RECENT_MS = 30 * 60000; // a session untouched for this long is not watched
const ACTIVE_MS = 5 * 60000; // a model turn can be silent a while (long thinking, long commands); after this, assume it stopped
const DONE_FRESH_MS = 30000; // only announce "done" for a turn that ended just now
const ACTIVE = new Set(['thinking', 'tool', 'writing']);

// The state a session entry puts the session in, or null for entries that say nothing (titles, links, snapshots).
function classify(entry) {
  if (!entry || (entry.type !== 'user' && entry.type !== 'assistant')) return null;
  const m = entry.message || {};
  const blocks = Array.isArray(m.content) ? m.content : [{ type: 'text', text: typeof m.content === 'string' ? m.content : '' }];
  const last = blocks[blocks.length - 1] || {};
  if (entry.type === 'user') {
    // an interrupted turn, or the output of a slash command like /model, is not a model turn starting
    return /^(\[Request interrupted|<local-command-stdout)/.test(String(last.text || '')) ? 'idle' : 'thinking';
  }
  if (last.type === 'tool_use') return 'tool';
  if (last.type === 'text') return m.stop_reason && m.stop_reason !== 'tool_use' ? 'done' : 'writing';
  return 'thinking';
}

// The last complete entry of a file that says something, reading only its tail (session files get huge).
function lastState(file, size) {
  const fd = fs.openSync(file, 'r');
  try {
    for (const chunk of [256 * 1024, 4 * 1024 * 1024]) {
      const len = Math.min(size, chunk);
      const buf = Buffer.alloc(len);
      fs.readSync(fd, buf, 0, len, size - len);
      const lines = buf.toString('utf8').split('\n');
      lines.pop();                          // text after the last newline is a line still being written
      if (len < size) lines.shift();        // the first line was cut off by where we started reading
      for (let i = lines.length - 1; i >= 0; i--) {
        let e;
        try { e = JSON.parse(lines[i]); } catch { continue; }
        const s = classify(e);
        if (s) return s;
      }
      if (len >= size) break;
    }
  } finally { fs.closeSync(fd); }
  return null;
}

module.exports = function createAgentWatch({ send, root = path.join(process.env.CLAUDE_CONFIG_DIR || path.join(os.homedir(), '.claude'), 'projects') }) {
  let timer = null;
  let scannedAt = 0;
  let seeded = false;
  let shown = 'idle';
  let files = new Map(); // path -> { mtime, size, state }

  function scan(now) {
    scannedAt = now;
    const keep = new Map();
    let dirs = [];
    try { dirs = fs.readdirSync(root, { withFileTypes: true }).filter((d) => d.isDirectory()); } catch { /* no Claude Code here */ }
    for (const d of dirs) {
      let names = [];
      try { names = fs.readdirSync(path.join(root, d.name)).filter((n) => n.endsWith('.jsonl')); } catch { continue; }
      for (const n of names) {
        const p = path.join(root, d.name, n);
        try { if (now - fs.statSync(p).mtimeMs < RECENT_MS) keep.set(p, files.get(p) || { mtime: 0, size: 0, state: null }); } catch { /* gone */ }
      }
    }
    files = keep;
  }

  function tick() {
    const now = Date.now();
    if (now - scannedAt > SCAN_MS) scan(now);
    let current = null;
    let done = false;
    for (const [p, f] of files) {
      let st;
      try { st = fs.statSync(p); } catch { files.delete(p); continue; }
      if (st.mtimeMs !== f.mtime || st.size !== f.size) {
        let s = null;
        try { s = lastState(p, st.size); } catch { /* being rewritten: look again next tick */ }
        if (seeded && s === 'done' && ACTIVE.has(f.state) && now - st.mtimeMs < DONE_FRESH_MS) done = true;
        if (s) f.state = s;
        f.mtime = st.mtimeMs; f.size = st.size;
      }
      if (ACTIVE.has(f.state) && now - f.mtime < ACTIVE_MS && (!current || f.mtime > current.mtime)) current = f;
    }
    seeded = true;
    if (done) { send('done'); shown = current ? 'done' : 'idle'; return; } // with another session still busy, say so again next tick
    const next = current ? current.state : 'idle';
    if (next !== shown) { shown = next; send(next); }
  }

  return {
    root,
    start() { if (!timer) { scannedAt = 0; seeded = false; timer = setInterval(tick, TICK_MS); tick(); } },
    stop() { if (timer) { clearInterval(timer); timer = null; if (shown !== 'idle') send('idle'); shown = 'idle'; files = new Map(); } },
    exists: () => fs.existsSync(root),
  };
};
module.exports.classify = classify;
module.exports.lastState = lastState;
