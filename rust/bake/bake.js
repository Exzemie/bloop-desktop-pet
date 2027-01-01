'use strict';
// Draws every pose of the pet once with Bloop's own drawing code and CSS, so the Rust pet can play them without a browser.
// Output: [u32 header length][header JSON][deflated premultiplied BGRA pictures].

// Room around the 130 x 145 pet box for props and jumps, in CSS pixels (5 per cat pixel).
const M = { l: 60, r: 60, t: 90, b: 30 };
const W = 130 + M.l + M.r, H = 145 + M.t + M.b;
// Only these change while a pose plays; the rest is copied once per pose.
const MOVING = ['transform', 'transform-origin', 'opacity', 'filter']; // the origin too: it follows the size of what is inside
const STILL = ['transform-box', 'fill', 'fill-opacity', 'fill-rule', 'stroke', 'stroke-width', 'stroke-opacity',
  'stroke-linecap', 'stroke-linejoin', 'stroke-dasharray', 'stroke-dashoffset', 'display', 'visibility', 'shape-rendering', 'color',
  'font-family', 'font-size', 'font-weight', 'text-anchor', 'dominant-baseline', 'clip-path', 'mask', 'mix-blend-mode', 'paint-order',
  'stop-color', 'stop-opacity', 'image-rendering'];
// The values a part has unless told otherwise. The other STILL ones come from its parent, so they are left out when equal to it.
const PLAIN = { 'transform-box': 'view-box', display: 'inline', 'clip-path': 'none', mask: 'none', 'mix-blend-mode': 'normal', 'stop-color': 'rgb(0, 0, 0)', 'stop-opacity': '1',
  transform: 'none', opacity: '1', filter: 'none' };

const deflate = async (bytes) => new Uint8Array(await new Response(new Blob([bytes]).stream().pipeThrough(new CompressionStream('deflate-raw'))).arrayBuffer());

// How long a pose lasts and where its animations are at time t. Repeating ones are nudged to fit the loop exactly, so it has no seam.
function timeline(pet, loopMs, minMs) {
  const anims = pet.getAnimations({ subtree: true });
  anims.forEach((a) => a.pause());
  const list = anims.map((a) => {
    const c = a.effect.getComputedTiming();
    return { a, end: c.endTime, period: c.duration * (/alternate/.test(c.direction) ? 2 : 1) };
  });
  const once = list.filter((x) => Number.isFinite(x.end));
  const len = once.length ? Math.max(minMs, ...once.map((x) => x.end)) : loopMs;
  const seek = (t) => list.forEach(({ a, end, period }) => {
    if (once.length || Number.isFinite(end)) { a.currentTime = t; return; }
    const turns = Math.max(1, Math.round(len / period));
    a.currentTime = period * 20 + (t * turns * period) / len;
  });
  return { len, loop: !once.length, seek };
}

