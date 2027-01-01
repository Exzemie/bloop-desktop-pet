//! The music panel next to the pet, drawn like #vis in style.css: song, buttons, time, ten bars, tempo and volume.
use crate::{canvas::{cover, font, Canvas, Colors, Rgb}, media::Song, music::Heard, wide};
use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::*};

#[derive(Clone, Copy, PartialEq)]
pub enum Part { Prev, Play, Next, Seek, Volume }

/// Which parts are switched on in Settings.
#[derive(Clone, Copy, PartialEq, Default)]
pub struct Shown { pub buttons: bool, pub time: bool, pub volume: bool }

pub struct Panel {
    pub canvas: Canvas,
    /// Everything but the bars, redrawn only when it changes.
    base: Vec<u32>,
    drawn: Option<(String, String, [i32; 3], bool)>,
    lit: [u8; 10],
    shown: Shown,
    /// Screen pixels per CSS pixel.
    u: f64,
    /// Left edge of the right column, and the tops of both columns, in CSS pixels.
    right: f64,
    tops: (f64, f64),
}

const TIME_W: f64 = 27.0;
const BUTTONS: [(Part, f64); 3] = [(Part::Prev, 21.0), (Part::Play, 75.0), (Part::Next, 129.0)];

fn mix(p: &mut u32, c: Rgb, by: f64) {
    let ch = |shift: u32, to: u8| { let from = (*p >> shift & 255) as f64; ((from + (to as f64 - from) * by).round() as u32) << shift };
    *p = *p & 0xff00_0000 | ch(16, c[0]) | ch(8, c[1]) | ch(0, c[2]);
}
fn time(s: f64) -> String { let s = s.max(0.0).round() as u64; format!("{}:{:02}", s / 60, s % 60) }

impl Panel {
    /// `k`: screen scaling times the panel size from Settings.
    pub fn new(shown: Shown, k: f64) -> Option<Self> {
        let left = shown.buttons || shown.time;
        let left_h = if shown.buttons { 38.0 } else { 0.0 } + if shown.buttons && shown.time { 7.0 } else { 0.0 } + if shown.time { 12.0 } else { 0.0 };
        let right_h = 54.0 + if shown.volume { 16.0 } else { 0.0 };
        let (right, tall) = (13.0 + if left { 164.0 } else { 0.0 }, f64::max(left_h, right_h));
        let canvas = Canvas::new(((right + 105.0) * k).round() as i32, ((tall + 19.0) * k).round() as i32)?;
        Some(Panel { canvas, base: vec![], drawn: None, lit: [255; 10], shown, u: k, right, tops: (10.0 + (tall - left_h) / 2.0, 10.0 + (tall - right_h) / 2.0) })
    }
    pub fn fits(&self, shown: Shown, k: f64) -> bool { self.shown == shown && self.u == k }

    /// The slider's ends and height: (from, to, y).
    fn slider(&self, part: Part) -> (f64, f64, f64) {
        if part == Part::Seek { (13.0 + TIME_W, 163.0 - TIME_W, self.tops.0 + if self.shown.buttons { 51.0 } else { 6.0 }) }
        else { (self.right + 17.0, self.right + 90.0, self.tops.1 + 64.0) }
    }

    /// What is under a pixel of the panel.
    pub fn part_at(&self, x: i32, y: i32) -> Option<Part> {
        let (x, y) = (x as f64 / self.u, y as f64 / self.u);
        if self.shown.buttons && (y - self.tops.0 - 28.0).abs() < 13.0 {
            if let Some(b) = BUTTONS.iter().find(|b| (x - 13.0 - b.1).abs() < 15.0) { return Some(b.0); }
        }
        [(self.shown.time, Part::Seek), (self.shown.volume, Part::Volume)].into_iter().filter(|p| p.0).map(|p| p.1).find(|p| {
            let (a, b, at) = self.slider(*p);
            (y - at).abs() < 8.0 && x > a - 6.0 && x < b + 6.0
        })
    }
    /// How far along a slider a pixel is, 0..1.
    pub fn along(&self, part: Part, x: i32) -> f64 { let (a, b, _) = self.slider(part); ((x as f64 / self.u - a) / (b - a)).clamp(0.0, 1.0) }

    /// Draws what changed. False when nothing did.
    pub fn draw(&mut self, song: &Song, heard: &Heard, c: &Colors) -> bool {
        let title = match (song.title.is_empty(), song.artist.is_empty()) { (true, _) => "Now playing".into(), (_, true) => song.title.clone(), _ => format!("{} - {}", song.artist, song.title) };
        let tempo = if heard.bpm > 0.0 { format!("{} BPM", heard.bpm.round()) } else { "LISTENING".into() };
        let key = (title, tempo, [song.pos().round() as i32, song.dur.round() as i32, (song.vol * 100.0).round() as i32], song.playing);
        let lit = heard.bars.map(|b| (b * 5.0).round() as u8);
        let same = self.drawn.as_ref() == Some(&key);
        if same && self.lit == lit { return false; }
        if !same { self.draw_base(&key.0, &key.1, song, c); self.drawn = Some(key); }
        self.lit = lit;
        self.canvas.pixels().copy_from_slice(&self.base);
        let (x0, y0) = (self.right + 6.0, self.tops.1);
        for (col, n) in lit.into_iter().enumerate() {
            for row in 0..5u8 {
                let color = if row >= n { c.line } else if row + 1 == n && n >= 4 { c.accent } else { c.fg };
                self.disc(x0 + 4.0 + col as f64 * 8.0, y0 + 36.0 - row as f64 * 8.0, 2.56, color);
            }
        }
        true
    }

