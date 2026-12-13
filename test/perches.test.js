const test = require('node:test');
const assert = require('node:assert');
const { findLedges, landing, pickHop } = require('../perches');

// A made-up screenshot: grey background with filled boxes [x, y, w, h, grey level].
function picture(w, h, boxes, bg = 40) {
  const px = Buffer.alloc(w * h * 4, bg);
  for (const [bx, by, bw, bh, v] of boxes) {
    for (let y = by; y < by + bh; y++) for (let x = bx; x < bx + bw; x++) px.fill(v, (y * w + x) * 4, (y * w + x) * 4 + 4);
  }
  return px;
}

test('ledges: the top of a window and of an icon, not text-sized bits', () => {
  const px = picture(200, 120, [
    [20, 30, 120, 60, 220], // a window
    [160, 50, 24, 24, 200], // an icon
    [30, 100, 6, 3, 220], // a letter
  ]);
  const found = findLedges(px, 200, 120, { minLen: 20 });
  assert.deepEqual(found.find((l) => l.y === 30), { x1: 20, x2: 139, y: 30 });
  assert.deepEqual(found.find((l) => l.y === 50), { x1: 160, x2: 183, y: 50 });
  assert.ok(!found.some((l) => l.y === 100), 'a letter is too short to stand on');
  // the bottom edges count too, but each edge only once
  assert.equal(found.filter((l) => l.y === 30).length, 1);
});

test('ledges: a thick border is one ledge, gaps of a pixel or two are bridged', () => {
  const px = picture(100, 60, [[10, 20, 80, 3, 250], [10, 23, 80, 20, 120], [40, 20, 2, 1, 40]]);
  const found = findLedges(px, 100, 60);
  const top = found.filter((l) => l.y >= 20 && l.y <= 23);
  assert.deepEqual(top, [{ x1: 10, x2: 89, y: 20 }]);
});

test('ledges: skipping text keeps solid edges and drops the holey edges of a line of letters', () => {
  const letters = Array.from({ length: 12 }, (_, i) => [10 + i * 6, 20, 4, 8, 230]); // 4px letters, 2px apart
  const px = picture(120, 60, [...letters, [10, 40, 80, 10, 230]]); // a line of text, and a bar under it
  const anything = findLedges(px, 120, 60);
  assert.ok(anything.some((l) => l.y === 20), 'the top of the text counts by default');
  const solid = findLedges(px, 120, 60, { skipText: true });
  assert.ok(!solid.some((l) => l.y === 20 || l.y === 28), 'not with skipText');
  assert.deepEqual(solid.find((l) => l.y === 40), { x1: 10, x2: 89, y: 40 });
});

test('falling lands on the first ledge under the cat, hops pick a different ledge in reach', () => {
  const ledges = [{ x1: 100, x2: 300, y: 500 }, { x1: 100, x2: 300, y: 300 }, { x1: 600, x2: 700, y: 200 }];
  assert.equal(landing(ledges, 200, 100, 600).y, 300);
  assert.equal(landing(ledges, 200, 310, 600).y, 500);
  assert.equal(landing(ledges, 50, 100, 600), null);
  const hop = pickHop(ledges, 200, 500, { rnd: () => 0 }); // standing on the y=500 ledge
  assert.equal(hop.ledge.y, 300);
  assert.ok(hop.x >= 100 && hop.x <= 300);
  assert.equal(pickHop([ledges[0]], 200, 500), null, 'nothing else in reach');
  assert.equal(pickHop([ledges[2]], 200, 500, { reachX: 200 }), null, 'too far to the side');
});
