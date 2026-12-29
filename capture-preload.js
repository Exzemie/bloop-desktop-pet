'use strict';
// Computer control's screen stream (main.js grabFrame). It runs in its own hidden window, which main.js opens on
// the first screenshot and closes after a minute unused. That window is never throttled (backgroundThrottling off),
// so frames and the settle timing stay quick even when the pet itself is hidden or covered.
const { ipcRenderer } = require('electron');

let live = null;
const stopLive = () => { if (live) { live.stream.getTracks().forEach((t) => t.stop()); live = null; } };
// A tiny copy of a part of the screen (or of the finished picture), to tell whether it is still changing.
function thumb(src, r) {
  const g = live.small.getContext('2d', { willReadFrequently: true });
  g.drawImage(src, r.x, r.y, r.w, r.h, 0, 0, live.small.width, live.small.height);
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
async function settle(r) {
  const start = performance.now();
  let prev = thumb(live.video, r), changed = false, still = 0;
  const busy = Math.max(3, (prev.length / 4) * 0.005);
  while (performance.now() - start < 1500) {
    await new Promise((r) => setTimeout(r, 70));
    const cur = thumb(live.video, r);
    if (changedCells(prev, cur) > busy) { changed = true; still = 0; } else still++;
    prev = cur;
    if (still >= 3 && (changed || performance.now() - start >= 400)) return;
  }
}
// Numbered tags for what can be clicked (from Windows UI Automation), at each element's top-left corner.
function drawTags(g, tags, w, h) {
  const px = w < 700 ? 9 : 11, th = px + 2; // smaller on light pictures, where they would hide more
  g.font = 'bold ' + px + 'px Segoe UI, sans-serif';
  g.textBaseline = 'top';
  for (const t of tags) {
    if (!Number.isFinite(t.x) || !Number.isFinite(t.y) || t.x < -4 || t.y < -4 || t.x > w || t.y > h) continue;
    const label = String(t.n), tw = Math.ceil(g.measureText(label).width) + 5;
    const x = Math.max(0, Math.min(w - tw, t.x)), y = Math.max(0, Math.min(h - th, t.y));
    g.fillStyle = '#ffd400'; g.fillRect(x, y, tw, th);
    g.strokeStyle = '#000'; g.lineWidth = 1; g.strokeRect(x + 0.5, y + 0.5, tw - 1, th - 1);
    g.fillStyle = '#000'; g.fillText(label, x + 2.5, y + 1);
  }
}
// w, h: the size x/y are in (control.js geom). sw, sh: the stream's own size, close to the real screen, so a part of
// the screen stays sharp. region: which part to show (in w, h units), drawn at pw x ph.
// mark: where Bloop last clicked, drawn as a small red ring so the AI can see if it missed.
// check: no picture, only how much changed since the last picture sent of this same region.
// Answers with changed: 0..1, or null when there is nothing to compare with.
ipcRenderer.on('screen:grab', async (_e, { n, source, w, h, sw, sh, region, pw, ph, settle: wait, mark, tags, overlay, check }) => {
  try {
    if (!live || live.source !== source || live.sw !== sw || live.sh !== sh) {
      stopLive();
      const stream = await navigator.mediaDevices.getUserMedia({ audio: false, video: { mandatory: { chromeMediaSource: 'desktop', chromeMediaSourceId: source, maxWidth: sw, maxHeight: sh, maxFrameRate: 15 } } });
      const video = document.createElement('video');
      video.muted = true;
      video.srcObject = stream;
      await video.play();
      const small = document.createElement('canvas');
      small.width = 96; small.height = 60;
      live = { source, sw, sh, stream, video, canvas: document.createElement('canvas'), small };
    }
    const vx = live.video.videoWidth / w, vy = live.video.videoHeight / h;
    const src = { x: region.x * vx, y: region.y * vy, w: region.w * vx, h: region.h * vy };
    if (wait) await settle(src);
    const kx = pw / region.w, ky = ph / region.h;
    const at = (p) => ({ ...p, x: (p.x - region.x) * kx, y: (p.y - region.y) * ky });
    live.canvas.width = pw; live.canvas.height = ph;
    const g = live.canvas.getContext('2d');
    g.imageSmoothingQuality = 'high';
    g.drawImage(live.video, src.x, src.y, src.w, src.h, 0, 0, pw, ph);
    if (overlay && overlay.b64) { // the window Bloop works in, which other windows cover (background mode)
      const img = new Image();
      img.src = 'data:image/jpeg;base64,' + overlay.b64;
      await img.decode();
      const o = at(overlay);
      g.drawImage(img, o.x, o.y, overlay.w * kx, overlay.h * ky);
    }
    // measured on the finished picture, so in background mode the user's own windows do not count as a change
    const sig = thumb(live.canvas, { x: 0, y: 0, w: pw, h: ph });
    const key = [region.x, region.y, region.w, region.h].join();
    const changed = live.seen && live.seenKey === key ? changedCells(live.seen, sig) / (sig.length / 4) : null;
    if (check) { ipcRenderer.send('screen:frame', n, '', { check: true, changed }); return; }
    live.seen = sig; live.seenKey = key;
    const black = sig.every((v, i) => i % 4 === 3 || v < 4); // a locked or switched-off screen
    const marked = !!(mark && Number.isFinite(mark.x) && Number.isFinite(mark.y));
    if (marked) {
      const m = at(mark);
      g.lineWidth = 4; g.strokeStyle = '#fff';
      g.beginPath(); g.arc(m.x, m.y, 9, 0, 2 * Math.PI); g.stroke();
      g.lineWidth = 2; g.strokeStyle = '#ff1a1a';
      g.beginPath(); g.arc(m.x, m.y, 9, 0, 2 * Math.PI); g.stroke();
    }
    if (Array.isArray(tags) && tags.length) drawTags(g, tags.map(at), pw, ph);
    ipcRenderer.send('screen:frame', n, live.canvas.toDataURL('image/jpeg', 0.7).split(',')[1], { changed, marked, black });
  } catch { stopLive(); ipcRenderer.send('screen:frame', n, null); }
});
