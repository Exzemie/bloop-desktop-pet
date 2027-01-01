//! Bloop's own pointer: glides to where it is about to click, so the user can see it coming. The looks are the SVGs in pointer.js.
use crate::{canvas::Canvas, gdip::{Path, Pen, CLEAR}, hands::overlay};
use serde_json::Value;
use std::{mem::zeroed, ptr::null_mut, sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender}, time::{Duration, Instant}};
use windows_sys::Win32::{Foundation::{HWND, POINT}, UI::WindowsAndMessaging::*};

pub struct Pointer(Sender<Value>);
impl Pointer {
    pub fn start() -> Self {
        let (tx, rx) = channel();
        std::thread::spawn(move || run(rx));
        Pointer(tx)
    }
    pub fn tell(&self, json: &str) { if let Ok(v) = serde_json::from_str(json) { let _ = self.0.send(v); } }
}

/// Room around the spot for the rings, in CSS pixels.
const ROOM: f64 = 32.0;

struct Drawn {
    win: HWND,
    /// The pointer and its tag; rings are drawn over a copy of it.
    base: Option<(Canvas, Value, bool)>,
    from: (f64, f64),
    to: (f64, f64),
    left_at: Instant,
    glide: f64,
    down: bool,
    /// Opacity when it last began to appear or go, and which of the two.
    fade: (f64, Instant, bool),
    ring: Option<Instant>,
    mark: Option<Instant>,
}

fn run(rx: Receiver<Value>) {
    let now = Instant::now();
    let mut d = Drawn { win: overlay("BloopPointer"), base: None, from: (0.0, 0.0), to: (0.0, 0.0), left_at: now, glide: 1.0, down: false, fade: (0.0, now, false), ring: None, mark: None };
    let mut wait = 500;
    loop {
        match rx.recv_timeout(Duration::from_millis(wait)) {
            Ok(v) => { d.told(v); while let Ok(v) = rx.try_recv() { d.told(v); } }
            Err(RecvTimeoutError::Disconnected) => return,
            _ if wait == 500 => { d.pump(); continue; }
            _ => {}
        }
        d.pump();
        wait = d.draw();
    }
}

impl Drawn {
    fn pump(&self) { unsafe { let mut m: MSG = zeroed(); while PeekMessageW(&mut m, null_mut(), 0, 0, PM_REMOVE) != 0 { DispatchMessageW(&m); } } }
    fn opacity(&self) -> f64 { let t = self.fade.1.elapsed().as_secs_f64() / 0.25; if self.fade.2 { (self.fade.0 + t).min(1.0) } else { (self.fade.0 - t).max(0.0) } }
    fn place(&self) -> (f64, f64) {
        let t = ease(self.left_at.elapsed().as_secs_f64() * 1000.0 / self.glide);
        (self.from.0 + (self.to.0 - self.from.0) * t, self.from.1 + (self.to.1 - self.from.1) * t)
    }
    fn show(&mut self, on: bool) { if self.fade.2 != on { self.fade = (self.opacity(), Instant::now(), on); } }

    fn told(&mut self, v: Value) {
        match v["op"].as_str() {
            Some("ring") => self.ring = Some(Instant::now()),
            Some("mark") => self.mark = Some(Instant::now()),
            Some("hide") => { self.show(false); self.mark = None; self.down = false; }
            Some("draw") => {
                let to = (v["x"].as_f64().unwrap_or(0.0), v["y"].as_f64().unwrap_or(0.0));
                self.from = if self.base.is_some() { self.place() } else { to }; // the first time it appears right there
                (self.to, self.left_at, self.glide) = (to, Instant::now(), v["ms"].as_f64().unwrap_or(380.0).max(1.0));
                self.mark = None;
                self.down = v["act"] == "down";
                self.show(true);
                unsafe { SetWindowPos(self.win, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_NOREDRAW); }
                let look = v["look"].clone();
                if self.base.as_ref().is_none_or(|b| b.1 != look || b.2 != self.down) { self.base = base(&look, self.down).map(|c| (c, look, self.down)); }
            }
            _ => {}
        }
    }

