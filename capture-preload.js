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
ipcRenderer.on('screen:grab', async (_e, { n, source, w, h, settle: wait }) => {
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
    live.canvas.getContext('2d').drawImage(live.video, 0, 0, w, h);
    ipcRenderer.send('screen:frame', n, live.canvas.toDataURL('image/jpeg', 0.7).split(',')[1]);
  } catch { stopLive(); ipcRenderer.send('screen:frame', n, null); }
});
