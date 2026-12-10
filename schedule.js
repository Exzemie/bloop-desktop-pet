'use strict';
/**
 * Scheduled tasks: something Bloop does by itself at a set time, once or repeating ("every weekday at 8:00, tell me
 * the weather"). At that time the prompt runs as if the user had typed it; every action still asks as usual.
 * Stored as a small JSON list next to Bloop's memory.
 */
const fs = require('fs');
const path = require('path');

const MAX = 20;
const REPEATS = ['once', 'daily', 'weekdays'];

// The next time HH:MM comes round after `now` (skipping weekends for "weekdays"), or null if `time` is not HH:MM.
function nextAt(time, repeat, now = new Date()) {
  const m = /^(\d{1,2}):(\d{2})$/.exec(String(time || '').trim());
  if (!m || +m[1] > 23 || +m[2] > 59) return null;
  const d = new Date(now);
  d.setHours(+m[1], +m[2], 0, 0);
  if (d <= now) d.setDate(d.getDate() + 1);
  if (repeat === 'weekdays') while (d.getDay() === 0 || d.getDay() === 6) d.setDate(d.getDate() + 1);
  return d.getTime();
}

function describe(t) {
  const when = t.repeat === 'once' ? new Date(t.at).toLocaleString([], { dateStyle: 'medium', timeStyle: 'short' })
    : (t.repeat === 'daily' ? 'every day' : 'every weekday') + ' at ' + t.time;
  return when + ': ' + t.prompt;
}

module.exports = function createSchedule(file) {
  const load = () => { try { const j = JSON.parse(fs.readFileSync(file, 'utf8')); return Array.isArray(j) ? j : []; } catch { return []; } };
  const store = (list) => {
    list.sort((a, b) => a.at - b.at);
    fs.mkdirSync(path.dirname(file), { recursive: true });
    fs.writeFileSync(file + '.tmp', JSON.stringify(list, null, 2), 'utf8');
    fs.renameSync(file + '.tmp', file);
  };

  // Check a request and build the task, without saving it (main.js asks the user first).
  function make(args, now = new Date()) {
    const a = args && typeof args === 'object' ? args : {};
    const prompt = String(a.prompt || '').replace(/\s+/g, ' ').trim().slice(0, 500);
    const repeat = REPEATS.includes(a.repeat) ? a.repeat : 'once';
    if (!prompt) return { error: 'Error: prompt is empty. Say what to do at that time, as the user would ask it.' };
    const mins = Number(a.in_minutes);
    const at = repeat === 'once' && mins > 0 ? now.getTime() + Math.round(mins) * 60000 : nextAt(a.time, repeat, now);
    if (!at) return { error: 'Error: give time as HH:MM (24-hour clock), or in_minutes for a one-off.' };
    if (load().length >= MAX) return { error: 'Error: there are already ' + MAX + ' scheduled tasks. Remove one first.' };
    return { task: { prompt, at, repeat, ...(repeat === 'once' ? {} : { time: String(a.time).trim() }) } };
  }
  function insert(task) { store([...load(), task]); }
  // Tasks whose time has come: returned once, then removed (one-offs) or moved to their next time (repeats).
  // A repeat missed while the computer slept runs once, not once per missed day.
  function due(now = new Date()) {
    const list = load();
    const ready = list.filter((t) => t.at <= now.getTime());
    if (!ready.length) return [];
    const rest = list.filter((t) => t.at > now.getTime());
    for (const t of ready) if (t.repeat !== 'once') { const at = nextAt(t.time, t.repeat, now); if (at) rest.push({ ...t, at }); }
    store(rest);
    return ready.map((t) => t.prompt);
  }
  function remove(n) {
    const list = load();
    const gone = list[n - 1];
    if (!gone) return null;
    list.splice(n - 1, 1);
    store(list);
    return gone;
  }
  return { make, insert, due, remove, list: load, describe };
};
module.exports.nextAt = nextAt;
