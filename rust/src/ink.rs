//! Smooth shapes and text for the chat window, through Direct2D and DirectWrite (part of Windows). All sizes are CSS pixels.
use crate::canvas::Rgb;
use windows::{
    core::{w, Interface, Result, PCWSTR},
    Win32::{Graphics::{Direct2D::{Common::*, *}, DirectWrite::*, Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM, Imaging::*}, System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER}},
};
use windows_numerics::{Matrix3x2, Vector2};

/// Colors by what they are for, so a new theme needs no new layout.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum C { Bg, Fg, Dim, Line, Grid, Accent }
pub type Theme = [Rgb; 6];

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }
impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self { Rect { x, y, w, h } }
    pub fn has(&self, x: f32, y: f32) -> bool { x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h }
    fn d2d(&self) -> D2D_RECT_F { D2D_RECT_F { left: self.x, top: self.y, right: self.x + self.w, bottom: self.y + self.h } }
}

/// How a whole text looks. `tall`: height of a line, as a multiple of the size.
#[derive(Clone, Copy)]
pub struct Style { pub size: f32, pub tall: f32, pub spacing: f32, pub italic: bool, pub center: bool, pub one_line: bool }
pub const PLAIN: Style = Style { size: 12.5, tall: 1.5, spacing: 0.0, italic: false, center: false, one_line: false };

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Run { Plain, Bold, Code, /** the small red THINKING label */ Label }

pub struct Text { layout: IDWriteTextLayout, pub chars: Vec<u16>, code: Vec<(u32, u32)>, pub w: f32, pub h: f32 }

pub struct Ink {
    write: IDWriteFactory, draw: ID2D1Factory, rt: ID2D1RenderTarget,
    /// What was drawn last stays in here, so a small change only draws its own part again.
    page: IWICBitmap, w: i32, h: i32,
    /// A tile of the chat's background of small dots.
    paper: Option<ID2D1BitmapBrush>,
    brushes: Vec<ID2D1SolidColorBrush>, dash: ID2D1StrokeStyle,
    font: PCWSTR,
    /// The font's height above and below the line, for text of size 1.
    rise: (f32, f32),
}

fn color(c: Rgb, a: f32) -> D2D1_COLOR_F { D2D1_COLOR_F { r: c[0] as f32 / 255.0, g: c[1] as f32 / 255.0, b: c[2] as f32 / 255.0, a } }
fn at(x: f32, y: f32) -> Vector2 { Vector2 { X: x, Y: y } }
fn range(from: u32, len: u32) -> DWRITE_TEXT_RANGE { DWRITE_TEXT_RANGE { startPosition: from, length: len } }

impl Ink {
    /// `k`: screen scaling. `w`, `h`: screen pixels.
    pub fn new(theme: &Theme, k: f32, w: i32, h: i32) -> Result<Self> {
        unsafe {
            let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let draw: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            // drawn by the processor: a graphics card surface would cost far more memory than this small window is worth
            let (w, h) = (w.max(1), h.max(1));
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
            let page = wic.CreateBitmap(w as u32, h as u32, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
            let rt = draw.CreateWicBitmapRenderTarget(&page, &D2D1_RENDER_TARGET_PROPERTIES {
                r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0 * k, dpiY: 96.0 * k, ..Default::default()
            })?;
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE); // the window is see-through at its corners
            let brushes = theme.iter().map(|c| rt.CreateSolidColorBrush(&color(*c, 1.0), None)).collect::<Result<_>>()?;
            let dash = draw.CreateStrokeStyle(&D2D1_STROKE_STYLE_PROPERTIES { dashStyle: D2D1_DASH_STYLE_CUSTOM, miterLimit: 10.0, ..Default::default() }, Some(&[3.0, 3.0]))?;
            let mut fonts = None;
            write.GetSystemFontCollection(&mut fonts, false)?;
            let fonts = fonts.ok_or(windows::core::Error::empty())?;
            let (mut i, mut there) = (0, false.into());
            let mut font = w!("Cascadia Mono"); // the first of the page's fonts that this PC has
            fonts.FindFamilyName(font, &mut i, &mut there)?;
            if !there.as_bool() { font = w!("Consolas"); fonts.FindFamilyName(font, &mut i, &mut there)?; }
            let mut m = DWRITE_FONT_METRICS::default();
            fonts.GetFontFamily(i)?.GetFirstMatchingFont(DWRITE_FONT_WEIGHT_NORMAL, DWRITE_FONT_STRETCH_NORMAL, DWRITE_FONT_STYLE_NORMAL)?.GetMetrics(&mut m);
            let em = m.designUnitsPerEm as f32;
            Ok(Ink { write, draw, rt, page, w, h, paper: None, brushes, dash, font, rise: (m.ascent as f32 / em, m.descent as f32 / em) })
        }
    }
    pub fn recolor(&mut self, theme: &Theme) { self.paper = None; for (b, c) in self.brushes.iter().zip(theme) { unsafe { b.SetColor(&color(*c, 1.0)); } } }
    fn brush(&self, c: C) -> &ID2D1SolidColorBrush { &self.brushes[c as usize] }

