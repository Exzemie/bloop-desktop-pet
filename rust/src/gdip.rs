//! The little of GDI+ (part of Windows) that Bloop needs: smooth shapes, text, scaling and JPEG.
use crate::{canvas::Canvas, wide};
use std::ptr::null_mut;
use windows::{core::Interface, Win32::System::Com::{StructuredStorage::CreateStreamOnHGlobal, STREAM_SEEK_END, STREAM_SEEK_SET}};
use windows_sys::{core::GUID, Win32::Graphics::GdiPlus::*};

pub fn start() {
    let input = GdiplusStartupInput { GdiplusVersion: 1, DebugEventCallback: 0, SuppressBackgroundThread: 0, SuppressExternalCodecs: 0 };
    let mut token = 0;
    unsafe { GdiplusStartup(&mut token, &input, null_mut()); }
}

pub const OPAQUE: i32 = 0x22009; // 32 bits per pixel, no alpha
pub const CLEAR: i32 = 0xE200B; // with alpha, already multiplied in, as layered windows want it

/// Draws on a canvas. Colors are 0xAARRGGBB.
pub struct Pen { g: *mut GpGraphics, bmp: *mut GpBitmap }
impl Pen {
    pub fn on(c: &mut Canvas, format: i32) -> Pen {
        let (w, h) = (c.w, c.h);
        let px = c.pixels().as_mut_ptr();
        let mut p = Pen { g: null_mut(), bmp: null_mut() };
        unsafe {
            GdipCreateBitmapFromScan0(w, h, w * 4, format, px.cast(), &mut p.bmp);
            GdipGetImageGraphicsContext(p.bmp.cast(), &mut p.g);
            GdipSetSmoothingMode(p.g, SmoothingModeAntiAlias);
            GdipSetPixelOffsetMode(p.g, PixelOffsetModeHighQuality);
            GdipSetInterpolationMode(p.g, InterpolationModeHighQualityBicubic);
            GdipSetTextRenderingHint(p.g, TextRenderingHintAntiAliasGridFit);
        }
        p
    }
    /// Everything drawn next is scaled by `k` around the point (x, y).
    pub fn zoom(&self, k: f64, x: f64, y: f64) {
        unsafe {
            GdipResetWorldTransform(self.g);
            GdipTranslateWorldTransform(self.g, x as f32, y as f32, MatrixOrderPrepend);
            GdipScaleWorldTransform(self.g, k as f32, k as f32, MatrixOrderPrepend);
        }
    }
    pub fn grow(&self, k: f64) { unsafe { GdipScaleWorldTransform(self.g, k as f32, k as f32, MatrixOrderPrepend); } }
    pub fn shift(&self, x: f64, y: f64) { unsafe { GdipTranslateWorldTransform(self.g, x as f32, y as f32, MatrixOrderPrepend); } }

    /// Puts a part of another canvas here, resized. (x, y, w, h) each.
    fn picture(&self, from: &mut Canvas, part: (f64, f64, f64, f64), to: (f64, f64, f64, f64)) {
        let src = Pen::on(from, OPAQUE);
        unsafe {
            let mut edges = null_mut(); // without this the outer pixels fade to black
            GdipCreateImageAttributes(&mut edges);
            GdipSetImageAttributesWrapMode(edges, WrapModeTileFlipXY, 0, 0);
            GdipDrawImageRectRect(self.g, src.bmp.cast(), to.0 as f32, to.1 as f32, to.2 as f32, to.3 as f32, part.0 as f32, part.1 as f32, part.2 as f32, part.3 as f32, UnitPixel, edges, 0, null_mut());
            GdipDisposeImageAttributes(edges);
        }
    }

    pub fn shape(&self, path: &Path, fill: Option<u32>, line: Option<(u32, f64)>) {
        unsafe {
            if let Some(c) = fill {
                let mut b = null_mut();
                GdipCreateSolidFill(c, &mut b);
                GdipFillPath(self.g, b.cast(), path.0);
                GdipDeleteBrush(b.cast());
            }
            if let Some((c, width)) = line {
                let mut p = null_mut();
                GdipCreatePen1(c, width as f32, UnitWorld, &mut p);
                GdipSetPenLineCap197819(p, LineCapRound, LineCapRound, DashCapRound);
                GdipSetPenLineJoin(p, LineJoinRound);
                GdipDrawPath(self.g, p, path.0);
                GdipDeletePen(p);
            }
        }
    }

