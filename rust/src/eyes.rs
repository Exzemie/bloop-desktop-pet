//! What Bloop sees while it works: the list of things that can be clicked, and pictures of the screen.
use crate::{canvas::Canvas, gdip::{self, Path, Pen}, hands::{automation, b64, cloaked, frame, owner, root, style, tidy, Ask, Res}};
use serde_json::{json, Value};
use std::{mem::zeroed, ptr::null_mut, thread::sleep, time::{Duration, Instant}};
use windows::Win32::{System::Variant::VARIANT, UI::Accessibility::*};
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*, Storage::Xps::PrintWindow, UI::WindowsAndMessaging::*};

/// UI Automation's numbers for the kinds of control Bloop lists or presses, and the names control.js knows them by.
pub const KINDS: [(i32, &str); 15] = [(50000, "Button"), (50004, "Edit"), (50005, "Hyperlink"), (50011, "MenuItem"), (50007, "ListItem"), (50002, "CheckBox"), (50013, "RadioButton"),
    (50003, "ComboBox"), (50019, "TabItem"), (50024, "TreeItem"), (50031, "SplitButton"), (50029, "DataItem"), (50015, "Slider"), (50006, "Image"), (50030, "Document")];

fn shown(h: HWND) -> bool { unsafe { IsWindowVisible(h) != 0 && IsIconic(h) == 0 } }
fn below(h: HWND) -> HWND { unsafe { GetWindow(h, GW_HWNDNEXT) } }
/// The window the user is working in: the one in front, or when that is Bloop's own, the top-most normal one. Skips
/// always-on-top overlays such as picture-in-picture videos.
fn target(skip: u32) -> Option<HWND> {
    let ok = |h: HWND| unsafe {
        let mut r: RECT = zeroed();
        !h.is_null() && shown(h) && GetWindowTextLengthW(h) > 0 && style(h) & WS_EX_TOOLWINDOW == 0 && !cloaked(h) && owner(h) != skip
            && GetWindowRect(h, &mut r) != 0 && r.right - r.left >= 120 && r.bottom - r.top >= 80
    };
    let front = unsafe { GetForegroundWindow() };
    if ok(front) { return Some(front); }
    let mut h = unsafe { GetTopWindow(null_mut()) };
    while !h.is_null() {
        if style(h) & WS_EX_TOPMOST == 0 && ok(h) { return Some(h); }
        h = below(h);
    }
    None
}
/// Another window (not Bloop's own, not a click-through overlay) lies over part of this one.
fn covered(t: HWND, skip: u32) -> bool {
    let a = frame(t);
    let mut h = unsafe { GetTopWindow(null_mut()) };
    while !h.is_null() && h != t {
        if shown(h) && style(h) & WS_EX_TRANSPARENT == 0 && !cloaked(h) && owner(h) != skip {
            let b = frame(h);
            if b.left < a.right && b.right > a.left && b.top < a.bottom && b.bottom > a.top && (b.right - b.left) * (b.bottom - b.top) > 400 { return true; }
        }
        h = below(h);
    }
    false
}

/// What can be clicked in a window, read through UI Automation: visible, enabled controls in page order, at most 250, and up
/// to 150 named pictures. `keep`: the window this task works in, while it is still open. parseElements in control.js reads this.
pub fn elements(keep: HWND, skip: u32) -> Res<String> {
    let Some(h) = (if !keep.is_null() && unsafe { IsWindow(keep) } != 0 && shown(keep) { Some(keep) } else { target(skip) }) else { return Ok(String::new()) };
    let ui = automation()?;
    let top = root(&ui, h)?;
    let list = || -> windows::core::Result<String> {
        unsafe {
            let r = frame(h);
            let mut out = format!("W\t{}\t{}\t{}\t{}\t{}\t{}\t{}", r.left, r.top, r.right, r.bottom, h as isize, covered(h, skip) as u8, tidy(&top.CurrentName().unwrap_or_default()));
            let kinds = &KINDS[..14]; // a page itself is not something to click
            let any: Vec<_> = kinds.iter().map(|k| ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(k.0)).ok()).collect();
            let seen = ui.CreatePropertyCondition(UIA_IsOffscreenPropertyId, &VARIANT::from(false))?;
            let cond = ui.CreateAndCondition(&ui.CreateOrConditionFromNativeArray(&any)?, &seen)?;
            let cache = ui.CreateCacheRequest()?;
            for p in [UIA_NamePropertyId, UIA_ControlTypePropertyId, UIA_BoundingRectanglePropertyId, UIA_IsEnabledPropertyId] { cache.AddProperty(p)?; }
            cache.SetAutomationElementMode(AutomationElementMode_None)?;
            let all = top.FindAllBuildCache(TreeScope_Descendants, &cond, &cache)?;
            let (mut n, mut pictures) = (0, 0);
            for e in (0..all.Length()?).filter_map(|i| all.GetElement(i).ok()) {
                let b = e.CachedBoundingRectangle()?;
                if b.right - b.left < 4 || b.bottom - b.top < 4 || !e.CachedIsEnabled()?.as_bool() { continue; }
                let name: String = tidy(&e.CachedName().unwrap_or_default()).chars().take(50).collect();
                let id = e.CachedControlType()?.0;
                let Some(kind) = kinds.iter().find(|k| k.0 == id) else { continue };
                if kind.1 == "Image" { pictures += 1; if name.is_empty() || pictures > 150 { continue; } } else { n += 1; }
                out += &format!("\nE\t{}\t{name}\t{}\t{}\t{}\t{}", kind.1, b.left, b.top, b.right - b.left, b.bottom - b.top);
                if n >= 250 { break; }
            }
            Ok(out)
        }
    };
    list().map_err(|e| e.message())
}

