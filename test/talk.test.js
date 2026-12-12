'use strict';
const test = require('node:test');
const assert = require('node:assert/strict');
const createTalk = require('../talk.js');

test('talk helper lines become events', () => {
  const { parse } = createTalk({ onEvent: () => {} });
  assert.deepEqual(parse('READY'), { type: 'ready' });
  assert.deepEqual(parse('DOWN'), { type: 'down' });
  assert.deepEqual(parse('UP'), { type: 'up' });
  assert.deepEqual(parse('ERROR:could not watch the keyboard'), { type: 'error', text: 'Hold-to-talk: could not watch the keyboard' });
  assert.equal(parse('something else'), null);
});