    /// Bold text with its top left corner at (x, y), or with no color only measured. Answers with its width.
    pub fn text(&self, text: &str, px: f64, x: f64, y: f64, color: Option<u32>) -> f64 {
        let text = wide(text);
        let n = text.len() as i32 - 1;
        let mut size = RectF { X: 0.0, Y: 0.0, Width: 0.0, Height: 0.0 };
        unsafe {
            let (mut family, mut font, mut plain) = (null_mut(), null_mut(), null_mut());
            GdipCreateFontFamilyFromName(wide("Segoe UI").as_ptr(), null_mut(), &mut family);
            GdipCreateFont(family, px as f32, FontStyleBold, UnitWorld, &mut font);
            GdipStringFormatGetGenericTypographic(&mut plain); // no extra room around the letters; shared, so not freed
            let at = RectF { X: x as f32, Y: y as f32, Width: 0.0, Height: 0.0 };
            GdipMeasureString(self.g, text.as_ptr(), n, font, &at, plain, &mut size, null_mut(), null_mut());
            if let Some(c) = color {
                let mut b = null_mut();
                GdipCreateSolidFill(c, &mut b);
                GdipDrawString(self.g, text.as_ptr(), n, font, &at, plain, b.cast());
                GdipDeleteBrush(b.cast());
            }
            GdipDeleteFont(font);
            GdipDeleteFontFamily(family);
        }
        size.Width as f64
    }

    pub fn jpeg(&self, quality: u32) -> Option<Vec<u8>> {
        const JPEG: GUID = GUID::from_u128(0x557cf401_1a04_11d3_9a73_0000f81ef32e);
        const QUALITY: GUID = GUID::from_u128(0x1d5be4b5_fa4a_452d_9cdd_5db35105e7eb);
        unsafe {
            let to = CreateStreamOnHGlobal(Default::default(), true).ok()?;
            let how = EncoderParameters { Count: 1, Parameter: [EncoderParameter { Guid: QUALITY, NumberOfValues: 1, Type: 4, Value: (&quality as *const u32).cast_mut().cast() }] };
            if GdipSaveImageToStream(self.bmp.cast(), to.as_raw(), &JPEG, &how) != 0 { return None; }
            let mut len = 0;
            to.Seek(0, STREAM_SEEK_END, Some(&mut len)).ok()?;
            to.Seek(0, STREAM_SEEK_SET, None).ok()?;
            let mut out = vec![0u8; len as usize];
            to.Read(out.as_mut_ptr().cast(), len as u32, None).ok().ok()?;
            Some(out)
        }
    }
}
impl Drop for Pen { fn drop(&mut self) { unsafe { GdipDeleteGraphics(self.g); GdipDisposeImage(self.bmp.cast()); } } }

type Part = (f64, f64, f64, f64);
/// Puts a part of one canvas on another, resized. (x, y, w, h) each.
pub fn resize(out: &mut Canvas, from: &mut Canvas, part: Part, to: Part) {
    if to.2 <= part.2 && to.3 <= part.3 { shrink(out, from, part, to) } else { Pen::on(out, OPAQUE).picture(from, part, to) }
}
/// Makes a picture smaller: each new pixel is the average of the ones it covers. Much quicker than GDI+ on a big screen.
fn shrink(out: &mut Canvas, from: &mut Canvas, part: Part, to: Part) {
    let (left, top) = (to.0.round() as i32, to.1.round() as i32);
    let (w, h) = ((to.0 + to.2).round() as i32 - left, (to.1 + to.3).round() as i32 - top);
    // for each new pixel: the first old one it covers, and how much it takes of each (of 256)
    let plan = |at: f64, len: f64, n: i32, most: i32| -> Vec<(usize, Vec<u32>)> {
        let step = len / n as f64;
        (0..n).map(|i| {
            let (a, b) = (at + i as f64 * step, at + (i + 1) as f64 * step);
            let (first, last) = ((a.floor() as i32).clamp(0, most - 1), ((b - 1e-6).floor() as i32).clamp(0, most - 1));
            (first as usize, (first..=last.max(first)).map(|p| ((b.min(p as f64 + 1.0) - a.max(p as f64)).max(0.0) / step * 256.0).round() as u32).collect())
        }).collect()
    };
    let (across, down) = (plan(part.0, part.2, w, from.w), plan(part.1, part.3, h, from.h));
    let (sw, ow, oh) = (from.w as usize, out.w, out.h);
    let (px, to) = (from.pixels(), out.pixels());
    let mut sum = vec![[0u32; 3]; w.max(0) as usize];
    for (y, (first, shares)) in (top..).zip(&down).filter(|(y, _)| (0..oh).contains(y)) {
        sum.fill([0; 3]);
        for (line, share) in px[first * sw..].chunks_exact(sw).zip(shares) {
            for (s, (x, parts)) in sum.iter_mut().zip(&across) {
                let mut c = [0; 3];
                for (p, k) in line[*x..].iter().zip(parts) { c[0] += (p & 255) * k; c[1] += (p >> 8 & 255) * k; c[2] += (p >> 16 & 255) * k; }
                for i in 0..3 { s[i] += (c[i] >> 4) * share; }
            }
        }
        for (x, s) in (left..).zip(&sum).filter(|(x, _)| (0..ow).contains(x)) {
            let c = s.map(|v| (v >> 12).min(255));
            to[(y * ow + x) as usize] = 0xff00_0000 | c[2] << 16 | c[1] << 8 | c[0];
        }
    }
}

