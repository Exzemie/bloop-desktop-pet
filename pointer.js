'use strict';
// Bloop's own on-screen pointer (main process only). A click-through, always-on-top overlay that glides
// to each spot before Bloop's mouse tools act, so you can see where it is about to click or drag.
// It is excluded from screenshots (setContentProtection), so the AI never sees its own pointer.
// Also here: the Stop button shown while Bloop works on the computer.
const { BrowserWindow, screen } = require('electron');

const GLIDE_MS = 380;
const SPEEDS = { slow: 700, normal: GLIDE_MS, fast: 180 }; // Settings > Computer control > Pointer speed
const HIDE_AFTER_MS = 2500;

// Every look is drawn so the click spot (hotspot) is at (x, y) inside its own SVG.
const OUT = 'stroke="#fff" stroke-width="2.5" stroke-linejoin="round"';
const LOOKS = {
  arrow: { label: 'Arrow', x: 3, y: 2, w: 34, h: 40,
    svg: (c) => `<path d="M3 2 L3 32 L11 25 L16 37 L22 34.5 L17 23 L28 23 Z" fill="${c}" ${OUT}/>` },
  paw: { label: 'Paw', x: 18, y: 18, w: 36, h: 36,
    svg: (c) => `<g fill="${c}" ${OUT}><circle cx="7" cy="13" r="4.2"/><circle cx="14" cy="6.5" r="4.2"/><circle cx="22" cy="6.5" r="4.2"/><circle cx="29" cy="13" r="4.2"/>` +
      `<path d="M18 15 C25 15 30 22 29 27 C28 32 23 31 18 31 C13 31 8 32 7 27 C6 22 11 15 18 15 Z"/></g>` },
  blob: { label: 'Blob', x: 16, y: 16, w: 32, h: 32,
    svg: (c) => `<path d="M16 3 C25 3 29 9 29 16 C29 24 24 29 16 29 C8 29 3 24 3 16 C3 8 8 3 16 3 Z" fill="${c}" ${OUT}/>` +
      `<ellipse cx="10" cy="9" rx="3" ry="1.8" fill="#fff" opacity=".45"/>` },
  ghost: { label: 'Ghost', x: 15, y: 15, w: 30, h: 36,
    svg: (c) => `<path d="M3 16 C3 7 9 2 15 2 C21 2 27 7 27 16 L27 33 L22.5 29.5 L19 33 L15 29.5 L11 33 L7.5 29.5 L3 33 Z" fill="${c}" ${OUT}/>` },
  target: { label: 'Target', x: 16, y: 16, w: 32, h: 32,
    svg: (c) => `<g fill="none" stroke="#fff" stroke-width="5.5" stroke-linecap="round"><circle cx="16" cy="16" r="10"/><path d="M16 1 V8 M16 24 V31 M1 16 H8 M24 16 H31"/></g>` +
      `<g fill="none" stroke="${c}" stroke-width="3" stroke-linecap="round"><circle cx="16" cy="16" r="10"/><path d="M16 1 V8 M16 24 V31 M1 16 H8 M24 16 H31"/></g><circle cx="16" cy="16" r="2.5" fill="${c}" stroke="#fff" stroke-width="1.5"/>` },
  plus: { label: 'Plus', x: 14, y: 14, w: 28, h: 28,
    svg: (c) => `<path d="M14 3 V25 M3 14 H25" stroke="#fff" stroke-width="8" stroke-linecap="round"/><path d="M14 3 V25 M3 14 H25" stroke="${c}" stroke-width="4" stroke-linecap="round"/>` },
};
const DEFAULT_LOOK = 'arrow';
const lookOf = (name) => LOOKS[name] || LOOKS[DEFAULT_LOOK];

// The SVG and tag position for a look in a colour, placed so its hotspot sits on the pointer's position.
function art(name, color) {
  const L = lookOf(name);
  const c = /^#[0-9a-f]{6}$/i.test(color || '') ? color : '#d71921';
  return {
    html: `<svg width="${L.w}" height="${L.h}" viewBox="0 0 ${L.w} ${L.h}" style="left:${-L.x}px;top:${-L.y}px">${L.svg(c)}</svg>`,
    svg: L.svg(c), x: L.x, y: L.y, w: L.w, h: L.h,
    tagX: L.w - L.x - 4, tagY: L.h - L.y - 4, color: c,
  };
}

