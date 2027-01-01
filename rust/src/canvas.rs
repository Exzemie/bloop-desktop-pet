//! Pixels for a see-through window, and the speech bubble drawn with them.
use crate::wide;
use std::{mem::zeroed, ptr::null_mut};
use windows_sys::Win32::{Foundation::*, Graphics::Gdi::*, UI::WindowsAndMessaging::*};

pub struct Canvas { pub dc: HDC, bmp: HBITMAP, old: HGDIOBJ, px: *mut u32, pub w: i32, pub h: i32 }

impl Canvas {
    pub fn new(w: i32, h: i32) -> Option<Self> {
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = w;
            info.bmiHeader.biHeight = -h; // top row first
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            let mut bits = null_mut();
            let bmp = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            if bmp.is_null() { DeleteDC(dc); return None; }
            Some(Canvas { dc, bmp, old: SelectObject(dc, bmp), px: bits.cast(), w, h })
        }
    }

    pub fn pixels(&mut self) -> &mut [u32] {
        unsafe { GdiFlush(); std::slice::from_raw_parts_mut(self.px, (self.w * self.h) as usize) }
    }

    /// Puts the pixels on the screen with the window's top left corner at `to`.
    pub fn show(&self, win: HWND, to: POINT, opacity: f64) -> bool {
        let blend = BLENDFUNCTION { BlendOp: AC_SRC_OVER as u8, BlendFlags: 0, SourceConstantAlpha: (opacity * 255.0) as u8, AlphaFormat: AC_SRC_ALPHA as u8 };
        unsafe { UpdateLayeredWindow(win, null_mut(), &to, &SIZE { cx: self.w, cy: self.h }, self.dc, &POINT { x: 0, y: 0 }, 0, &blend, ULW_ALPHA) != 0 }
    }
}
impl Drop for Canvas {
    fn drop(&mut self) { unsafe { SelectObject(self.dc, self.old); DeleteObject(self.bmp); DeleteDC(self.dc); } }
}

pub type Rgb = [u8; 3];
pub struct Colors { pub bg: Rgb, pub fg: Rgb, pub dim: Rgb, pub line: Rgb, pub accent: Rgb }

pub fn font(dc: HDC, px: f64) -> HFONT {
    // the first of the page's fonts that this PC has
    for name in ["Cascadia Mono", "Consolas"] {
        unsafe {
            let f = CreateFontW(-px.round() as i32, 0, 0, 0, 400, 0, 0, 0, DEFAULT_CHARSET as u32, 0, 0, ANTIALIASED_QUALITY as u32, 0, wide(name).as_ptr());
            let old = SelectObject(dc, f);
            let mut face = [0u16; 32];
            GetTextFaceW(dc, 32, face.as_mut_ptr());
            SelectObject(dc, old);
            if String::from_utf16_lossy(&face).trim_end_matches('\0') == name || name == "Consolas" { return f; }
            DeleteObject(f);
        }
    }
    null_mut()
}

/// How much of the pixel at (x, y) a rounded box of w x h covers, 0..1.
pub fn cover(x: i32, y: i32, w: f64, h: f64, inset: f64, radius: f64) -> f64 {
    let (hw, hh) = (w / 2.0 - inset, h / 2.0 - inset);
    let r = (radius - inset).min(hw).min(hh);
    let (qx, qy) = ((x as f64 + 0.5 - w / 2.0).abs() - hw + r, (y as f64 + 0.5 - h / 2.0).abs() - hh + r);
    (0.5 - (f64::hypot(qx.max(0.0), qy.max(0.0)) + qx.max(qy).min(0.0) - r)).clamp(0.0, 1.0)
}

/// The bubble, like #bubble in style.css. `k`: screen scaling.
pub fn bubble(text: &str, k: f64, c: &Colors) -> Option<Canvas> {
    let px = |v: f64| (v * k).round() as i32;
    let (pad_x, top, label_h) = (px(17.0), px(9.0), px(15.0));
    let body: Vec<u16> = text.encode_utf16().collect();
    let label: Vec<u16> = "\u{25CF}  BLOOP".encode_utf16().collect();
    let flags = DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL;
    unsafe {
        let probe = Canvas::new(1, 1)?;
        let (big, small) = (font(probe.dc, 12.0 * k), font(probe.dc, 8.0 * k));
        let old = SelectObject(probe.dc, big);
        let mut need = RECT { left: 0, top: 0, right: px(330.0) - 2 * pad_x, bottom: 0 };
        DrawTextW(probe.dc, body.as_ptr(), body.len() as i32, &mut need, flags | DT_CALCRECT);
        SelectObject(probe.dc, old);
        let (w, h) = (need.right.max(px(62.0)) + 2 * pad_x, need.bottom.min(px(206.0)) + top + label_h + px(11.0));
        let made = Canvas::new(w, h).map(|mut cv| {
            // GDI writes no alpha: draw white on black, read how much of each pixel the letters cover, then mix the colours here
            SetBkMode(cv.dc, TRANSPARENT as i32);
            SetTextColor(cv.dc, 0xff_ffff);
            let old = SelectObject(cv.dc, small);
            SetTextCharacterExtra(cv.dc, px(1.8));
            let mut at = RECT { left: pad_x, top, right: w, bottom: top + label_h };
            DrawTextW(cv.dc, label.as_ptr(), label.len() as i32, &mut at, DT_SINGLELINE | DT_NOPREFIX);
            SetTextCharacterExtra(cv.dc, 0);
            SelectObject(cv.dc, big);
            let mut at = RECT { left: pad_x, top: top + label_h, right: pad_x + need.right, bottom: h - px(9.0) };
            DrawTextW(cv.dc, body.as_ptr(), body.len() as i32, &mut at, flags);
            SelectObject(cv.dc, old);
            let split = top + label_h;
            for (i, p) in cv.pixels().iter_mut().enumerate() {
                let (x, y) = (i as i32 % w, i as i32 / w);
                let ink = (*p >> 8 & 255) as f64 / 255.0;
                let (outer, inner) = (cover(x, y, w as f64, h as f64, 0.0, 22.0 * k), cover(x, y, w as f64, h as f64, k.max(1.0), 22.0 * k));
                let pen = if y < split { c.dim } else { c.fg };
                let ch = |n: usize| {
                    let paper = c.bg[n] as f64 + (pen[n] as f64 - c.bg[n] as f64) * ink;
                    ((c.line[n] as f64 + (paper - c.line[n] as f64) * inner) * outer).round() as u32
                };
                *p = (outer * 255.0).round() as u32 * 0x100_0000 | ch(0) << 16 | ch(1) << 8 | ch(2);
            }
            cv
        });
        DeleteObject(big);
        DeleteObject(small);
        made
    }
}