    fn draw_base(&mut self, title: &str, tempo: &str, song: &Song, c: &Colors) {
        let (u, w, h, right) = (self.u, self.canvas.w, self.canvas.h, self.right);
        let (tl, tr) = self.tops;
        // text first: white on black, then read back as how much the letters cover (GDI writes no alpha)
        self.canvas.pixels().fill(0);
        let dc = self.canvas.dc;
        let write = |text: &str, size: f64, x: f64, y: f64, wide_: f64, spacing: f64, align: u32| unsafe {
            let f = font(dc, size * u);
            let old = SelectObject(dc, f);
            SetBkMode(dc, TRANSPARENT as i32);
            SetTextColor(dc, 0xff_ffff);
            SetTextCharacterExtra(dc, (spacing * u).round() as i32);
            let px = |v: f64| (v * u).round() as i32;
            let mut at = RECT { left: px(x), top: px(y), right: px(x + wide_), bottom: px(y + size * 1.4) };
            let text = wide(text);
            DrawTextW(dc, text.as_ptr(), text.len() as i32 - 1, &mut at, align | DT_SINGLELINE | DT_NOPREFIX | DT_END_ELLIPSIS | DT_VCENTER);
            SelectObject(dc, old);
            DeleteObject(f);
        };
        if self.shown.buttons { write(title, 10.0, 13.0, tl - 1.0, 150.0, 0.2, DT_LEFT); }
        if self.shown.time {
            let y = self.slider(Part::Seek).2 - 5.6;
            write(&time(song.pos()), 8.0, 13.0, y, TIME_W, 0.0, DT_LEFT);
            write(&if song.dur > 0.0 { time(song.dur) } else { "--:--".into() }, 8.0, 163.0 - TIME_W, y, TIME_W, 0.0, DT_RIGHT);
        }
        write(tempo, 8.0, right, tr + 43.0, 92.0, 1.3, DT_CENTER);
        let bright = if self.shown.buttons { (13.0 * u, 163.0 * u, (tl + 14.0) * u) } else { (0.0, 0.0, 0.0) }; // only the title is in the main colour
        let radius = 14.0 * u;
        for (i, p) in self.canvas.pixels().iter_mut().enumerate() {
            let (x, y) = (i as i32 % w, i as i32 / w);
            let ink = (*p >> 8 & 255) as f64 / 255.0;
            let outer = cover(x, y, w as f64, h as f64, 0.0, radius);
            if outer == 0.0 { *p = 0; continue; }
            let inner = cover(x, y, w as f64, h as f64, u.max(1.0), radius);
            let pen = if (x as f64) >= bright.0 && (x as f64) < bright.1 && (y as f64) < bright.2 { c.fg } else { c.dim };
            let ch = |n: usize| {
                let paper = c.bg[n] as f64 + (pen[n] as f64 - c.bg[n] as f64) * ink;
                ((c.line[n] as f64 + (paper - c.line[n] as f64) * inner) * outer).round() as u32
            };
            *p = (outer * 255.0).round() as u32 * 0x100_0000 | ch(0) << 16 | ch(1) << 8 | ch(2);
        }
        if self.shown.buttons {
            let y = tl + 28.0;
            let bar = |x: f64, top: f64, w: f64, h: f64| vec![(x, top), (x + w, top), (x + w, top + h), (x, top + h)];
            // the shapes of the icons in index.html, in their 24 x 24 box
            let icon = |part: Part| match part {
                Part::Prev => [bar(6.0, 6.0, 2.0, 12.0), vec![(9.5, 12.0), (18.0, 6.0), (18.0, 18.0)]],
                Part::Next => [bar(16.0, 6.0, 2.0, 12.0), vec![(6.0, 6.0), (14.5, 12.0), (6.0, 18.0)]],
                _ if song.playing => [bar(6.0, 5.0, 4.0, 14.0), bar(14.0, 5.0, 4.0, 14.0)],
                _ => [vec![(8.0, 5.0), (19.0, 12.0), (8.0, 19.0)], vec![]],
            };
            for (part, x) in BUTTONS { for shape in icon(part) { self.shape(&shape, 13.0 + x, y, 14.0, c.fg); } }
        }
        if self.shown.volume { self.shape(&[(4.0, 9.0), (4.0, 15.0), (8.0, 15.0), (13.0, 19.0), (13.0, 5.0), (8.0, 9.0)], right + 6.0, self.slider(Part::Volume).2, 11.0, c.dim); }
        let seek = if song.dur > 0.0 { song.pos() / song.dur } else { 0.0 };
        for (on, part, at) in [(self.shown.time, Part::Seek, seek), (self.shown.volume, Part::Volume, song.vol as f64)] {
            if !on { continue; }
            let (a, b, y) = self.slider(part);
            let x = a + (b - a) * at.clamp(0.0, 1.0);
            self.track(a, b, y, c.line);
            self.track(a, x, y, c.accent);
            self.disc(x, y, 4.5, c.accent);
        }
        self.base = self.canvas.pixels().to_vec();
    }