    /// Draws one frame. Answers how many ms until the next one is due: 500 when nothing moves.
    fn draw(&mut self) -> u64 {
        let (opacity, at) = (self.opacity(), self.place());
        if self.ring.is_some_and(|r| r.elapsed().as_millis() > 500) { self.ring = None; }
        let Some((base, look, _)) = &mut self.base else { return 500 };
        if opacity == 0.0 && !self.fade.2 { unsafe { ShowWindow(self.win, SW_HIDE); } return 500; }
        let k = look["k"].as_f64().unwrap_or(1.0);
        let to = POINT { x: (at.0 - ROOM * k).round() as i32, y: (at.1 - ROOM * k).round() as i32 };
        let color = color(look["color"].as_str().unwrap_or("")).unwrap_or(0xffd7_1921);
        if self.ring.is_some() || self.mark.is_some() {
            if let Some(mut c) = Canvas::new(base.w, base.h) {
                c.pixels().copy_from_slice(base.pixels());
                let pen = Pen::on(&mut c, CLEAR);
                let circle = |r: f64, size: f64, fade: f64| {
                    pen.zoom(k * size, ROOM * k, ROOM * k);
                    pen.shape(&Path::oval(0.0, 0.0, r, r), None, Some((see_through(color, fade), 3.0)));
                };
                if let Some(r) = self.ring { let t = 1.0 - (1.0 - r.elapsed().as_secs_f64() / 0.5).max(0.0).powi(2); circle(14.5, 0.3 + 1.4 * t, 0.95 * (1.0 - t)); }
                if let Some(m) = self.mark { let t = (1.0 - (m.elapsed().as_secs_f64() * std::f64::consts::TAU).cos()) / 2.0; circle(19.5, 1.0 + 0.25 * t, 1.0 - 0.45 * t); }
                drop(pen);
                c.show(self.win, to, opacity);
            }
        } else { base.show(self.win, to, opacity); }
        unsafe { ShowWindow(self.win, SW_SHOWNOACTIVATE); }
        if self.ring.is_some() || self.left_at.elapsed().as_secs_f64() * 1000.0 < self.glide || self.fade.1.elapsed().as_millis() < 270 { 15 }
        else if self.mark.is_some() { 80 } // the slow pulse while it thinks
        else { 500 }
    }
}

/// cubic-bezier(.3,.7,.2,1), like the page used: quick at first, then settling.
fn ease(t: f64) -> f64 {
    if t >= 1.0 { return 1.0; }
    let curve = |a: f64, b: f64, s: f64| 3.0 * a * s * (1.0 - s).powi(2) + 3.0 * b * s * s * (1.0 - s) + s.powi(3);
    let (mut lo, mut hi) = (0.0, 1.0);
    for _ in 0..20 { let mid = (lo + hi) / 2.0; if curve(0.3, 0.2, mid) < t { lo = mid } else { hi = mid } }
    curve(0.7, 1.0, lo)
}

fn see_through(c: u32, by: f64) -> u32 { c & 0xff_ffff | (((c >> 24) as f64 * by).round() as u32) << 24 }
fn color(s: &str) -> Option<u32> {
    let hex = s.strip_prefix('#')?;
    let long: String = if hex.len() == 3 { hex.chars().flat_map(|c| [c, c]).collect() } else { hex.into() };
    Some(0xff00_0000 | u32::from_str_radix(&long, 16).ok().filter(|_| long.len() == 6)?)
}

struct Shape { path: Path, fill: Option<u32>, line: Option<(u32, f64)> }
/// The shapes of a small SVG: path, circle, ellipse, and groups that hand their attributes down.
fn shapes(svg: &str) -> Vec<Shape> {
    let (mut out, mut around) = (vec![], vec![vec![]]);
    for tag in svg.split('<').skip(1).filter_map(|t| t.split('>').next()) {
        let (name, rest) = tag.split_once(' ').unwrap_or((tag, ""));
        if name == "/g" { if around.len() > 1 { around.pop(); } continue; }
        let mut has: Vec<(String, String)> = around.last().cloned().unwrap_or_default();
        let mut parts = rest.split('"');
        while let (Some(k), Some(v)) = (parts.next(), parts.next()) { has.push((k.trim().trim_end_matches('=').into(), v.into())); }
        if name == "g" { around.push(has); continue; }
        let get = |k: &str| has.iter().rev().find(|a| a.0 == k).map(|a| a.1.as_str());
        let num = |k: &str| get(k).and_then(|v| v.parse::<f64>().ok());
        let path = match name {
            "path" => Path::svg(get("d").unwrap_or("")),
            "circle" | "ellipse" => { let r = num("r").unwrap_or(0.0); Path::oval(num("cx").unwrap_or(0.0), num("cy").unwrap_or(0.0), num("rx").unwrap_or(r), num("ry").unwrap_or(r)) }
            _ => continue,
        };
        let paint = |k: &str| get(k).and_then(color).map(|c| see_through(c, num("opacity").unwrap_or(1.0)));
        out.push(Shape { path, fill: paint("fill"), line: paint("stroke").map(|c| (c, num("stroke-width").unwrap_or(1.0))) });
    }
    out
}