    pub fn text(&self, runs: &[(&str, Run)], s: Style, width: f32) -> Result<Text> {
        let (mut chars, mut marks) = (vec![], vec![]);
        for (t, r) in runs {
            let from = chars.len() as u32;
            chars.extend(t.encode_utf16());
            marks.push((from, chars.len() as u32 - from, *r));
        }
        unsafe {
            let f = self.write.CreateTextFormat(self.font, None, DWRITE_FONT_WEIGHT_NORMAL, if s.italic { DWRITE_FONT_STYLE_ITALIC } else { DWRITE_FONT_STYLE_NORMAL }, DWRITE_FONT_STRETCH_NORMAL, s.size, w!(""))?;
            let line = s.size * s.tall;
            f.SetLineSpacing(DWRITE_LINE_SPACING_METHOD_UNIFORM, line, (line - (self.rise.0 + self.rise.1) * s.size) / 2.0 + self.rise.0 * s.size)?;
            f.SetWordWrapping(if s.one_line { DWRITE_WORD_WRAPPING_NO_WRAP } else { DWRITE_WORD_WRAPPING_EMERGENCY_BREAK })?;
            if s.center { f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?; }
            if s.one_line { f.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &self.write.CreateEllipsisTrimmingSign(&f)?)?; }
            let layout = self.write.CreateTextLayout(&chars, &f, width.max(1.0), 1e6)?;
            let more: IDWriteTextLayout1 = layout.cast()?;
            if s.spacing != 0.0 { more.SetCharacterSpacing(0.0, s.spacing, 0.0, range(0, chars.len() as u32))?; }
            let mut code = vec![];
            for (from, len, r) in marks {
                if len == 0 { continue; }
                match r {
                    Run::Plain => {}
                    Run::Bold => layout.SetFontWeight(DWRITE_FONT_WEIGHT_BOLD, range(from, len))?,
                    Run::Code => {
                        // room for the box around it
                        if len == 1 { more.SetCharacterSpacing(6.0, 6.0, 0.0, range(from, 1))?; }
                        else { more.SetCharacterSpacing(6.0, 0.0, 0.0, range(from, 1))?; more.SetCharacterSpacing(0.0, 6.0, 0.0, range(from + len - 1, 1))?; }
                        code.push((from, len));
                    }
                    Run::Label => {
                        layout.SetFontStyle(DWRITE_FONT_STYLE_NORMAL, range(from, len))?;
                        layout.SetFontSize(8.0, range(from, len))?;
                        more.SetCharacterSpacing(0.0, 1.6, 0.0, range(from, len))?;
                        layout.SetDrawingEffect(self.brush(C::Accent), range(from, len))?;
                    }
                }
            }
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m)?;
            let w = m.widthIncludingTrailingWhitespace.min(width).ceil();
            if !s.center && !s.one_line { layout.SetMaxWidth(w.max(1.0) + 0.5)?; }
            Ok(Text { layout, chars, code, w, h: if m.lineCount == 0 { line } else { m.height } })
        }
    }

    // ---- drawing, between begin() and end()

    pub fn begin(&self) { unsafe { self.rt.BeginDraw(); } }
    pub fn end(&self) -> Result<()> { unsafe { self.rt.EndDraw(None, None) } }
    /// Copies a part (in screen pixels) to the window.
    pub fn show(&self, dc: windows_sys::Win32::Graphics::Gdi::HDC, x: i32, y: i32, w: i32, h: i32) {
        use windows_sys::Win32::Graphics::Gdi::*;
        let (x, y) = (x.max(0), y.max(0));
        let (w, h) = (w.min(self.w - x), h.min(self.h - y));
        if w <= 0 || h <= 0 { return; }
        unsafe {
            let Ok(lock) = self.page.Lock(&WICRect { X: 0, Y: y, Width: self.w, Height: h }, WICBitmapLockRead.0 as u32) else { return };
            let (mut len, mut px) = (0, std::ptr::null_mut());
            if lock.GetDataPointer(&mut len, &mut px).is_err() { return; }
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: self.w, biHeight: -h, biPlanes: 1, biBitCount: 32, ..info.bmiHeader };
            SetDIBitsToDevice(dc, x, y, w as u32, h as u32, x, 0, 0, h as u32, px.cast(), &info, DIB_RGB_COLORS);
        }
    }
    /// The chat's background of small dots, 14 apart, the first one 7 from the corner. One tile is kept: a thousand dots take long.
    pub fn paper(&mut self, r: Rect) {
        const TILE: f32 = 56.0; // whole pixels at 125% and 175% too
        if self.paper.is_none() {
            self.paper = (|| unsafe {
                let t = self.rt.CreateCompatibleRenderTarget(Some(&D2D_SIZE_F { width: TILE, height: TILE }), None, None, D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE)?;
                t.BeginDraw();
                t.Clear(Some(&self.brush(C::Bg).GetColor()));
                for i in 0..16 { t.FillEllipse(&D2D1_ELLIPSE { point: at((i % 4) as f32 * 14.0 + 7.0, (i / 4) as f32 * 14.0 + 7.0), radiusX: 1.0, radiusY: 1.0 }, self.brush(C::Grid)); }
                t.EndDraw(None, None)?;
                let wrap = D2D1_BITMAP_BRUSH_PROPERTIES { extendModeX: D2D1_EXTEND_MODE_WRAP, extendModeY: D2D1_EXTEND_MODE_WRAP, interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR };
                self.rt.CreateBitmapBrush(&t.GetBitmap()?, Some(&wrap), None)
            })().ok();
        }
        let Some(b) = &self.paper else { return self.plate(r, 0.0, Some(C::Bg), None, false) };
        unsafe { b.SetTransform(&Matrix3x2::translation(r.x, r.y)); self.rt.FillRectangle(&r.d2d(), b); }
    }
    pub fn clip(&self, r: Rect) { unsafe { self.rt.PushAxisAlignedClip(&r.d2d(), D2D1_ANTIALIAS_MODE_ALIASED); } }
    pub fn unclip(&self) { unsafe { self.rt.PopAxisAlignedClip(); } }

    /// A box with round corners. Its line is one CSS pixel wide, inside the box.
    pub fn plate(&self, r: Rect, round: f32, fill: Option<C>, line: Option<C>, dashed: bool) {
        let inner = Rect::new(r.x + 0.5, r.y + 0.5, r.w - 1.0, r.h - 1.0);
        let shape = |r: &Rect| { let k = round.min(r.w / 2.0).min(r.h / 2.0); D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: k, radiusY: k } };
        unsafe {
            if let Some(c) = fill { self.rt.FillRoundedRectangle(&shape(if line.is_some() { &inner } else { &r }), self.brush(c)); }
            if let Some(c) = line { self.rt.DrawRoundedRectangle(&shape(&inner), self.brush(c), 1.0, if dashed { Some(&self.dash) } else { None }); }
        }
    }
    /// A speech bubble: a plate with one sharper corner at the bottom, on the right for the user.
    pub fn speech(&self, r: Rect, fill: C, line: C, right: bool) {
        let (x0, y0, x1, y1) = (r.x + 0.5, r.y + 0.5, r.x + r.w - 0.5, r.y + r.h - 0.5);
        let (big, small) = (14f32.min((y1 - y0) / 2.0), 4.0);
        let (br, bl) = if right { (small, big) } else { (big, small) };
        let go = || -> Result<()> {
            unsafe {
                let g = self.draw.CreatePathGeometry()?;
                let s = g.Open()?;
                let arc = |x, y, k| s.AddArc(&D2D1_ARC_SEGMENT { point: at(x, y), size: D2D_SIZE_F { width: k, height: k }, rotationAngle: 0.0, sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE, arcSize: D2D1_ARC_SIZE_SMALL });
                s.BeginFigure(at(x0 + big, y0), D2D1_FIGURE_BEGIN_FILLED);
                s.AddLine(at(x1 - big, y0)); arc(x1, y0 + big, big);
                s.AddLine(at(x1, y1 - br)); arc(x1 - br, y1, br);
                s.AddLine(at(x0 + bl, y1)); arc(x0, y1 - bl, bl);
                s.AddLine(at(x0, y0 + big)); arc(x0 + big, y0, big);
                s.EndFigure(D2D1_FIGURE_END_CLOSED);
                s.Close()?;
                self.rt.FillGeometry(&g, self.brush(fill), None);
                self.rt.DrawGeometry(&g, self.brush(line), 1.0, None);
            }
            Ok(())
        };
        let _ = go();
    }
    pub fn dot(&self, x: f32, y: f32, r: f32, c: C, hollow: bool) {
        let e = D2D1_ELLIPSE { point: at(x, y), radiusX: r, radiusY: r };
        unsafe { if hollow { self.rt.DrawEllipse(&e, self.brush(c), 1.0, None); } else { self.rt.FillEllipse(&e, self.brush(c)); } }
    }
    pub fn dot_rgb(&self, r: Rect, c: Rgb) {
        unsafe { if let Ok(b) = self.rt.CreateSolidColorBrush(&color(c, 1.0), None) { self.rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: r.h / 2.0, radiusY: r.h / 2.0 }, &b); } }
    }
    pub fn line(&self, x0: f32, y0: f32, x1: f32, y1: f32, c: C, wide: f32) { unsafe { self.rt.DrawLine(at(x0, y0), at(x1, y1), self.brush(c), wide, None); } }

    /// `picked`: the selected letters, from and to.
    pub fn put(&self, t: &Text, x: f32, y: f32, c: C, picked: Option<(u32, u32)>) {
        for (from, len) in &t.code { for r in t.boxes(*from, *len) { self.plate(Rect::new(x + r.x, y + r.y + 0.5, r.w, r.h - 1.0), 5.0, Some(C::Grid), Some(C::Line), false); } }
        if let Some((a, b)) = picked {
            let b2 = self.brush(C::Accent);
            unsafe { b2.SetOpacity(0.45); }
            for r in t.boxes(a, b - a) { unsafe { self.rt.FillRectangle(&Rect::new(x + r.x, y + r.y, r.w, r.h).d2d(), b2); } }
            unsafe { b2.SetOpacity(1.0); }
        }
        unsafe { self.rt.DrawTextLayout(at(x, y), &t.layout, self.brush(c), D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT); }
    }
}