    fn paint(&mut self, x: (f64, f64), y: (f64, f64), color: Rgb, by: impl Fn(f64, f64) -> f64) {
        let (u, w, h) = (self.u, self.canvas.w, self.canvas.h);
        let px = self.canvas.pixels();
        for py in ((y.0 * u) as i32 - 1).max(0)..((y.1 * u) as i32 + 2).min(h) {
            for pxx in ((x.0 * u) as i32 - 1).max(0)..((x.1 * u) as i32 + 2).min(w) {
                let c = by(pxx as f64 + 0.5, py as f64 + 0.5);
                if c > 0.0 { mix(&mut px[(py * w + pxx) as usize], color, c.min(1.0)); }
            }
        }
    }
    fn disc(&mut self, x: f64, y: f64, r: f64, color: Rgb) {
        let u = self.u;
        self.paint((x - r, x + r), (y - r, y + r), color, |px, py| 0.5 + r * u - f64::hypot(px - x * u, py - y * u));
    }
    /// A slider's line, with round ends.
    fn track(&mut self, a: f64, b: f64, y: f64, color: Rgb) {
        let u = self.u;
        self.paint((a, b), (y - 2.0, y + 2.0), color, |px, py| 0.5 + 2.0 * u - f64::hypot(px - px.clamp((a + 2.0) * u, (b - 2.0).max(a + 2.0) * u), py - y * u));
    }
    /// A filled shape given in a 24 x 24 box, drawn `size` big around (x, y).
    fn shape(&mut self, points: &[(f64, f64)], x: f64, y: f64, size: f64, color: Rgb) {
        let k = size / 24.0 * self.u;
        let at: Vec<(f64, f64)> = points.iter().map(|p| (x * self.u + (p.0 - 12.0) * k, y * self.u + (p.1 - 12.0) * k)).collect();
        let inside = |px: f64, py: f64| (0..at.len()).fold(false, |odd, i| {
            let (a, b) = (at[i], at[(i + 1) % at.len()]);
            odd ^ ((a.1 > py) != (b.1 > py) && px < (b.0 - a.0) * (py - a.1) / (b.1 - a.1) + a.0)
        });
        let r = size / 2.0;
        // 16 looks per pixel, for smooth edges
        self.paint((x - r, x + r), (y - r, y + r), color, |px, py| (0..16).filter(|i| inside(px - 0.375 + (i % 4) as f64 * 0.25, py - 0.375 + (i / 4) as f64 * 0.25)).count() as f64 / 16.0);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parts_are_where_they_are_drawn() {
        let all = Shown { buttons: true, time: true, volume: true };
        for k in [0.85, 2.0] {
            let p = Panel::new(all, k).unwrap();
            let at = |x: f64, y: f64| p.part_at((x * k) as i32, (y * k) as i32);
            for (part, x) in BUTTONS { assert!(at(13.0 + x, p.tops.0 + 28.0) == Some(part)); }
            for part in [Part::Seek, Part::Volume] {
                let (a, b, y) = p.slider(part);
                assert!(at((a + b) / 2.0, y) == Some(part));
                assert!((p.along(part, ((a + b) / 2.0 * k) as i32) - 0.5).abs() < 0.02);
            }
            assert!(at(3.0, 3.0).is_none());
        }
        let bars_only = Panel::new(Shown::default(), 1.0).unwrap();
        assert!(bars_only.canvas.w < 125 && (0..bars_only.canvas.w).all(|x| (0..bars_only.canvas.h).all(|y| bars_only.part_at(x, y).is_none())));
    }

    #[test]
    fn redraws_only_changes() {
        let c = Colors { bg: [13; 3], fg: [255; 3], dim: [138; 3], line: [42; 3], accent: [215, 25, 33] };
        let mut p = Panel::new(Shown { buttons: true, time: true, volume: true }, 1.0).unwrap();
        let (song, mut heard) = (Song::default(), Heard::default());
        assert!(p.draw(&song, &heard, &c) && !p.draw(&song, &heard, &c));
        heard.bars[0] = 1.0;
        assert!(p.draw(&song, &heard, &c));
        assert!(p.canvas.pixels().iter().all(|p| (0..3).all(|i| p >> (i * 8) & 255 <= p >> 24)));
    }
}
