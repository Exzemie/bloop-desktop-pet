'use strict';
// Computer control's screen stream (main.js grabFrame). It runs in its own hidden window, which main.js opens on
// the first screenshot and closes after a minute unused. That window is never throttled (backgroundThrottling off),
// so frames and the settle timing stay quick even when the pet itself is hidden or covered.
const { ipcRenderer } = require('electron');

let live = null;
const stopLive = () => { if (live) { live.stream.getTracks().forEach((t) => t.stop()); live = null; } };
// A tiny copy of the frame, to tell whether the screen is still changing.
function thumb() {
  const g = live.small.getContext('2d', { willReadFrequently: true });
  g.drawImage(live.video, 0, 0, live.small.width, live.small.height);
  return g.getImageData(0, 0, live.small.width, live.small.height).data;
}
// Cells that changed clearly. Small ongoing activity (a blinking caret, a spinner, a clock, text streaming in a
// corner) stays under 0.5% of the cells and does not count, so it cannot keep Bloop waiting.
function changedCells(a, b) {
  let n = 0;
  for (let i = 0; i < a.length; i += 4) if (Math.abs(a[i] - b[i]) + Math.abs(a[i + 1] - b[i + 1]) + Math.abs(a[i + 2] - b[i + 2]) > 60) n++;
  return n;
}
// After Bloop acts: wait until the screen has reacted and stopped changing (about 0.3 s on a quick app, up to 1.5 s
// for a page that is loading or a video). When nothing visibly changes, it still waits 0.4 s, in case the app is slow to start.
async function settle() {
  const start = performance.now();
  let prev = thumb(), changed = false, still = 0;
  const busy = Math.max(3, (prev.length / 4) * 0.005);
  while (performance.now() - start < 1500) {
    await new Promise((r) => setTimeout(r, 70));
    const cur = thumb();
    if (changedCells(prev, cur) > busy) { changed = true; still = 0; } else still++;
    prev = cur;
    if (still >= 3 && (changed || performance.now() - start >= 400)) return;
  }
}
// Numbered tags for what can be clicked (from Windows UI Automation), at each element's top-left corner.
function drawTags(g, tags, w, h) {
  g.font = 'bold 11px Segoe UI, sans-serif';
  g.textBaseline = 'top';
  for (const t of tags) {
    if (!Number.isFinite(t.x) || !Number.isFinite(t.y)) continue;
    const label = String(t.n), tw = Math.ceil(g.measureText(label).width) + 5, th = 13;
    const x = Math.max(0, Math.min(w - tw, t.x)), y = Math.max(0, Math.min(h - th, t.y));
    g.fillStyle = '#ffd400'; g.fillRect(x, y, tw, th);
    g.strokeStyle = '#000'; g.lineWidth = 1; g.strokeRect(x + 0.5, y + 0.5, tw - 1, th - 1);
    g.fillStyle = '#000'; g.fillText(label, x + 2.5, y + 1);
  }
}
// mark: where Bloop last clicked (screenshot pixels), drawn as a small red ring so the AI can see if it missed.
// peek: only wait for the screen to settle; no picture.
ipcRenderer.on('screen:grab', async (_e, { n, source, w, h, settle: wait, mark, peek, tags }) => {
  try {
    if (!live || live.source !== source || live.w !== w || live.h !== h) {
      stopLive();
      const stream = await navigator.mediaDevices.getUserMedia({ audio: false, video: { mandatory: { chromeMediaSource: 'desktop', chromeMediaSourceId: source, maxWidth: w, maxHeight: h, maxFrameRate: 15 } } });
      const video = document.createElement('video');
      video.muted = true;
      video.srcObject = stream;
      await video.play();
      const canvas = document.createElement('canvas');
      canvas.width = w; canvas.height = h;
      const small = document.createElement('canvas');
      small.width = 96; small.height = Math.max(1, Math.round(96 * h / w));
      live = { source, w, h, stream, video, canvas, small };
    }
    if (wait) await settle();
    if (peek) { ipcRenderer.send('screen:frame', n, '', { peek: true }); return; }
    // same: nothing clear changed since the last screenshot the AI got (a click that missed, or an app still loading)
    const sig = thumb();
    const same = !!live.seen && changedCells(live.seen, sig) <= 2;
    live.seen = sig;
    const g = live.canvas.getContext('2d');
    g.drawImage(live.video, 0, 0, w, h);
    const marked = !!(mark && Number.isFinite(mark.x) && Number.isFinite(mark.y));
    if (marked) {
      g.lineWidth = 4; g.strokeStyle = '#fff';
      g.beginPath(); g.arc(mark.x, mark.y, 9, 0, 2 * Math.PI); g.stroke();
      g.lineWidth = 2; g.strokeStyle = '#ff1a1a';
      g.beginPath(); g.arc(mark.x, mark.y, 9, 0, 2 * Math.PI); g.stroke();
    }
    if (Array.isArray(tags) && tags.length) drawTags(g, tags, w, h);
    ipcRenderer.send('screen:frame', n, live.canvas.toDataURL('image/jpeg', 0.7).split(',')[1], { same, marked });
  } catch { stopLive(); ipcRenderer.send('screen:frame', n, null); }
});