/// The pointer with its tag, with the spot it points at ROOM from the left and top.
fn base(look: &Value, down: bool) -> Option<Canvas> {
    let num = |k: &str| look[k].as_f64().unwrap_or(0.0);
    let (k, w, h) = (look["k"].as_f64().unwrap_or(1.0), num("w"), num("h"));
    let text = look["text"].as_str().unwrap_or("Bloop");
    let mut probe = Canvas::new(1, 1)?;
    let long = Pen::on(&mut probe, CLEAR).text(text, 11.0, 0.0, 0.0, None).ceil() + 12.0;
    let (tag_x, tag_y) = (num("tagX"), num("tagY"));
    let size = |a: f64, b: f64| ((ROOM + a.max(b).max(ROOM) + 6.0) * k).ceil() as i32;
    let mut c = Canvas::new(size(w - num("x"), tag_x + long), size(h - num("y"), tag_y + 17.0))?;
    let pen = Pen::on(&mut c, CLEAR);
    let drawing = shapes(look["svg"].as_str().unwrap_or(""));
    // pressed: a little smaller, around the middle of the drawing
    let s = if down { 0.86 } else { 1.0 };
    let place = |dy: f64| { pen.zoom(k, ROOM * k, ROOM * k); pen.shift(w / 2.0 - num("x"), h / 2.0 - num("y") + dy); };
    let paint = |dy: f64, shadow: Option<f64>| {
        for d in &drawing {
            place(dy);
            pen.grow(s);
            pen.shift(-w / 2.0, -h / 2.0);
            match shadow {
                Some(more) => { let dark = 0x1a00_0000; pen.shape(&d.path, d.fill.map(|_| dark), Some((dark, d.line.map_or(0.0, |l| l.1) + more))); }
                None => pen.shape(&d.path, d.fill, d.line),
            }
        }
    };
    for more in [0.5, 2.5, 4.5] { paint(2.0, Some(more)); }
    paint(0.0, None);
    pen.zoom(k, ROOM * k, ROOM * k);
    pen.shape(&Path::pill(tag_x, tag_y, long, 17.0, 8.0), color(look["color"].as_str().unwrap_or("")), None);
    pen.text(text, 11.0, tag_x + 6.0, tag_y + 0.8, Some(0xffff_ffff));
    drop(pen);
    Some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_the_looks() {
        crate::gdip::start();
        let s = shapes(r##"<g fill="#d71921" stroke="#fff" stroke-width="2.5"><circle cx="7" cy="13" r="4.2"/><path d="M3 2 L3 32 Z"/></g><ellipse cx="1" cy="1" rx="3" ry="1.8" fill="#fff" opacity=".45"/><path d="M16 1 V8 M1 16 H8" fill="none" stroke="#000"/>"##);
        assert_eq!(s.len(), 4);
        assert!(s[1].fill == Some(0xffd7_1921) && s[1].line == Some((0xffff_ffff, 2.5)));
        assert!(s[2].fill == Some(0x73ff_ffff) && s[2].line.is_none());
        assert!(s[3].fill.is_none() && s[3].line == Some((0xff00_0000, 1.0)));
    }

    #[test]
    fn glides_and_settles() {
        assert!(ease(0.0) < 0.001 && ease(0.3) > 0.6 && ease(1.0) == 1.0);
        assert!((1..20).all(|i| ease(i as f64 / 20.0) >= ease((i - 1) as f64 / 20.0)));
    }
}
