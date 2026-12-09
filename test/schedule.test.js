'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const createSchedule = require('../schedule.js');
const { nextAt } = createSchedule;

const fresh = () => createSchedule(path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'bloop-sched-')), 'schedule.json'));
const fri = new Date(2026, 11, 11, 9, 0); // Friday 11 Dec 2026, 09:00

test('nextAt: later today, else tomorrow; weekdays skip the weekend; bad times are refused', () => {
  assert.equal(nextAt('17:30', 'daily', fri), new Date(2026, 11, 11, 17, 30).getTime());
  assert.equal(nextAt('8:00', 'daily', fri), new Date(2026, 11, 12, 8, 0).getTime());
  assert.equal(nextAt('8:00', 'weekdays', fri), new Date(2026, 11, 14, 8, 0).getTime()); // Monday
  for (const bad of ['25:00', '8pm', '', null]) assert.equal(nextAt(bad, 'daily', fri), null);
});

test('one-off and repeating tasks run once when due, repeats move to their next time', () => {
  const s = fresh();
  const once = s.make({ prompt: 'stretch reminder', in_minutes: 30 }, fri);
  const daily = s.make({ prompt: 'tell me the weather', time: '09:15', repeat: 'daily' }, fri);
  assert.ok(once.task && daily.task);
  s.insert(once.task); s.insert(daily.task);
  assert.deepEqual(s.due(fri), []);
  assert.deepEqual(s.due(new Date(2026, 11, 11, 9, 20)), ['tell me the weather']);
  assert.deepEqual(s.due(new Date(2026, 11, 11, 9, 31)), ['stretch reminder']);
  assert.deepEqual(s.list().map((t) => s.describe(t)), ['every day at 09:15: tell me the weather']);
  // asleep for three days: it runs once, then is back on schedule
  assert.deepEqual(s.due(new Date(2026, 11, 15, 10, 0)), ['tell me the weather']);
  assert.equal(s.list()[0].at, new Date(2026, 11, 16, 9, 15).getTime());
  assert.equal(s.remove(1).prompt, 'tell me the weather');
  assert.equal(s.remove(1), null);
});

test('make refuses empty prompts and missing times', () => {
  const s = fresh();
  assert.match(s.make({ time: '08:00' }).error, /prompt is empty/);
  assert.match(s.make({ prompt: 'x', repeat: 'daily' }).error, /HH:MM/);
  assert.match(s.make({ prompt: 'x' }).error, /HH:MM/);
});