// ---- pictures ----

const TINY: (usize, usize) = (96, 60);
type Thumb = Vec<[u8; 3]>;
/// A tiny copy of a picture, to tell whether the screen is still changing. Looks at single spots rather than averages, so
/// that one typed letter still counts.
fn thumb(c: &mut Canvas) -> Thumb {
    let (w, h) = (c.w as usize, c.h as usize);
    let px = c.pixels();
    let spot = |x: usize, y: usize| px[y.min(h - 1) * w + x.min(w - 1)];
    (0..TINY.0 * TINY.1).map(|i| {
        let (x, y) = ((i % TINY.0 * 2 + 1) * w / (TINY.0 * 2), (i / TINY.0 * 2 + 1) * h / (TINY.1 * 2));
        let four = [spot(x.max(1) - 1, y.max(1) - 1), spot(x, y.max(1) - 1), spot(x.max(1) - 1, y), spot(x, y)];
        [16, 8, 0].map(|s| (four.iter().map(|p| p >> s & 255).sum::<u32>() / 4) as u8)
    }).collect()
}
/// Spots that changed clearly.
fn changed(a: &Thumb, b: &Thumb) -> usize { a.iter().zip(b).filter(|(a, b)| (0..3).map(|i| a[i].abs_diff(b[i]) as u32).sum::<u32>() > 60).count() }

fn screen(r: &RECT) -> Option<Canvas> {
    let c = Canvas::new(r.right - r.left, r.bottom - r.top)?;
    unsafe {
        let dc = GetDC(null_mut());
        let ok = BitBlt(c.dc, 0, 0, c.w, c.h, dc, r.left, r.top, SRCCOPY);
        ReleaseDC(null_mut(), dc);
        (ok != 0).then_some(c)
    }
}
/// After Bloop acts: wait until the screen has reacted and stopped changing (about 0.3 s on a quick app, up to 1.5 s for a page
/// that is loading). When nothing visibly changes it still waits 0.4 s. Under 0.5% (a caret, a clock) does not count.
fn settle(r: &RECT) -> Option<()> {
    let start = Instant::now();
    let (mut before, mut moved, mut still) = (thumb(&mut screen(r)?), false, 0);
    while start.elapsed().as_millis() < 1500 {
        sleep(Duration::from_millis(70));
        let now = thumb(&mut screen(r)?);
        if changed(&before, &now) > 28 { moved = true; still = 0; } else { still += 1; }
        before = now;
        if still >= 3 && (moved || start.elapsed().as_millis() >= 400) { break; }
    }
    Some(())
}

pub struct Eyes { seen: Option<(String, Thumb)> }
impl Eyes {
    pub fn new() -> Self { gdip::start(); Eyes { seen: None } }

