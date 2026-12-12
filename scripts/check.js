'use strict';
// `npm run check`: syntax-check every script, then draw every look in every style once.
// Works the same on Windows, macOS and Linux (CI runs it on each push).
const fs = require('fs');
const path = require('path');
const { execFileSync } = require('child_process');

const root = path.join(__dirname, '..');
const scripts = fs.readdirSync(root).filter((f) => f.endsWith('.js'));
for (const f of scripts) execFileSync(process.execPath, ['--check', path.join(root, f)], { stdio: 'inherit' });
console.log('syntax ok: ' + scripts.join(', '));

const CAT = require(path.join(root, 'cat.js'));
let drawn = 0;
for (const render of ['smooth', 'pixel', 'dots', 'ascii']) {
  for (const style of CAT.STYLES) {
    const out = CAT.markup({ style, render, fur: 'white', pattern: 'solid' });
    if (typeof out !== 'string' || !out.length) throw new Error(`empty drawing for ${style} / ${render}`);
    drawn++;
  }
}
console.log('renderers ok: ' + drawn + ' drawings');

// every command the "/" list offers must have a handler (and the catalogue must not drift from the code)
const renderer = fs.readFileSync(path.join(root, 'renderer.js'), 'utf8');
const listed = [...renderer.matchAll(/^ {2}\['([\w]+)', '/gm)].map((m) => m[1]);
const handled = new Set([...renderer.matchAll(/case '([\w]+)':/g)].map((m) => m[1]));
const missing = listed.filter((c) => !handled.has(c));
if (!listed.length) throw new Error('could not find the COMMANDS list in renderer.js');
if (missing.length) throw new Error('commands listed but not handled: ' + missing.join(', '));
console.log('commands ok: ' + listed.length + ' listed, all handled');

// the cursor looks offered in Settings must be the ones pointer.js draws (plus "none")
const { LOOKS, art } = require(path.join(root, 'pointer.js'));
const offered = [...renderer.match(/const CURSOR_LOOKS = (\[.*\]);/)[1].matchAll(/\['(\w+)'/g)].map((m) => m[1]);
const drawnLooks = Object.keys(LOOKS);
if (offered.join() !== [...drawnLooks, 'none'].join()) throw new Error('cursor looks out of step: Settings ' + offered + ' vs pointer.js ' + drawnLooks);
for (const l of drawnLooks) if (!art(l, '#123456').html.includes('#123456')) throw new Error('cursor look ' + l + ' ignores the colour');
console.log('cursor looks ok: ' + drawnLooks.join(', '));

// the voice models offered in Settings must be the ones stt-worker.js can load
const worker = fs.readFileSync(path.join(root, 'stt-worker.js'), 'utf8');
const voices = [...renderer.match(/const VOICE_MODELS = \[([\s\S]*?)\];/)[1].matchAll(/\['([\w-]+)'/g)].map((m) => m[1]);
const loadable = [...worker.match(/const MODELS = \{([\s\S]*?)\};/)[1].matchAll(/'([\w-]+)':/g)].map((m) => m[1]);
if (!voices.length || voices.join() !== loadable.join()) throw new Error('voice models out of step: Settings ' + voices + ' vs stt-worker.js ' + loadable);
console.log('voice models ok: ' + voices.join(', '));