impl Text {
    fn boxes(&self, from: u32, len: u32) -> Vec<Rect> {
        let (mut m, mut n) = ([DWRITE_HIT_TEST_METRICS::default(); 64], 0);
        if len == 0 || unsafe { self.layout.HitTestTextRange(from, len, 0.0, 0.0, Some(&mut m), &mut n) }.is_err() { return vec![]; }
        m[..n as usize].iter().map(|m| Rect::new(m.left, m.top, m.width, m.height)).collect()
    }
    /// The gap between letters that is nearest to a point.
    pub fn spot(&self, x: f32, y: f32) -> u32 {
        let (mut after, mut inside, mut m) = (false.into(), false.into(), DWRITE_HIT_TEST_METRICS::default());
        if unsafe { self.layout.HitTestPoint(x, y, &mut after, &mut inside, &mut m) }.is_err() { return 0; }
        if after.as_bool() { m.textPosition + m.length } else { m.textPosition }
    }
    pub fn part(&self, from: u32, to: u32) -> String { String::from_utf16_lossy(&self.chars[(from as usize).min(self.chars.len())..(to as usize).min(self.chars.len())]) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::canvas::Canvas;

    #[test]
    fn draws_shapes_and_words() {
        crate::audio::init(); // COM
        let ink = Ink::new(&[[13; 3], [255; 3], [138; 3], [42; 3], [27; 3], [215, 25, 33]], 2.0, 200, 100).unwrap();
        let mut cv = Canvas::new(200, 100).unwrap();
        ink.begin();
        ink.plate(Rect::new(0.0, 0.0, 100.0, 50.0), 0.0, Some(C::Bg), None, false);
        ink.speech(Rect::new(4.0, 4.0, 60.0, 30.0), C::Fg, C::Fg, true);
        let t = ink.text(&[("Hi ", Run::Plain), ("you", Run::Code)], PLAIN, 80.0).unwrap();
        ink.put(&t, 8.0, 6.0, C::Accent, Some((0, 2)));
        ink.end().unwrap();
        ink.show(cv.dc, 0, 0, 200, 100);
        let px = cv.pixels();
        assert_eq!(px[99 * 200 + 199] & 0xff_ffff, 0x0d0d0d, "background");
        assert_eq!(px[60 * 200 + 60] & 0xff_ffff, 0xffffff, "bubble");
        assert!(px.iter().any(|p| p >> 16 & 255 > 200 && *p & 255 < 90), "words");
    }

    #[test]
    #[ignore] // a measurement
    fn cost() {
        crate::audio::init();
        let ink = std::cell::RefCell::new(Ink::new(&[[13; 3], [255; 3], [138; 3], [42; 3], [27; 3], [215, 25, 33]], 2.0, 772, 1220).unwrap());
        let cv = Canvas::new(772, 1220).unwrap();
        let long = "word and some more of them ".repeat(400);
        let time = |what: &str, f: &dyn Fn()| { let t = std::time::Instant::now(); for _ in 0..20 { f(); } println!("{what}: {:.2} ms", t.elapsed().as_secs_f64() * 50.0); };
        let t = ink.borrow().text(&[(&long, Run::Plain)], PLAIN, 320.0).unwrap();
        time("layout", &|| { ink.borrow().text(&[(&long, Run::Plain)], PLAIN, 320.0).unwrap(); });
        time("empty", &|| { let ink = ink.borrow(); ink.begin(); ink.end().unwrap(); });
        time("paper", &|| { ink.borrow().begin(); ink.borrow_mut().paper(Rect::new(0.0, 0.0, 386.0, 610.0)); ink.borrow().end().unwrap(); });
        time("to the window", &|| ink.borrow().show(cv.dc, 0, 0, 772, 1220));
        time("bubble", &|| { let ink = ink.borrow(); ink.begin(); ink.speech(Rect::new(0.0, 0.0, 340.0, 3000.0), C::Bg, C::Line, false); ink.end().unwrap(); });
        time("long text", &|| { let ink = ink.borrow(); ink.begin(); ink.clip(Rect::new(0.0, 47.0, 386.0, 500.0)); ink.put(&t, 10.0, -(t.h - 500.0), C::Fg, None); ink.unclip(); ink.end().unwrap(); });
    }
}