const PAGE = `<!DOCTYPE html><html><head><meta charset="utf-8"><style>
html,body{margin:0;width:100%;height:100%;overflow:hidden;background:transparent}
#p{position:absolute;left:0;top:0;opacity:0;transition:transform ${GLIDE_MS}ms cubic-bezier(.3,.7,.2,1),opacity .25s;will-change:transform;--c:#d71921}
#p.on{opacity:1}
#art svg{position:absolute;filter:drop-shadow(0 2px 3px rgba(0,0,0,.45));transition:transform .12s}
#p.down #art svg{transform:scale(.86)}
#tag{position:absolute;font:700 11px/1 system-ui,sans-serif;color:#fff;background:var(--c);padding:3px 6px;border-radius:8px;white-space:nowrap}
.mark{position:absolute;left:-24px;top:-24px;width:42px;height:42px;border-radius:50%;border:3px solid var(--c);box-sizing:border-box;animation:m 1s ease-in-out infinite}
@keyframes m{50%{transform:scale(1.25);opacity:.55}}
.ring{position:absolute;left:-16px;top:-16px;width:26px;height:26px;border-radius:50%;border:3px solid var(--c);animation:r .5s ease-out forwards}
@keyframes r{from{opacity:.95;transform:scale(.3)}to{opacity:0;transform:scale(1.7)}}
</style></head><body><div id="p"><div id="art"></div><div id="tag">Bloop</div></div>
<script>
const p = document.getElementById('p'), tag = document.getElementById('tag');
let cur = '';
function look(a) {
  if (a.html === cur) return;
  cur = a.html;
  document.getElementById('art').innerHTML = a.html;
  tag.style.left = a.tagX + 'px'; tag.style.top = a.tagY + 'px';
  p.style.setProperty('--c', a.color);
}
function go(x, y, act, ms) {
  p.style.transitionDuration = (ms || ${GLIDE_MS}) + 'ms, .25s';
  p.classList.add('on');
  p.classList.toggle('down', act === 'down');
  p.style.transform = 'translate(' + x + 'px,' + y + 'px)';
}
function ring() { const r = document.createElement('div'); r.className = 'ring'; p.appendChild(r); setTimeout(() => r.remove(), 600); }
function hide() { p.classList.remove('on', 'down'); unmark(); }
function mark() { unmark(); const m = document.createElement('div'); m.className = 'mark'; p.appendChild(m); }
function unmark() { p.querySelectorAll('.mark').forEach((m) => m.remove()); }
function label(t) { tag.textContent = t || 'Bloop'; }
</script></body></html>`;

const STOP_W = 230, STOP_H = 40;
const STOP_PAGE = `<!DOCTYPE html><html><head><meta charset="utf-8"><style>
html,body{margin:0;height:100%;background:transparent;overflow:hidden;font:600 13px/1 system-ui,sans-serif}
a{display:flex;align-items:center;justify-content:center;gap:8px;height:${STOP_H - 6}px;margin:3px;border-radius:17px;background:#1b1b1f;color:#fff;
  text-decoration:none;box-shadow:0 2px 8px rgba(0,0,0,.4);cursor:pointer;user-select:none}
a:hover{background:#d71921}
b{width:10px;height:10px;border-radius:2px;background:#d71921}
a:hover b{background:#fff}
small{opacity:.6;font-weight:400}
</style></head><body><a href="bloop://stop" title="Stop what Bloop is doing"><b></b>Stop Bloop<small>${process.platform === 'darwin' ? 'Cmd' : 'Ctrl'}+Shift+K</small></a></body></html>`;

