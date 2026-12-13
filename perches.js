// Ledges Bloop can stand on: long horizontal edges in a screenshot (window tops, bars, toolbars, rows of icons).
// Pure functions, so the main process owns the screenshot and the movement, and tests can feed in made-up pictures.

// px: BGRA pixels (NativeImage.toBitmap), w x h. Returns [{ x1, x2, y }] in picture pixels: y is the first row of the
// thing below the edge, so feet go at y. Runs shorter than minLen, or broken by more than `gap` pixels, are dropped.
// skipText: keep only solid edges (bars, lines, buttons, window tops, icons). The top or bottom of a line of text has
// holes between the letters: measured on a real screen, text edges were 57-83% solid, bars and lines 99-100%. With text
// filtered out, fainter edges are safe to keep (dark themes draw borders in low contrast), so diff goes down too.
function findLedges(px, w, h, { skipText = false, minLen = 20, gap = 2, diff = skipText ? 12 : 32, max = 80, solid = 0.92 } = {}) {
  const lum = new Uint8Array(w * h);
  for (let i = 0, j = 0; i < w * h; i++, j += 4) lum[i] = (px[j] + 5 * px[j + 1] + 2 * px[j + 2]) >> 3;
  const rows = new Map(); // y -> ledges kept on that row
  const out = [];
  const keep = (x1, x2, y, hits) => {
    if (x2 - x1 + 1 < minLen) return;
    if (skipText && hits / (x2 - x1 + 1) < solid) return;
    // a thick border makes edges on several rows in a row: keep only the top one
    for (let k = 1; k <= 3; k++) {
      for (const o of rows.get(y - k) || []) if (Math.min(x2, o.x2) - Math.max(x1, o.x1) > 0.5 * Math.min(x2 - x1, o.x2 - o.x1)) return;
    }
    const l = { x1, x2, y };
    if (!rows.has(y)) rows.set(y, []);
    rows.get(y).push(l);
    out.push(l);
  };
  for (let y = 1; y < h; y++) {
    let start = -1, last = -1, hits = 0;
    for (let x = 0; x < w; x++) {
      if (Math.abs(lum[y * w + x] - lum[(y - 1) * w + x]) >= diff) { if (start < 0) { start = x; hits = 0; } last = x; hits++; }
      else if (start >= 0 && x - last > gap) { keep(start, last, y, hits); start = -1; }
    }
    if (start >= 0) keep(start, last, y, hits);
  }
  // shortcut: busy screens can have hundreds of edges; the longest ones are the best perches
  return out.sort((a, b) => (b.x2 - b.x1) - (a.x2 - a.x1)).slice(0, max);
}

// The first ledge the feet pass while falling from fromY to toY, with the cat's middle (cx) over it.
function landing(ledges, cx, fromY, toY) {
  let best = null;
  for (const l of ledges) if (l.y >= fromY && l.y <= toY && cx >= l.x1 && cx <= l.x2 && (!best || l.y < best.y)) best = l;
  return best;
}

// Where to jump next: a ledge within reach that isn't the one underfoot. Returns { ledge, x } (x = the cat's new middle) or null.
function pickHop(ledges, cx, feetY, { reachX = 360, reachUp = 300, reachDown = 400, catW = 130, rnd = Math.random } = {}) {
  const ok = ledges.filter((l) => {
    const dy = l.y - feetY;
    if (Math.abs(dy) < 12 && cx >= l.x1 && cx <= l.x2) return false; // the same ledge
    const x = Math.max(l.x1, Math.min(l.x2, cx));
    return Math.abs(x - cx) <= reachX && dy >= -reachUp && dy <= reachDown && Math.abs(x - cx) + Math.abs(dy) > catW / 2;
  });
  if (!ok.length) return null;
  const l = ok[Math.floor(rnd() * ok.length)];
  const inset = Math.min(catW / 3, (l.x2 - l.x1) / 2); // land a little in from the end, or in the middle of a short one
  return { ledge: l, x: Math.max(l.x1 + inset, Math.min(l.x2 - inset, cx + (rnd() - 0.5) * 2 * catW)) };
}

module.exports = { findLedges, landing, pickHop };