async function bake({ key, look, theme, accent, k, expr, extras, words, poses }) {
  document.body.dataset.theme = theme;
  if (/^#[0-9a-f]{6}$/i.test(accent || '')) document.body.style.setProperty('--accent', accent);
  const pet = document.getElementById('pet');
  window.CAT.build(pet, look);
  const still = document.createElement('style');
  still.textContent = '#pet, #pet * { transition: none !important; }'
    // a beat moves the dancing body by script in the Rust pet, so each height is its own pose
    + '#pet.s-groove.lift .body-g { animation: none !important; transform: translate(calc(var(--gx) * 1px), calc(var(--gy) * -1px)); }';
  document.head.appendChild(still);
  const smooth = pet.dataset.fam === 'smooth';
  const tick = smooth ? 40 : 50;

  const w = Math.round(W * k), h = Math.round(H * k);
  const cv = document.createElement('canvas');
  cv.width = w; cv.height = h;
  const g = cv.getContext('2d', { willReadFrequently: true });
  const todo = [], seen = new Map(); // the pictures to draw, each once

  // moving: [the part's computed style, its copy] of the parts that can change; before: what they were -> picture
  function snap(clone, moving, before) {
    const root = getComputedStyle(pet);
    const now = moving.map(([cs]) => MOVING.map((p) => cs.getPropertyValue(p)));
    const known = root.filter + JSON.stringify(now);
    if (before.has(known)) return before.get(known);
    moving.forEach(([, copy], i) => MOVING.forEach((p, n) => copy.style.setProperty(p, now[i][n])));
    clone.style.filter = root.filter;
    const xml = new XMLSerializer().serializeToString(clone), what = root.transform + xml;
    if (!seen.has(what)) { seen.set(what, todo.length); todo.push({ xml, turn: root.transform }); }
    before.set(known, seen.get(what));
    return seen.get(what);
  }

  function draw(img, turn) {
    g.setTransform(1, 0, 0, 1, 0, 0);
    g.clearRect(0, 0, w, h);
    if (turn !== 'none') { // the whole pet grows from its feet (stretching)
      const m = new DOMMatrix(turn), ox = (M.l + 65) * k, oy = (M.t + 145) * k;
      g.setTransform(m.a, m.b, m.c, m.d, ox - m.a * ox - m.c * oy, oy - m.b * ox - m.d * oy);
    }
    g.drawImage(img, 0, 0, w, h);
    return pack(g.getImageData(0, 0, w, h).data);
  }

  // cut to what is drawn, then packed: [bytes, x, y, width, height]
  async function pack(px) {
    let x0 = w, y0 = h, x1 = -1, y1 = -1;
    for (let y = 0, i = 3; y < h; y++) for (let x = 0; x < w; x++, i += 4) {
      if (!px[i]) continue;
      if (x < x0) x0 = x;
      if (x > x1) x1 = x;
      if (y < y0) y0 = y;
      y1 = y;
    }
    const cw = Math.max(0, x1 - x0 + 1), ch = Math.max(0, y1 - y0 + 1);
    const out = new Uint8Array(cw * ch * 4);
    for (let y = 0, o = 0; y < ch; y++) for (let x = 0; x < cw; x++, o += 4) {
      const i = ((y + y0) * w + x + x0) * 4, a = px[i + 3];
      out[o] = Math.round((px[i + 2] * a) / 255);
      out[o + 1] = Math.round((px[i + 1] * a) / 255);
      out[o + 2] = Math.round((px[i] * a) / 255);
      out[o + 3] = a;
    }
    return [await deflate(out), cw ? x0 : 0, ch ? y0 : 0, cw, ch];
  }

  // the theme, for the speech bubble: [r, g, b] each
  const css = getComputedStyle(document.body);
  const colors = Object.fromEntries(['bg', 'fg', 'dim', 'line', 'accent'].map((n) => {
    g.fillStyle = css.getPropertyValue('--' + n).trim();
    return [n, [1, 3, 5].map((i) => parseInt(g.fillStyle.slice(i, i + 2), 16))];
  }));

  const states = {};
  for (const { name, cls, face, loopMs, minMs, variants } of poses) {
    states[name] = [];
    for (const vars of variants) {
      pet.setAttribute('class', ''); // restart the one-shot animations
      pet.getBoundingClientRect();
      pet.setAttribute('class', cls + ('--gy' in vars ? ' lift' : ''));
      [pet.dataset.expr, pet.dataset.mouth] = expr[face] || expr.idle;
      ['--ex', '--ey', '--sx', '--sy', '--gx', '--gy'].forEach((v) => pet.style.removeProperty(v));
      Object.entries(vars).forEach(([v, val]) => pet.style.setProperty(v, val));
      const tl = timeline(pet, loopMs[smooth ? 1 : 0], minMs);
      const clone = pet.cloneNode(true);
      const from = [...pet.querySelectorAll('*')], to = [...clone.querySelectorAll('*')];
      clone.removeAttribute('class');
      clone.removeAttribute('style');
      clone.setAttribute('viewBox', `${-1 - M.l / 5} ${-5 - M.t / 5} ${W / 5} ${H / 5}`);
      clone.setAttribute('width', w);
      clone.setAttribute('height', h);
      from.forEach((el, i) => {
        const cs = getComputedStyle(el);
        to[i].removeAttribute('class');
        const up = el.parentNode !== pet && getComputedStyle(el.parentNode);
        [...STILL, ...MOVING].forEach((p) => {
          const v = cs.getPropertyValue(p);
          if (p in PLAIN ? v === PLAIN[p] : p === 'transform-origin' ? cs.transform === 'none' : up && v === up.getPropertyValue(p)) { to[i].style.removeProperty(p); if (p !== 'transform') to[i].removeAttribute(p); }
          else to[i].style.setProperty(p, v);
        });
      });
      // a part that stands still but is turned or moved has an origin that follows what moves inside it
      const animated = new Set(pet.getAnimations({ subtree: true }).map((a) => a.effect.target));
      const moving = from.map((el, i) => [getComputedStyle(el), to[i], animated.has(el)]).filter(([cs, , on]) => on || cs.transform !== 'none');
      const frames = [], before = new Map();
      for (let t = tick / 2; t < tl.len; t += tick) { tl.seek(t); frames.push(snap(clone, moving, before)); }
      states[name].push({ loop: tl.loop, frames });
    }
  }

  const pictures = [], blobs = [];
  let offset = 0;
  while (pictures.length < todo.length) {
    const some = await Promise.all(todo.slice(pictures.length, pictures.length + 16).map(async ({ xml, turn }) => {
      const img = new Image();
      img.src = 'data:image/svg+xml;charset=utf-8,' + encodeURIComponent(xml);
      await img.decode();
      return draw(img, turn);
    }));
    for (const [z, ...at] of some) { pictures.push([offset, z.length, ...at]); blobs.push(z); offset += z.length; }
  }

  const head = new TextEncoder().encode(JSON.stringify({ key, w, h, tick, extras, words, colors, states, pictures,
    box: [Math.round(M.l * k), Math.round(M.t * k), Math.round(130 * k), Math.round(145 * k)] }));
  const file = new Uint8Array(4 + head.length + offset);
  new DataView(file.buffer).setUint32(0, head.length, true);
  file.set(head, 4);
  let at = 4 + head.length;
  for (const b of blobs) { file.set(b, at); at += b.length; }
  return file;
}
