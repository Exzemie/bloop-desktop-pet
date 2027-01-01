//! Ledges to stand on: long horizontal edges in a picture of the screen (window tops, bars, rows of icons). A port of perches.js.

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ledge { pub x1: f64, pub x2: f64, pub y: f64 }

/// `px`: BGRX pixels, `w` wide. `text`: also keep the edges of lines of text, which have holes between the letters.
/// `y` is the first row of the thing below the edge.
pub fn find_ledges(px: &[u32], w: usize, text: bool) -> Vec<Ledge> {
    const MIN_LEN: usize = 20;
    const GAP: usize = 2;
    let diff = if text { 32 } else { 12 };
    let lum: Vec<i32> = px.iter().map(|p| ((p & 255) + 5 * (p >> 8 & 255) + 2 * (p >> 16 & 255)) as i32 >> 3).collect();
    let mut out: Vec<(usize, usize, usize)> = vec![];
    for y in 1..px.len() / w {
        let (above, row) = (&lum[(y - 1) * w..y * w], &lum[y * w..(y + 1) * w]);
        let mut run: Option<(usize, usize, usize)> = None; // start, last, hits
        for x in 0..=w {
            if x < w && (row[x] - above[x]).abs() >= diff {
                run = Some(run.map_or((x, x, 1), |(s, _, n)| (s, x, n + 1)));
            } else if let Some((s, last, hits)) = run.filter(|(_, last, _)| x == w || x - last > GAP) {
                run = None;
                let len = last - s + 1;
                if len < MIN_LEN || !text && (hits as f64) < 0.92 * len as f64 { continue; }
                // a thick border makes edges on several rows in a row: keep only the top one
                let again = out.iter().rev().take_while(|o| o.2 + 3 >= y).any(|&(a, b, r)| {
                    r < y && (last.min(b) as f64 - s.max(a) as f64) > 0.5 * (last - s).min(b - a) as f64
                });
                if !again { out.push((s, last, y)); }
            }
        }
    }
    out.sort_by_key(|(a, b, _)| std::cmp::Reverse(b - a)); // on a busy screen the longest ones are the best perches
    out.truncate(80);
    out.into_iter().map(|(a, b, y)| Ledge { x1: a as f64, x2: b as f64, y: y as f64 }).collect()
}

/// The first ledge the feet pass while falling, with the pet's middle over it.
pub fn landing(ledges: &[Ledge], cx: f64, from: f64, to: f64) -> Option<Ledge> {
    ledges.iter().filter(|l| l.y >= from && l.y <= to && cx >= l.x1 && cx <= l.x2).min_by(|a, b| a.y.total_cmp(&b.y)).copied()
}

pub struct Reach { pub side: f64, pub up: f64, pub down: f64 }

/// Where to jump next: a ledge in reach that isn't the one underfoot, and the pet's new middle on it.
pub fn pick_hop(ledges: &[Ledge], cx: f64, feet: f64, reach: Reach, pet_w: f64, mut random: impl FnMut() -> f64) -> Option<(Ledge, f64)> {
    let ok: Vec<&Ledge> = ledges.iter().filter(|l| {
        let (dy, dx) = (l.y - feet, (cx.clamp(l.x1, l.x2) - cx).abs());
        let underfoot = dy.abs() < 12.0 && dx == 0.0;
        !underfoot && dx <= reach.side && dy >= -reach.up && dy <= reach.down && dx + dy.abs() > pet_w / 2.0
    }).collect();
    let l = **ok.get((random() * ok.len() as f64) as usize)?;
    let inset = (pet_w / 3.0).min((l.x2 - l.x1) / 2.0); // a little in from the end, or the middle of a short one
    Some((l, (cx + (random() - 0.5) * 2.0 * pet_w).min(l.x2 - inset).max(l.x1 + inset)))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Grey with filled boxes [x, y, w, h, level]. The same made-up screens as test/perches.test.js.
    fn picture(w: usize, h: usize, boxes: &[[usize; 5]]) -> Vec<u32> {
        let mut px = vec![40 * 0x010101; w * h];
        for &[bx, by, bw, bh, v] in boxes {
            for y in by..by + bh { for x in bx..bx + bw { px[y * w + x] = v as u32 * 0x010101; } }
        }
        px
    }
    fn at(found: &[Ledge], y: f64) -> Vec<(f64, f64)> { found.iter().filter(|l| l.y == y).map(|l| (l.x1, l.x2)).collect() }

    #[test]
    fn finds_windows_and_icons_not_letters() {
        let found = find_ledges(&picture(200, 120, &[[20, 30, 120, 60, 220], [160, 50, 24, 24, 200], [30, 100, 6, 3, 220]]), 200, true);
        assert_eq!(at(&found, 30.0), [(20.0, 139.0)]);
        assert_eq!(at(&found, 50.0), [(160.0, 183.0)]);
        assert!(at(&found, 100.0).is_empty());
    }

    #[test]
    fn a_thick_border_is_one_ledge() {
        let found = find_ledges(&picture(100, 60, &[[10, 20, 80, 3, 250], [10, 23, 80, 20, 120], [40, 20, 2, 1, 40]]), 100, true);
        assert_eq!(found.iter().filter(|l| l.y >= 20.0 && l.y <= 23.0).collect::<Vec<_>>(), [&Ledge { x1: 10.0, x2: 89.0, y: 20.0 }]);
    }

    #[test]
    fn text_counts_only_when_asked() {
        let mut boxes: Vec<[usize; 5]> = (0..12).map(|i| [10 + i * 6, 20, 4, 8, 230]).collect();
        boxes.push([10, 40, 80, 10, 230]);
        let px = picture(120, 60, &boxes);
        assert!(!at(&find_ledges(&px, 120, true), 20.0).is_empty());
        let solid = find_ledges(&px, 120, false);
        assert!(at(&solid, 20.0).is_empty() && at(&solid, 28.0).is_empty());
        assert_eq!(at(&solid, 40.0), [(10.0, 89.0)]);
    }

    #[test]
    fn lands_and_hops() {
        let l = |x1: f64, x2: f64, y: f64| Ledge { x1, x2, y };
        let all = [l(100.0, 300.0, 500.0), l(100.0, 300.0, 300.0), l(600.0, 700.0, 200.0)];
        let reach = |side| Reach { side, up: 300.0, down: 400.0 };
        assert_eq!(landing(&all, 200.0, 100.0, 600.0).unwrap().y, 300.0);
        assert_eq!(landing(&all, 200.0, 310.0, 600.0).unwrap().y, 500.0);
        assert!(landing(&all, 50.0, 100.0, 600.0).is_none());
        let (to, x) = pick_hop(&all, 200.0, 500.0, reach(360.0), 130.0, || 0.0).unwrap();
        assert!(to.y == 300.0 && (100.0..=300.0).contains(&x));
        assert!(pick_hop(&all[..1], 200.0, 500.0, reach(360.0), 130.0, || 0.0).is_none(), "nothing else in reach");
        assert!(pick_hop(&all[2..], 200.0, 500.0, reach(200.0), 130.0, || 0.0).is_none(), "too far to the side");
    }
}