    /// A picture of the screen at (B_X, B_Y). B_J is what capture-preload.js takes: w, h: the size positions are given in;
    /// region: the part to show, drawn pw x ph; settle: wait for the screen first; check: no picture, only how much changed since
    /// the last one of this region; mark: a ring where Bloop last clicked; tags: numbers to draw; overlay: the window Bloop works
    /// in, drawn on top although others cover it.
    pub fn look(&mut self, a: &Ask) -> Res<String> {
        let o: Value = serde_json::from_str(a.text("B_J")).map_err(|e| e.to_string())?;
        self.picture(&o, POINT { x: a.int("B_X"), y: a.int("B_Y") }).ok_or("The screen could not be captured.".into())
    }
    fn picture(&mut self, o: &Value, on: POINT) -> Option<String> {
        let num = |v: &Value, k: &str| v[k].as_f64();
        let mut m: MONITORINFO = unsafe { zeroed() };
        m.cbSize = size_of::<MONITORINFO>() as u32;
        if unsafe { GetMonitorInfoW(MonitorFromPoint(on, MONITOR_DEFAULTTONEAREST), &mut m) } == 0 { return None; }
        let m = m.rcMonitor;
        let region = &o["region"];
        let (rx, ry, rw, rh) = (num(region, "x")?, num(region, "y")?, num(region, "w")?.max(1.0), num(region, "h")?.max(1.0));
        let (sx, sy) = ((m.right - m.left) as f64 / num(o, "w")?, (m.bottom - m.top) as f64 / num(o, "h")?);
        let left = (m.left + (rx * sx).round() as i32).clamp(m.left, m.right - 1);
        let top = (m.top + (ry * sy).round() as i32).clamp(m.top, m.bottom - 1);
        let part = RECT { left, top, right: (left + (rw * sx).round() as i32).clamp(left + 1, m.right), bottom: (top + (rh * sy).round() as i32).clamp(top + 1, m.bottom) };
        if o["settle"] == true { settle(&part)?; }

        let (pw, ph) = (num(o, "pw")?.clamp(1.0, 8000.0), num(o, "ph")?.clamp(1.0, 8000.0));
        let (kx, ky) = (pw / rw, ph / rh);
        let mut out = Canvas::new(pw as i32, ph as i32)?;
        let mut from = screen(&part)?;
        {
            let all = (0.0, 0.0, from.w as f64, from.h as f64);
            gdip::resize(&mut out, &mut from, all, (0.0, 0.0, pw, ph));
            if let Some(h) = num(&o["overlay"], "hwnd") {
                let w = &o["overlay"];
                if let Some((mut c, inner)) = window(h as isize as HWND) { gdip::resize(&mut out, &mut c, inner, ((num(w, "x")? - rx) * kx, (num(w, "y")? - ry) * ky, num(w, "w")? * kx, num(w, "h")? * ky)); }
            }
        }
        // measured on the finished picture, so in the background the user's own windows do not count as a change
        let (now, key) = (thumb(&mut out), region.to_string());
        let diff = self.seen.as_ref().filter(|s| s.0 == key).map(|s| changed(&s.1, &now) as f64 / now.len() as f64);
        if o["check"] == true { return Some(json!({ "changed": diff }).to_string()); }
        let black = now.iter().all(|p| p.iter().all(|c| *c < 4)); // a locked or switched-off screen
        self.seen = Some((key, now));

        let pen = Pen::on(&mut out, gdip::OPAQUE);
        let mark = num(&o["mark"], "x").zip(num(&o["mark"], "y"));
        if let Some((x, y)) = mark {
            let ring = Path::oval((x - rx) * kx, (y - ry) * ky, 9.0, 9.0);
            pen.shape(&ring, None, Some((0xffff_ffff, 4.0)));
            pen.shape(&ring, None, Some((0xffff_1a1a, 2.0)));
        }
        let px = if pw < 700.0 { 9.0 } else { 11.0 }; // smaller on light pictures, where the tags would hide more
        for t in o["tags"].as_array().into_iter().flatten() {
            let (Some(x), Some(y)) = (num(t, "x"), num(t, "y")) else { continue };
            let (x, y) = ((x - rx) * kx, (y - ry) * ky);
            if x < -4.0 || y < -4.0 || x > pw || y > ph { continue; }
            let label = t["n"].to_string();
            let (w, h) = (pen.text(&label, px, 0.0, 0.0, None).ceil() + 5.0, px + 2.0);
            let (x, y) = (x.min(pw - w).max(0.0).round(), y.min(ph - h).max(0.0).round());
            pen.shape(&Path::square(x + 0.5, y + 0.5, w - 1.0, h - 1.0), Some(0xffff_d400), Some((0xff00_0000, 1.0)));
            pen.text(&label, px, x + 2.5, y - px * 0.13, Some(0xff00_0000));
        }
        Some(json!({ "changed": diff, "marked": mark.is_some(), "black": black, "b64": b64(&pen.jpeg(70)?) }).to_string())
    }
}

/// A window as Windows draws it even while others cover it, and its visible part without the invisible borders.
fn window(h: HWND) -> Option<(Canvas, (f64, f64, f64, f64))> {
    unsafe {
        let mut r: RECT = zeroed();
        if GetWindowRect(h, &mut r) == 0 { return None; }
        let f = frame(h);
        let c = Canvas::new(r.right - r.left, r.bottom - r.top)?;
        const WHOLE: u32 = 2; // PW_RENDERFULLCONTENT: also what the graphics card draws
        (PrintWindow(h, c.dc, WHOLE) != 0).then_some((c, ((f.left - r.left) as f64, (f.top - r.top) as f64, (f.right - f.left) as f64, (f.bottom - f.top) as f64)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn small_changes_are_told_from_big_ones() {
        let mut a = Canvas::new(300, 200).unwrap();
        a.pixels().fill(0x202020);
        let before = thumb(&mut a);
        for y in 0..20 { for x in 0..300 { a.pixels()[y * 300 + x] = 0xffffff; } }
        let share = changed(&before, &thumb(&mut a)) as f64 / before.len() as f64;
        assert!((share - 0.1).abs() < 0.02, "{share}");
    }

    #[test]
    fn makes_a_jpeg() {
        gdip::start();
        crate::audio::init();
        let mut c = Canvas::new(64, 48).unwrap();
        let pen = Pen::on(&mut c, gdip::OPAQUE);
        pen.shape(&Path::square(0.0, 0.0, 64.0, 48.0), Some(0xffff_d400), None);
        let j = pen.jpeg(70).unwrap();
        assert!(j.starts_with(&[0xff, 0xd8]) && j.ends_with(&[0xff, 0xd9]));
        drop(pen);
        assert_eq!(c.pixels()[24 * 64 + 32] & 0xffffff, 0xffd400);
    }
}