/// The pinned note, like #pin in style.css: the bubble's colours the other way round, a dot, two lines at most.
pub fn pin(text: &str, k: f64, c: &Colors) -> Option<Canvas> {
    let px = |v: f64| (v * k).round() as i32;
    let (left, right, top) = (px(26.0), px(14.0), px(6.0));
    let words: Vec<u16> = text.encode_utf16().collect();
    let flags = DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL | DT_END_ELLIPSIS;
    unsafe {
        let probe = Canvas::new(1, 1)?;
        let f = font(probe.dc, 12.0 * k);
        let old = SelectObject(probe.dc, f);
        let mut need = RECT { left: 0, top: 0, right: px(220.0) - left - right, bottom: 0 };
        DrawTextW(probe.dc, words.as_ptr(), words.len() as i32, &mut need, flags | DT_CALCRECT);
        SelectObject(probe.dc, old);
        let (w, h) = (need.right.min(px(220.0) - left - right) + left + right, need.bottom.min(px(36.0)) + 2 * top);
        let made = Canvas::new(w, h).map(|mut cv| {
            SetBkMode(cv.dc, TRANSPARENT as i32);
            SetTextColor(cv.dc, 0xff_ffff);
            let old = SelectObject(cv.dc, f);
            let mut at = RECT { left, top, right: w - right, bottom: h - top + px(1.0) };
            DrawTextW(cv.dc, words.as_ptr(), words.len() as i32, &mut at, flags);
            SelectObject(cv.dc, old);
            let dot = 6.0 * k;
            for (i, p) in cv.pixels().iter_mut().enumerate() {
                let (x, y) = (i as i32 % w, i as i32 / w);
                let ink = (*p >> 8 & 255) as f64 / 255.0;
                let all = cover(x, y, w as f64, h as f64, 0.0, 22.0 * k);
                let spot = cover(x - px(11.0), y - px(12.0), dot, dot, 0.0, dot / 2.0);
                let ch = |n: usize| {
                    let paper = c.fg[n] as f64 + (c.bg[n] as f64 - c.fg[n] as f64) * ink;
                    ((paper + (c.accent[n] as f64 - paper) * spot) * all).round() as u32
                };
                *p = (all * 255.0).round() as u32 * 0x100_0000 | ch(0) << 16 | ch(1) << 8 | ch(2);
            }
            cv
        });
        DeleteObject(f);
        made
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bubble_fits_its_words() {
        let c = Colors { bg: [13, 13, 13], fg: [255; 3], dim: [138; 3], line: [42; 3], accent: [215, 25, 33] };
        let mut short = bubble("Hi!", 1.0, &c).unwrap();
        let long = bubble(&"stretch with me ".repeat(8), 2.0, &c).unwrap();
        assert!(short.w < 120 && long.w <= 660 && long.h > 2 * short.h, "{}x{} {}x{}", short.w, short.h, long.w, long.h);
        let (w, h) = (short.w as usize, short.h as usize);
        let px = short.pixels();
        assert_eq!(px[0], 0, "round corners");
        assert_eq!(px[h / 2 * w + 8], 0xff0d0d0d, "solid inside");
        assert!(px.iter().any(|p| p & 255 > 200), "words are drawn");
        assert!(px.iter().all(|p| p & 255 <= p >> 24), "colours never exceed their alpha");
        let mut note = pin(&"call the dentist back ".repeat(6), 2.0, &c).unwrap();
        assert!(note.w <= 440 && note.h <= 96, "{}x{}", note.w, note.h);
        let at = (30 * note.w + 28) as usize;
        assert_eq!(note.pixels()[at], 0xffd71921, "the dot");
    }
}