// getStyle() -> { look, color, speed }, read on every move so a change in Settings shows up at once.
// onStop() runs when the on-screen Stop button is clicked.
function createPointer({ getStyle, onStop }) {
  let win = null;
  let ready = null;
  let hideTimer = null;
  let at = null; // last spot, in DIPs
  let note = ''; // what Bloop says it is doing; the tag shows it until the pointer hides
  let stopWin = null;
  let native = null, drawn = false; // the Rust helper draws the pointer (control.js); and whether it is showing

  function ensure() {
    if (native) return null;
    if (win && !win.isDestroyed()) return ready;
    const b = screen.getPrimaryDisplay().bounds; // moved to another screen by place() when Bloop works there
    win = new BrowserWindow({
      x: b.x, y: b.y, width: b.width, height: b.height,
      transparent: true, frame: false, hasShadow: false, focusable: false, skipTaskbar: true,
      resizable: false, movable: false, show: false, backgroundColor: '#00000000',
      webPreferences: { contextIsolation: true, nodeIntegration: false, sandbox: true },
    });
    win.setIgnoreMouseEvents(true);
    win.setContentProtection(true);
    win.setAlwaysOnTop(true, 'screen-saver', 2);
    win.on('closed', () => { win = null; });
    ready = win.loadURL('data:text/html;charset=utf-8,' + encodeURIComponent(PAGE)).then(() => { if (win) win.showInactive(); });
    return ready;
  }

  const js = (code) => (win && !win.isDestroyed() ? win.webContents.executeJavaScript(code).catch(() => {}) : Promise.resolve());
  // op: 'ring', 'mark' or 'hide', all functions in PAGE
  const effect = (op) => { if (!native) js(op + '()'); else if (drawn) native({ op }); if (op === 'hide') drawn = false; };
  const glide = (s) => SPEEDS[s.speed] || GLIDE_MS;
  // The overlay covers one screen at a time: the one the point is on.
  function place(p) {
    const b = screen.getDisplayNearestPoint({ x: Math.round(p.x), y: Math.round(p.y) }).bounds;
    const cur = win.getBounds();
    if (cur.x !== b.x || cur.y !== b.y || cur.width !== b.width || cur.height !== b.height) win.setBounds(b);
    return b;
  }
  const draw = (s, p, act, text) => {
    if (native) {
      const { svg, color, x, y, w, h, tagX, tagY } = art(s.look, s.color), at = screen.dipToScreenPoint(p);
      drawn = true;
      return native({ op: 'draw', x: at.x, y: at.y, act, ms: glide(s), look: { svg, color, x, y, w, h, tagX, tagY, text: String(text || 'Bloop').slice(0, 120), k: screen.getDisplayNearestPoint({ x: Math.round(p.x), y: Math.round(p.y) }).scaleFactor } });
    }
    const b = place(p);
    return js('unmark();label(' + JSON.stringify(String(text || '').slice(0, 120)) + ');look(' + JSON.stringify(art(s.look, s.color)) + ');go(' + Math.round(p.x - b.x) + ',' + Math.round(p.y - b.y) + ',' + JSON.stringify(String(act || '')) + ',' + glide(s) + ')');
  };

  // dip: a point in screen DIPs; text: what the tag says (default: what Bloop is doing, or "Bloop"). Resolves once the glide has finished.
  async function moveTo(dip, act, text) {
    try {
      const s = getStyle() || {};
      if (s.look === 'none') return;
      await ensure();
      clearTimeout(hideTimer);
      if (win) win.setAlwaysOnTop(true, 'screen-saver', 2);
      at = dip;
      await draw(s, dip, act, text || note);
      await new Promise((r) => setTimeout(r, glide(s)));
    } catch { /* the pointer is decoration: never block the real action */ }
  }
  function click() { effect('ring'); }
  function mark() { effect('mark'); } // a pulsing circle around the spot, until the pointer hides
  // Show a message on the tag without moving (at the last spot, or low in the middle if the pointer was never shown).
  async function say(text) {
    try {
      const s = getStyle() || {};
      if (s.look === 'none') return;
      await ensure();
      clearTimeout(hideTimer);
      const b = screen.getPrimaryDisplay().bounds;
      await draw(s, at || { x: b.x + b.width / 2, y: b.y + b.height - 140 }, '', text); // where it last was, else low on the main screen
    } catch { /* decoration only */ }
  }
  // What Bloop is doing now, in its own words. Shown at once, and on the tag for the next moves.
  function narrate(text) {
    note = String(text || '').trim().slice(0, 90);
    if (note) { say(note); idle(8000); }
  }
  function idle(ms) { clearTimeout(hideTimer); hideTimer = setTimeout(() => { note = ''; effect('hide'); }, ms || HIDE_AFTER_MS); }
  function hide() { clearTimeout(hideTimer); note = ''; effect('hide'); }

  // The Stop button: a small clickable bar at the top middle of the screen while Bloop works. It is left out of
  // screenshots, and steps aside (see clearOf) when Bloop's own click would land on it.
  function stopButton(on) {
    if (!on) { if (stopWin && !stopWin.isDestroyed()) stopWin.close(); stopWin = null; return; }
    if (stopWin && !stopWin.isDestroyed()) return;
    const wa = screen.getPrimaryDisplay().workArea;
    stopWin = new BrowserWindow({
      x: Math.round(wa.x + (wa.width - STOP_W) / 2), y: wa.y + 6, width: STOP_W, height: STOP_H,
      transparent: true, frame: false, hasShadow: false, focusable: false, skipTaskbar: true,
      resizable: false, movable: false, show: false, backgroundColor: '#00000000',
      webPreferences: { contextIsolation: true, nodeIntegration: false, sandbox: true, javascript: false },
    });
    stopWin.setContentProtection(true);
    stopWin.setAlwaysOnTop(true, 'screen-saver', 3);
    const w = stopWin;
    w.on('closed', () => { if (stopWin === w) stopWin = null; });
    w.webContents.on('will-navigate', (e, url) => { e.preventDefault(); if (url === 'bloop://stop' && onStop) onStop(); });
    w.webContents.setWindowOpenHandler(() => ({ action: 'deny' }));
    w.loadURL('data:text/html;charset=utf-8,' + encodeURIComponent(STOP_PAGE)).then(() => { if (!w.isDestroyed()) w.showInactive(); }).catch(() => {});
  }
  // Before Bloop clicks or drags: hide the Stop button if a point (DIPs) is on it. Returns a function that shows it again.
  function clearOf(...pts) {
    if (!stopWin || stopWin.isDestroyed() || !stopWin.isVisible()) return () => {};
    const r = stopWin.getBounds();
    if (!pts.some((p) => p && p.x >= r.x - 8 && p.x <= r.x + r.width + 8 && p.y >= r.y - 8 && p.y <= r.y + r.height + 8)) return () => {};
    const w = stopWin;
    w.hide();
    return () => { if (!w.isDestroyed() && stopWin === w) w.showInactive(); };
  }

  return { drawnBy: (f) => { native = f; }, moveTo, click, mark, say, narrate, idle, hide, stopButton, clearOf };
}

module.exports = createPointer;
module.exports.LOOKS = LOOKS;
module.exports.art = art;
module.exports.PAGE = PAGE;
