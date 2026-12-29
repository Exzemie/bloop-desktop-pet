'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const { match } = require('../instant.js');

const m = (t, o = {}) => match(t, { platform: 'win32', ...o });

test('scrolls: direction, counts, pages', () => {
  assert.deepEqual(m('scroll down').args, { amount: 9 });
  assert.deepEqual(m('Scroll up 2').args, { amount: -6 });
  assert.deepEqual(m('scroll down a bit').args, { amount: 3 });
  assert.deepEqual(m('page up').args, { amount: -15 });
  assert.deepEqual(m('hey bloop, scroll down a lot please.').args, { amount: 15 });
});

test('again / a little more repeat the last scroll only within 15 s', () => {
  const last = { at: 1000, amount: -9 };
  assert.deepEqual(m('again', { lastScroll: last, now: 5000 }).args, { amount: -9 });
  assert.deepEqual(m('a little more', { lastScroll: last, now: 5000 }).args, { amount: -5 });
  assert.equal(m('again', { lastScroll: last, now: 20000 }), null);
  assert.equal(m('again'), null);
});

test('shortcuts follow the platform; Mac-less ones go to the model on Mac', () => {
  assert.equal(m('next tab').args.keys, 'ctrl+tab');
  assert.equal(m('go back').args.keys, 'alt+left');
  assert.equal(m('reload the page').args.keys, 'f5');
  assert.equal(m('undo').args.keys, 'ctrl+z');
  assert.equal(match('undo', { platform: 'darwin' }).args.keys, 'cmd+z');
  assert.equal(match('go back', { platform: 'darwin' }), null);
  assert.equal(m('press Ctrl + T').args.keys, 'ctrl+t');
});

test('type: plain text runs, task-like text goes to the model unless quoted', () => {
  assert.deepEqual(m('type hello world').args, { text: 'hello world' });
  assert.equal(m('type a reply to Anna'), null);
  assert.deepEqual(m('type "see you at 5, ok"').args, { text: 'see you at 5, ok' });
});

test('anything longer is a task for the model', () => {
  for (const t of ['scroll down and click Save', 'go back to the inbox', 'open Safari', 'forward', 'what is on screen', ''])
    assert.equal(m(t), null, t);
});