pub struct Path(*mut GpPath);
impl Path {
    fn new() -> Path { let mut p = null_mut(); unsafe { GdipCreatePath(FillModeWinding, &mut p); } Path(p) }
    pub fn oval(x: f64, y: f64, rx: f64, ry: f64) -> Path {
        let p = Path::new();
        unsafe { GdipAddPathEllipse(p.0, (x - rx) as f32, (y - ry) as f32, (rx * 2.0) as f32, (ry * 2.0) as f32); }
        p
    }
    /// A box with round corners.
    pub fn pill(x: f64, y: f64, w: f64, h: f64, r: f64) -> Path {
        let p = Path::new();
        let d = r * 2.0;
        for (cx, cy, from) in [(x, y, 180.0), (x + w - d, y, 270.0), (x + w - d, y + h - d, 0.0), (x, y + h - d, 90.0)] {
            unsafe { GdipAddPathArc(p.0, cx as f32, cy as f32, d as f32, d as f32, from, 90.0); }
        }
        unsafe { GdipClosePathFigure(p.0); }
        p
    }
    pub fn square(x: f64, y: f64, w: f64, h: f64) -> Path {
        let p = Path::new();
        unsafe { GdipAddPathRectangle(p.0, x as f32, y as f32, w as f32, h as f32); }
        p
    }
    /// An SVG path of M, L, H, V, C and Z with absolute positions, which is all pointer.js uses.
    pub fn svg(d: &str) -> Path {
        let p = Path::new();
        let spaced: String = d.chars().flat_map(|c| if c.is_ascii_alphabetic() { vec![' ', c, ' '] } else { vec![if c == ',' { ' ' } else { c }] }).collect();
        let mut words = spaced.split_whitespace().peekable();
        let (mut cmd, mut x, mut y) = ('M', 0f32, 0f32);
        while let Some(w) = words.peek() {
            if let Some(c) = w.chars().next().filter(|c| c.is_ascii_alphabetic()) {
                cmd = c;
                words.next();
                if c == 'Z' { unsafe { GdipClosePathFigure(p.0); } }
                continue;
            }
            let mut num = || words.next().and_then(|w| w.parse::<f32>().ok()).unwrap_or(0.0);
            let (x0, y0) = (x, y);
            unsafe {
                match cmd {
                    'M' => { x = num(); y = num(); GdipStartPathFigure(p.0); }
                    'C' => { let c = [num(), num(), num(), num()]; x = num(); y = num(); GdipAddPathBezier(p.0, x0, y0, c[0], c[1], c[2], c[3], x, y); }
                    _ => {
                        match cmd { 'H' => x = num(), 'V' => y = num(), _ => { x = num(); y = num(); } }
                        GdipAddPathLine(p.0, x0, y0, x, y);
                    }
                }
            }
        }
        p
    }
}
impl Drop for Path { fn drop(&mut self) { unsafe { GdipDeletePath(self.0); } } }

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_smaller_picture_is_the_average_of_the_big_one() {
        let (mut big, mut small) = (Canvas::new(300, 200).unwrap(), Canvas::new(60, 50).unwrap());
        for (i, p) in big.pixels().iter_mut().enumerate() { *p = if i % 2 == 0 { 0xffffff } else { 0 }; }
        small.pixels().fill(0x123456);
        resize(&mut small, &mut big, (0.0, 0.0, 300.0, 200.0), (-10.0, 10.0, 50.0, 30.0)); // partly outside
        let px = small.pixels();
        assert_eq!(px[9 * 60], 0x123456, "above it");
        assert_eq!(px[20 * 60 + 40], 0x123456, "beside it");
        for (x, y) in [(0, 10), (39, 39), (20, 20)] { let g = px[y * 60 + x] & 255; assert!((118..138).contains(&g), "{g}"); }
    }

    #[test]
    #[ignore] // a measurement
    fn cost() {
        start();
        let (mut big, mut small) = (Canvas::new(3840, 2160).unwrap(), Canvas::new(1024, 576).unwrap());
        let (a, b) = ((0.0, 0.0, 3840.0, 2160.0), (0.0, 0.0, 1024.0, 576.0));
        let t = std::time::Instant::now(); for _ in 0..5 { shrink(&mut small, &mut big, a, b); } println!("shrink {:.1} ms", t.elapsed().as_secs_f64() * 200.0);
        let t = std::time::Instant::now(); for _ in 0..5 { Pen::on(&mut small, OPAQUE).picture(&mut big, a, b); } println!("GDI+ {:.1} ms", t.elapsed().as_secs_f64() * 200.0);
    }
}
