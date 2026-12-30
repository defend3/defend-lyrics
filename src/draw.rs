//! Drawing on a see-through picture with Direct2D and DirectWrite.
use crate::bloom;
use crate::lyrics::Unit;
use crate::settings::Case;
use anyhow::Result;
use std::collections::{HashMap, HashSet};
use std::cell::RefCell;
use std::ffi::c_void;
use std::rc::Rc;
use windows::core::{implement, w, IUnknown, Interface, Ref, BOOL, HSTRING, PCWSTR};
use windows::Win32::Foundation::{D2DERR_RECREATE_TARGET, RECT};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Gdi::*;
use windows_numerics::{Matrix3x2, Vector2};

pub type Color = [f32; 4];
pub const WHITE: [f32; 3] = [1.0, 1.0, 1.0];

pub fn with(c: [f32; 3], a: f32) -> Color {
    [c[0], c[1], c[2], a]
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const ALL: Self = Self { x: 0.0, y: 0.0, w: 1.0, h: 1.0 };
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn has(&self, x: f32, y: f32) -> bool {
        x >= self.x && y >= self.y && x < self.x + self.w && y < self.y + self.h
    }
    pub fn grow(&self, by: f32) -> Self {
        Self::new(self.x - by, self.y - by, self.w + by * 2.0, self.h + by * 2.0)
    }
    fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.x + self.w, bottom: self.y + self.h }
    }
}

struct Canvas {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    size: (i32, i32),
}

impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

#[derive(Clone)]
struct Shaped {
    layout: IDWriteTextLayout,
    w: f32,
    h: f32,
    /// How far under the top the letters stand.
    base: f32,
}

pub struct Painter {
    /// Everything is worked out as usual but nothing is painted, for a picture that someone else paints.
    pub dry: bool,
    d2d: ID2D1Factory,
    rt: ID2D1DCRenderTarget,
    dw: IDWriteFactory,
    family: HSTRING,
    /// Inter, built in. Other scripts fall back to Windows' fonts by themselves.
    fonts: Option<IDWriteFontCollection>,
    round: ID2D1StrokeStyle,
    outlines: HashMap<(String, u32), Vec<ID2D1Geometry>>,
    /// Which texts were drawn at which height, in the last picture and in this one.
    stood: [HashSet<(String, i32)>; 2],
    canvas: Option<Canvas>,
    shaped: HashMap<(String, u32, bool), Shaped>,
    pictures: HashMap<&'static str, (u64, ID2D1Bitmap)>,
    /// Everything drawn is this much bigger, for the screen's scaling and the size setting.
    pub scale: f32,
    /// Where it's drawn from, in pixels.
    origin: (f32, f32),
    pub case: Case,
}

fn color(c: Color) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: c[0], g: c[1], b: c[2], a: c[3].clamp(0.0, 1.0) }
}

/// How a line of lyrics is lit.
pub struct Light {
    pub time: f64,
    /// Words are lit one by one. Without this the whole line shares `whole`.
    pub words: bool,
    pub whole: f32,
    /// Everything the line draws is this visible.
    pub opacity: f32,
    pub dim: f32,
    /// A dark edge, for text without anything behind it.
    pub shadow: bool,
    /// The line fades out at the ends of this stretch where it goes on past them: its left side and width.
    pub window: Option<(f32, f32)>,
    /// How strongly words rise and held letters glow, and whether held letters swell.
    pub lift: f32,
    /// How far down the line still has to move.
    pub to_go: f32,
    pub glow: f32,
    pub swell: bool,
    /// Fully lit by the time its last word ends, for a line that leaves right then.
    pub prompt: bool,
}

struct Piece {
    unit: usize,
    x: f32,
    row: usize,
    w: f32,
    /// Where each letter of a held word starts, and how wide it is.
    letters: Vec<(f32, f32)>,
}

/// A line broken into rows that fit a width.
pub struct Laid {
    pieces: Vec<Piece>,
    row_h: f32,
    pub size: f32,
    pub rows: usize,
    pub width: f32,
}

impl Laid {
    pub fn height(&self) -> f32 {
        self.row_h * self.rows as f32
    }

    /// How far along a row the light has got. The letters of a held word keep its syllables' pace.
    pub fn lit(&self, units: &[Unit], row: usize, t: f64) -> f32 {
        let part = |from: f64, to: f64| ((t - from) / (to - from).max(0.04)).clamp(0.0, 1.0) as f32;
        let mut lit = f32::NEG_INFINITY;
        for p in self.pieces.iter().filter(|p| p.row == row) {
            let u = &units[p.unit];
            if t < u.start {
                break;
            }
            lit = p.x + p.w * part(u.start, u.end);
            for ((lx, lw), (_, from, to)) in p.letters.iter().zip(&u.letters).filter(|(_, n)| t >= n.1) {
                lit = p.x + lx + lw * part(*from, *to);
            }
        }
        lit
    }
}

/// The same font as defend's lyrics page, from inside the exe.
fn inter(dw: &IDWriteFactory) -> Result<IDWriteFontCollection> {
    static FILES: [&[u8]; 2] = [include_bytes!("../assets/Inter-Bold.otf"), include_bytes!("../assets/Inter-Medium.otf")];
    unsafe {
        let f: IDWriteFactory5 = dw.cast()?;
        let loader = f.CreateInMemoryFontFileLoader()?;
        f.RegisterFontFileLoader(&loader)?;
        let set = f.CreateFontSetBuilder()?;
        for file in FILES {
            set.AddFontFile(&loader.CreateInMemoryFontFileReference(&f, file.as_ptr().cast(), file.len() as u32, None)?)?;
        }
        let all: IDWriteFontCollection = f.CreateFontCollectionFromFontSet(&set.CreateFontSet()?)?.cast()?;
        let (mut i, mut exists) = (0, false.into());
        all.FindFamilyName(w!("Inter"), &mut i, &mut exists)?;
        anyhow::ensure!(exists.as_bool(), "Inter didn't load");
        Ok(all)
    }
}

impl Painter {
    /// `gpu` draws with the graphics card. Without it a busy game can't hold the picture up.
    pub fn new(font: &str, gpu: bool) -> Result<Self> {
        unsafe {
            let d2d: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let rt = d2d.CreateDCRenderTarget(&D2D1_RENDER_TARGET_PROPERTIES {
                r#type: if gpu { D2D1_RENDER_TARGET_TYPE_DEFAULT } else { D2D1_RENDER_TARGET_TYPE_SOFTWARE },
                pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                dpiX: 96.0,
                dpiY: 96.0,
                ..Default::default()
            })?;
            let dw: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_ISOLATED)?;
            // The letters' true shapes. Otherwise small ones are stretched to fit the pixels, and the stem
            // of an i grows into its dot, so it reads as an l
            if let Ok(params) = dw.CreateCustomRenderingParams(1.8, 0.5, 0.0, DWRITE_PIXEL_GEOMETRY_FLAT, DWRITE_RENDERING_MODE_OUTLINE) {
                rt.SetTextRenderingParams(&params);
            }
            let mut fonts = None;
            dw.GetSystemFontCollection(&mut fonts, false)?;
            let has = |name: &str| {
                let (mut i, mut exists) = (0, false.into());
                fonts.as_ref().is_some_and(|f| f.FindFamilyName(&HSTRING::from(name), &mut i, &mut exists).is_ok()) && exists.as_bool()
            };
            let own = if font.is_empty() { inter(&dw).ok() } else { None };
            let family = [font, if own.is_some() { "" } else { "Inter" }, "Segoe UI Variable Display", "Segoe UI", "Inter", "Arial"].into_iter().find(|f| !f.is_empty() && has(f)).unwrap_or("Segoe UI");
            let family = if own.is_some() { "Inter" } else { family };
            let round = d2d.CreateStrokeStyle(
                &D2D1_STROKE_STYLE_PROPERTIES { startCap: D2D1_CAP_STYLE_ROUND, endCap: D2D1_CAP_STYLE_ROUND, dashCap: D2D1_CAP_STYLE_ROUND, lineJoin: D2D1_LINE_JOIN_ROUND, miterLimit: 1.0, ..Default::default() },
                None,
            )?;
            Ok(Self { dry: false, d2d, rt, dw, family: family.into(), fonts: own, round, outlines: HashMap::new(), stood: Default::default(), canvas: None, shaped: HashMap::new(), pictures: HashMap::new(), scale: 1.0, origin: (0.0, 0.0), case: Case::Normal })
        }
    }

    /// Starts a picture of this many units (pixels before `scale`).
    pub fn begin(&mut self, w: f32, h: f32) -> Result<()> {
        self.origin = (0.0, 0.0);
        self.begin_pixels((w * self.scale).ceil() as i32, (h * self.scale).ceil() as i32)
    }

    pub fn begin_pixels(&mut self, w: i32, h: i32) -> Result<()> {
        let size = (w, h);
        unsafe {
            if self.canvas.as_ref().map(|c| c.size) != Some(size) {
                self.canvas = None;
                let dc = CreateCompatibleDC(None);
                let info = BITMAPINFO {
                    bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: size.0, biHeight: -size.1, biPlanes: 1, biBitCount: 32, ..Default::default() },
                    ..Default::default()
                };
                let mut bits = std::ptr::null_mut();
                let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
                let old = SelectObject(dc, bitmap.into());
                self.canvas = Some(Canvas { dc, bitmap, old, bits: bits.cast(), size });
            }
            if !self.dry {
                let c = self.canvas.as_ref().expect("made above");
                self.rt.BindDC(c.dc, &RECT { left: 0, top: 0, right: size.0, bottom: size.1 })?;
                self.rt.BeginDraw();
                self.rt.Clear(Some(&color([0.0; 4])));
                self.rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            }
            self.place(1.0, 0.0, 0.0);
        }
        if self.shaped.len() > 4000 {
            self.shaped.clear();
            self.outlines.clear();
        }
        self.stood.swap(0, 1);
        self.stood[1].clear();
        Ok(())
    }

    /// False when the graphics card was reset, and everything has to be made again.
    pub fn end(&mut self) -> bool {
        if self.dry {
            return true;
        }
        unsafe {
            let r = self.rt.EndDraw(None, None);
            let _ = GdiFlush();
            !r.is_err_and(|e| e.code() == D2DERR_RECREATE_TARGET)
        }
    }

    pub fn dc(&self) -> Option<(HDC, i32, i32)> {
        self.canvas.as_ref().map(|c| (c.dc, c.size.0, c.size.1))
    }

    /// The picture as plain red green blue alpha.
    pub fn rgba(&self) -> Vec<u8> {
        let Some(c) = &self.canvas else { return vec![] };
        let px = unsafe { std::slice::from_raw_parts(c.bits, (c.size.0 * c.size.1 * 4) as usize) };
        px.chunks_exact(4)
            .flat_map(|p| {
                let un = |v: u8| if p[3] == 0 { 0 } else { (v as u32 * 255 / p[3] as u32).min(255) as u8 };
                [un(p[2]), un(p[1]), un(p[0]), p[3]]
            })
            .collect()
    }

    /// Everything after this is drawn at another place and size.
    pub fn put(&mut self, scale: f32, origin: (f32, f32)) {
        (self.scale, self.origin) = (scale, origin);
        self.place(1.0, 0.0, 0.0);
    }

    /// The picture as blue green red alpha, with colors as they are rather than dimmed by their alpha.
    pub fn straight(&self, out: &mut Vec<u8>) {
        let Some(c) = &self.canvas else { return };
        let px = unsafe { std::slice::from_raw_parts(c.bits, (c.size.0 * c.size.1 * 4) as usize) };
        out.clear();
        out.extend_from_slice(px);
        for p in out.chunks_exact_mut(4).filter(|p| p[3] != 0 && p[3] != 255) {
            let a = p[3] as u32;
            (0..3).for_each(|k| p[k] = (p[k] as u32 * 255 / a).min(255) as u8);
        }
    }

    /// Bigger by `s` around a point, on top of `scale`.
    fn place(&self, s: f32, cx: f32, cy: f32) {
        let k = self.scale;
        let m = Matrix3x2 { M11: s * k, M12: 0.0, M21: 0.0, M22: s * k, M31: (cx - cx * s) * k + self.origin.0, M32: (cy - cy * s) * k + self.origin.1 };
        if !self.dry {
            unsafe { self.rt.SetTransform(&m) };
        }
    }

    fn brush(&self, c: Color) -> Option<ID2D1SolidColorBrush> {
        if self.dry {
            return None;
        }
        unsafe { self.rt.CreateSolidColorBrush(&color(c), None).ok() }
    }

    pub fn round_rect(&self, r: Rect, radius: f32, c: Color) {
        let radius = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
        if let Some(b) = self.brush(c) {
            unsafe { self.rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius }, &b) };
        }
    }

    pub fn outline(&self, r: Rect, radius: f32, width: f32, c: Color) {
        let r = r.grow(-width / 2.0);
        let radius = (radius - width / 2.0).min(r.w / 2.0).min(r.h / 2.0).max(0.0);
        if let Some(b) = self.brush(c) {
            unsafe { self.rt.DrawRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius }, &b, width, None) };
        }
    }

    pub fn dot(&self, x: f32, y: f32, r: f32, c: Color) {
        self.round_rect(Rect::new(x - r, y - r, r * 2.0, r * 2.0), r, c);
    }

    pub fn line(&self, points: &[(f32, f32)], width: f32, c: Color) {
        if points.len() > 2 {
            return self.path(points, width, c);
        }
        let Some(b) = self.brush(c) else { return };
        for p in points.windows(2) {
            unsafe { self.rt.DrawLine(Vector2 { X: p[0].0, Y: p[0].1 }, Vector2 { X: p[1].0, Y: p[1].1 }, &b, width, &self.round) };
        }
    }

    /// One outline through points, so a see-through color doesn't double up where they meet.
    pub fn path(&self, points: &[(f32, f32)], width: f32, c: Color) {
        let Some(b) = self.brush(c) else { return };
        let v = |p: &(f32, f32)| Vector2 { X: p.0, Y: p.1 };
        unsafe {
            let Ok(g) = self.d2d.CreatePathGeometry() else { return };
            let Ok(s) = g.Open() else { return };
            s.BeginFigure(v(&points[0]), D2D1_FIGURE_BEGIN_HOLLOW);
            s.AddLines(&points[1..].iter().map(v).collect::<Vec<_>>());
            s.EndFigure(D2D1_FIGURE_END_OPEN);
            if s.Close().is_ok() {
                self.rt.DrawGeometry(&g, &b, width, &self.round);
            }
        }
    }

    pub fn shape(&self, points: &[(f32, f32)], c: Color) {
        let Some(b) = self.brush(c) else { return };
        let v = |p: &(f32, f32)| Vector2 { X: p.0, Y: p.1 };
        unsafe {
            let Ok(g) = self.d2d.CreatePathGeometry() else { return };
            let Ok(s) = g.Open() else { return };
            s.BeginFigure(v(&points[0]), D2D1_FIGURE_BEGIN_FILLED);
            s.AddLines(&points[1..].iter().map(v).collect::<Vec<_>>());
            s.EndFigure(D2D1_FIGURE_END_CLOSED);
            if s.Close().is_ok() {
                self.rt.FillGeometry(&g, &b, None);
                self.rt.DrawGeometry(&g, &b, 1.2, &self.round);
            }
        }
    }

    /// `part` of a picture (0 to 1 across) stretched over a rounded shape. `version` says when `bgra` changed.
    #[allow(clippy::too_many_arguments)]
    pub fn picture(&mut self, name: &'static str, version: u64, bgra: &[u8], size: (usize, usize), part: Rect, r: Rect, radius: f32, opacity: f32) {
        if self.dry {
            return;
        }
        unsafe {
            let have = self.pictures.get(name).is_some_and(|p| p.0 == version);
            if !have {
                let props = D2D1_BITMAP_PROPERTIES {
                    pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
                    dpiX: 96.0,
                    dpiY: 96.0,
                };
                let dims = D2D_SIZE_U { width: size.0 as u32, height: size.1 as u32 };
                let Ok(b) = self.rt.CreateBitmap(dims, Some(bgra.as_ptr().cast()), size.0 as u32 * 4, &props) else { return };
                self.pictures.insert(name, (version, b));
            }
            let Some((_, bitmap)) = self.pictures.get(name) else { return };
            let brush = self.rt.CreateBitmapBrush(
                bitmap,
                Some(&D2D1_BITMAP_BRUSH_PROPERTIES { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR }),
                Some(&D2D1_BRUSH_PROPERTIES {
                    opacity: opacity.clamp(0.0, 1.0),
                    transform: Matrix3x2 {
                        M11: r.w / part.w / size.0 as f32,
                        M12: 0.0,
                        M21: 0.0,
                        M22: r.h / part.h / size.1 as f32,
                        M31: r.x - part.x / part.w * r.w,
                        M32: r.y - part.y / part.h * r.h,
                    },
                }),
            );
            if let Ok(b) = brush {
                self.fill_round(r, radius, &b);
            }
        }
    }

    /// One color that fades out toward the bottom.
    pub fn wash(&mut self, r: Rect, radius: f32, c: Color) {
        let px: Vec<u8> = (0..64u32).flat_map(|i| {
            let a = c[3] * (1.0 - i as f32 / 64.0);
            [c[2] * a, c[1] * a, c[0] * a, a].map(|v| (v * 255.0) as u8)
        }).collect();
        let version = c.iter().fold(7u64, |n, v| n * 1021 + (v * 1000.0) as u64);
        self.picture("wash", version, &px, (1, 64), Rect::ALL, r, radius, 1.0);
    }

    fn fill_round<B: windows::core::Param<ID2D1Brush>>(&self, r: Rect, radius: f32, b: B) {
        let radius = radius.min(r.w / 2.0).min(r.h / 2.0).max(0.0);
        unsafe { self.rt.FillRoundedRectangle(&D2D1_ROUNDED_RECT { rect: r.d2d(), radiusX: radius, radiusY: radius }, b) };
    }

    /// Rounds the finished picture's own corners, so nothing drawn in it pokes out of them.
    pub fn trim_corners(&self, radius: f32) {
        let Some(c) = &self.canvas else { return };
        let (w, h) = (c.size.0 as usize, c.size.1 as usize);
        let radius = radius * self.scale;
        let n = (radius.ceil() as usize).min(w / 2).min(h / 2);
        let px = unsafe { std::slice::from_raw_parts_mut(c.bits, w * h * 4) };
        for y in 0..n {
            for x in 0..n {
                let far = ((radius - x as f32 - 0.5).powi(2) + (radius - y as f32 - 0.5).powi(2)).sqrt();
                let keep = (radius - far + 0.5).clamp(0.0, 1.0);
                if keep >= 1.0 {
                    break;
                }
                for (cx, cy) in [(x, y), (w - 1 - x, y), (x, h - 1 - y), (w - 1 - x, h - 1 - y)] {
                    px[(cy * w + cx) * 4..][..4].iter_mut().for_each(|v| *v = (*v as f32 * keep) as u8);
                }
            }
        }
    }

    pub fn clip(&self, r: Rect) {
        if !self.dry {
            unsafe { self.rt.PushAxisAlignedClip(&r.d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
        }
    }

    pub fn unclip(&self) {
        if !self.dry {
            unsafe { self.rt.PopAxisAlignedClip() };
        }
    }

    fn shaped(&mut self, text: &str, size: f32, bold: bool) -> Option<Shaped> {
        let text = &match self.case {
            Case::Normal => text.to_string(),
            Case::Lower => text.to_lowercase(),
            Case::Upper => text.to_uppercase(),
        };
        let key = (text.clone(), (size * 8.0) as u32, bold);
        if let Some(s) = self.shaped.get(&key) {
            return Some(s.clone());
        }
        unsafe {
            let weight = if bold { DWRITE_FONT_WEIGHT_BOLD } else { DWRITE_FONT_WEIGHT_MEDIUM };
            let format = self.dw.CreateTextFormat(PCWSTR(self.family.as_ptr()), self.fonts.as_ref(), weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, size, w!("en-us")).ok()?;
            format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP).ok()?;
            let wide: Vec<u16> = text.encode_utf16().collect();
            let layout = self.dw.CreateTextLayout(&wide, &format, 10_000.0, 1000.0).ok()?;
            let mut m = DWRITE_TEXT_METRICS::default();
            layout.GetMetrics(&mut m).ok()?;
            let (mut row, mut rows) = ([DWRITE_LINE_METRICS::default()], 0);
            layout.GetLineMetrics(Some(&mut row), &mut rows).ok()?;
            let s = Shaped { layout, w: m.widthIncludingTrailingWhitespace, h: m.height, base: row[0].baseline };
            self.shaped.insert(key, s.clone());
            Some(s)
        }
    }

    pub fn width(&mut self, text: &str, size: f32, bold: bool) -> f32 {
        self.shaped(text, size, bold).map_or(0.0, |s| s.w)
    }

    /// Broken into rows between words.
    pub fn wrap(&mut self, text: &str, size: f32, max: f32) -> Vec<String> {
        let mut rows = vec![String::new()];
        for word in text.split(' ') {
            let row = rows.last().cloned().unwrap_or_default();
            let longer = if row.is_empty() { word.to_string() } else { format!("{row} {word}") };
            if row.is_empty() || self.width(&longer, size, false) <= max {
                *rows.last_mut().expect("one row") = longer;
            } else {
                rows.push(word.into());
            }
        }
        rows
    }

    /// Made smaller to fit a width, and only cut when it would get smaller than `least`.
    pub fn squeeze(&mut self, text: &str, size: f32, bold: bool, max: f32, least: f32) -> (String, f32) {
        let w = self.width(text, size, bold);
        if w <= max {
            return (text.into(), size);
        }
        // In quarter steps, as each size is shaped anew
        let mut size = ((size * max / w * 4.0).floor() / 4.0).max(least);
        if size > least && self.width(text, size, bold) > max {
            size -= 0.25;
        }
        (self.fit(text, size, bold, max), size)
    }

    /// Cut with "…" to fit a width.
    pub fn fit(&mut self, text: &str, size: f32, bold: bool, max: f32) -> String {
        if self.width(text, size, bold) <= max {
            return text.into();
        }
        let chars: Vec<char> = text.chars().collect();
        let (mut lo, mut hi) = (0, chars.len());
        let cut = |n: usize| format!("{}…", chars[..n].iter().collect::<String>().trim_end());
        while lo < hi {
            let mid = (lo + hi).div_ceil(2);
            if self.width(&cut(mid), size, bold) <= max { lo = mid } else { hi = mid - 1 }
        }
        cut(lo)
    }

    /// How far to move letters standing at `y`, so they stand right on a row of pixels. Small ones
    /// blur in between: the gap under the dot of an i is hardly a pixel.
    fn snap(&self, y: f32) -> f32 {
        let at = y * self.scale + self.origin.1;
        (at.round() - at) / self.scale
    }

    pub fn text(&mut self, text: &str, x: f32, y: f32, size: f32, bold: bool, c: Color) {
        let Some(s) = self.shaped(text, size, bold) else { return };
        // Only once it stands still, as moving by whole pixels isn't smooth
        let at = (text.to_string(), (y * 256.0).round() as i32);
        let still = self.stood[0].contains(&at);
        self.stood[1].insert(at);
        let Some(b) = self.brush(c) else { return };
        let y = y + if still { self.snap(y + s.base) } else { 0.0 };
        unsafe { self.rt.DrawTextLayout(Vector2 { X: x, Y: y }, &s.layout, &b, D2D1_DRAW_TEXT_OPTIONS_ENABLE_COLOR_FONT | D2D1_DRAW_TEXT_OPTIONS_NO_SNAP) };
    }

    /// Breaks a line into rows. `align` is 0 for left, 0.5 for the middle and 1 for right.
    pub fn lay(&mut self, units: &[Unit], size: f32, max: f32, align: f32) -> Laid {
        let space = size * 0.27;
        let mut pieces: Vec<Piece> = Vec::new();
        let (mut x, mut row, mut row_h) = (0f32, 0usize, size * 1.2);
        let mut i = 0;
        while i < units.len() {
            // The syllables of a word stay on one row
            let mut end = i;
            while units[end].joined && end + 1 < units.len() {
                end += 1;
            }
            let mut word = Vec::new();
            let mut wx = 0.0;
            for (k, u) in units[i..=end].iter().enumerate() {
                let mut letters = Vec::new();
                let whole = self.shaped(&u.text, size, true);
                row_h = row_h.max(whole.as_ref().map_or(0.0, |s| s.h.min(size * 1.5)));
                let mut w = whole.map_or(0.0, |s| s.w);
                if !u.letters.is_empty() {
                    let mut lx = 0.0;
                    for (c, _, _) in &u.letters {
                        let lw = self.width(c, size, true);
                        letters.push((lx, lw));
                        lx += lw;
                    }
                    w = lx;
                }
                word.push(Piece { unit: i + k, x: wx, row: 0, w, letters });
                wx += w;
            }
            let split = wx > max;
            for mut p in word {
                // A "word" longer than a row (Chinese, say) breaks between its parts
                let need = if split { p.w } else { wx - p.x };
                if x > 0.0 && (split || p.x == 0.0) && x + need > max {
                    row += 1;
                    x = 0.0;
                }
                p.row = row;
                p.x = x;
                x += p.w;
                pieces.push(p);
            }
            x += space;
            i = end + 1;
        }
        let rows = row + 1;
        let mut width = 0f32;
        for r in 0..rows {
            let w = pieces.iter().filter(|p| p.row == r).map(|p| p.x + p.w).fold(0.0, f32::max);
            width = width.max(w);
            pieces.iter_mut().filter(|p| p.row == r).for_each(|p| p.x += (max - w).max(0.0) * align);
        }
        Laid { pieces, row_h, size, rows, width }
    }

    /// A brush that changes from left to right, from `x` to `x + w`: `alpha` gives how visible white is.
    fn strip(&self, x: f32, w: f32, n: usize, alpha: impl Fn(f32) -> f32) -> Option<ID2D1BitmapBrush> {
        let px: Vec<u8> = (0..n).flat_map(|i| [(alpha((i as f32 + 0.5) / n as f32).clamp(0.0, 1.0) * 255.0) as u8; 4]).collect();
        let props = D2D1_BITMAP_PROPERTIES {
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED },
            dpiX: 96.0,
            dpiY: 96.0,
        };
        unsafe {
            let b = self.rt.CreateBitmap(D2D_SIZE_U { width: n as u32, height: 1 }, Some(px.as_ptr().cast()), n as u32 * 4, &props).ok()?;
            let brush = D2D1_BRUSH_PROPERTIES { opacity: 1.0, transform: Matrix3x2 { M11: w / n as f32, M12: 0.0, M21: 0.0, M22: 1.0, M31: x, M32: 0.0 } };
            let bitmap = D2D1_BITMAP_BRUSH_PROPERTIES { extendModeX: D2D1_EXTEND_MODE_CLAMP, extendModeY: D2D1_EXTEND_MODE_CLAMP, interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR };
            self.rt.CreateBitmapBrush(&b, Some(&bitmap), Some(&brush)).ok()
        }
    }

    /// Draws a line in the Bloom style: one soft edge of light runs along each row, words rise as
    /// they are sung, and the letters of held words swell and glow in turn.
    pub fn lyric(&mut self, laid: &Laid, units: &[Unit], x: f32, y: f32, l: &Light) {
        if l.opacity < 0.01 || self.dry {
            return;
        }
        let (size, t) = (laid.size, l.time);
        let edge = size * bloom::EDGE;
        // At rest the letters stand on whole pixels, before they're sung and after. On the way there it eases in.
        let base = units.first().and_then(|u| self.shaped(&u.text, size, true)).map_or(0.0, |s| s.base);
        let near = (1.0 - l.to_go.abs() * self.scale / 4.0).clamp(0.0, 1.0);
        let up = size * bloom::LIFT * l.lift;
        let up = if up * self.scale < 0.25 { up } else { (up * self.scale).round().max(1.0) / self.scale };
        for row in 0..laid.rows {
            let pieces: Vec<&Piece> = laid.pieces.iter().filter(|p| p.row == row).collect();
            let (Some(first), Some(last)) = (pieces.first(), pieces.last()) else { continue };
            // Where the light has got to on this row
            let mut lit = first.x - edge;
            if l.words {
                lit = lit.max(laid.lit(units, row, t));
                let last = &units[last.unit];
                let (from, over) = if l.prompt { let o = 0.2f64.min((last.end - last.start) * 0.5).max(0.01); (last.end - o, o) } else { (last.end, 0.35) };
                if t > from {
                    lit += edge * 1.2 * ((t - from) / over).min(1.0) as f32;
                }
            }
            let (bright, dim) = if l.words { (1.0, l.dim) } else { (l.dim + (1.0 - l.dim) * l.whole, l.dim + (1.0 - l.dim) * l.whole) };
            // The light's soft edge, and the soft ends of a line that slides through a window
            let from = x + lit - edge * 0.35;
            let shade = |px: f32| dim + (bright - dim) * (1.0 - ((px - from) / edge).clamp(0.0, 1.0));
            let brush = match l.window {
                None => self.strip(from, edge, 24, |k| shade(from + k * edge) * l.opacity),
                Some((wx, ww)) => {
                    // An end only fades when there's more of the line past it, so the first word and the last are whole
                    let (before, after) = (((wx - x) / size).clamp(0.0, 1.0), ((x + laid.width - wx - ww) / size).clamp(0.0, 1.0));
                    let soft = |more: f32, room: f32| 1.0 - more * (1.0 - (room / size).min(1.0));
                    self.strip(wx, ww, 300, |k| shade(wx + k * ww) * l.opacity * soft(before, k * ww).min(soft(after, (1.0 - k) * ww)))
                }
            };
            let Some(brush) = brush else { break };

            for p in pieces {
                let u = &units[p.unit];
                let top = y + laid.row_h * row as f32;
                let top = top + near * self.snap(top + l.to_go + base);
                let rise = |from: f64| if l.words { up * bloom::lift(t - from) } else { 0.0 };
                if u.letters.is_empty() {
                    self.glyphs(&u.text, x + p.x, top - rise(u.start), size, &brush, l);
                    continue;
                }
                let held = u.end - u.start;
                let grow = if l.swell { bloom::swell_scale(held) } else { 0.0 };
                let swells: Vec<f32> = u.letters.iter().map(|n| if l.words { bloom::swell(n.1, held, t) } else { 0.0 }).collect();
                // Letters push their neighbours away from the middle of the word
                let extra: Vec<f32> = p.letters.iter().zip(&swells).map(|((_, w), s)| w * grow * s).collect();
                let mut push = -extra.iter().sum::<f32>() / 2.0;
                for (k, (c, from, _)) in u.letters.iter().enumerate() {
                    let (lx, lw) = p.letters[k];
                    let (cx, cy) = (x + p.x + lx + push + extra[k] / 2.0, top - rise(*from));
                    if swells[k] > 0.02 {
                        let glow = 0.15 * l.glow * swells[k] * l.opacity;
                        for wide in [0.05, 0.12, 0.2, 0.3] {
                            self.edge(c, cx, cy, size, size * wide, with(WHITE, glow));
                        }
                        self.place(1.0 + grow * swells[k], cx + lw / 2.0, cy + laid.row_h * 0.8);
                    }
                    self.glyphs(c, cx, cy, size, &brush, l);
                    self.place(1.0, 0.0, 0.0);
                    push += extra[k];
                }
            }
        }
    }

    fn glyphs(&mut self, text: &str, x: f32, y: f32, size: f32, brush: &ID2D1BitmapBrush, l: &Light) {
        if l.shadow {
            let far = (size * 0.045).max(1.0);
            for (wide, a) in [(4.4, 0.1), (3.0, 0.14), (1.6, 0.2)] {
                self.edge(text, x, y + far * 0.5, size, far * wide, [0.0, 0.0, 0.0, a * l.opacity]);
            }
        }
        for g in self.outline_at(text, x, y, size) {
            unsafe { self.rt.FillGeometry(&g, brush, None) };
        }
    }

    /// A soft line around letters, for their shadow and glow.
    fn edge(&mut self, text: &str, x: f32, y: f32, size: f32, width: f32, c: Color) {
        let Some(b) = self.brush(c) else { return };
        for g in self.outline_at(text, x, y, size) {
            unsafe { self.rt.DrawGeometry(&g, &b, width, &self.round) };
        }
    }

    /// The letters as shapes. Those can sit anywhere between pixels, where ordinary text jumps from one
    /// to the next, which shows when lines move slowly.
    fn outline_at(&mut self, text: &str, x: f32, y: f32, size: f32) -> Vec<ID2D1TransformedGeometry> {
        let Some(s) = self.shaped(text, size, true) else { return vec![] };
        let key = (format!("{text}{}", self.case as u8), (size * 8.0) as u32);
        if !self.outlines.contains_key(&key) {
            let shapes = Rc::new(RefCell::new(Vec::new()));
            let to: IDWriteTextRenderer = Outliner { d2d: self.d2d.clone(), shapes: shapes.clone() }.into();
            let _ = unsafe { s.layout.Draw(None, &to, 0.0, 0.0) };
            drop(to);
            self.outlines.insert(key.clone(), shapes.take());
        }
        let at = Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: x, M32: y };
        self.outlines[&key].iter().filter_map(|g| unsafe { self.d2d.CreateTransformedGeometry(g, &at) }.ok()).collect()
    }
}

/// Collects a text's letters as shapes.
#[implement(IDWriteTextRenderer)]
struct Outliner {
    d2d: ID2D1Factory,
    shapes: Rc<RefCell<Vec<ID2D1Geometry>>>,
}

impl IDWritePixelSnapping_Impl for Outliner_Impl {
    fn IsPixelSnappingDisabled(&self, _: *const c_void) -> windows::core::Result<BOOL> {
        Ok(true.into())
    }
    fn GetCurrentTransform(&self, _: *const c_void, transform: *mut DWRITE_MATRIX) -> windows::core::Result<()> {
        unsafe { *transform = DWRITE_MATRIX { m11: 1.0, m22: 1.0, ..Default::default() } };
        Ok(())
    }
    fn GetPixelsPerDip(&self, _: *const c_void) -> windows::core::Result<f32> {
        Ok(1.0)
    }
}

impl IDWriteTextRenderer_Impl for Outliner_Impl {
    fn DrawGlyphRun(&self, _: *const c_void, x: f32, y: f32, _: DWRITE_MEASURING_MODE, run: *const DWRITE_GLYPH_RUN, _: *const DWRITE_GLYPH_RUN_DESCRIPTION, _: Ref<IUnknown>) -> windows::core::Result<()> {
        unsafe {
            let run = &*run;
            let Some(face) = run.fontFace.as_ref() else { return Ok(()) };
            let path = self.d2d.CreatePathGeometry()?;
            let sink = path.Open()?;
            let some = |p: *const f32| (!p.is_null()).then_some(p);
            let offsets = (!run.glyphOffsets.is_null()).then_some(run.glyphOffsets);
            face.GetGlyphRunOutline(run.fontEmSize, run.glyphIndices, some(run.glyphAdvances), offsets, run.glyphCount, run.isSideways.as_bool(), run.bidiLevel % 2 == 1, &sink)?;
            sink.Close()?;
            let at = Matrix3x2 { M11: 1.0, M12: 0.0, M21: 0.0, M22: 1.0, M31: x, M32: y };
            self.shapes.borrow_mut().push(self.d2d.CreateTransformedGeometry(&path, &at)?.cast()?);
        }
        Ok(())
    }
    fn DrawUnderline(&self, _: *const c_void, _: f32, _: f32, _: *const DWRITE_UNDERLINE, _: Ref<IUnknown>) -> windows::core::Result<()> {
        Ok(())
    }
    fn DrawStrikethrough(&self, _: *const c_void, _: f32, _: f32, _: *const DWRITE_STRIKETHROUGH, _: Ref<IUnknown>) -> windows::core::Result<()> {
        Ok(())
    }
    fn DrawInlineObject(&self, _: *const c_void, _: f32, _: f32, _: Ref<IDWriteInlineObject>, _: BOOL, _: BOOL, _: Ref<IUnknown>) -> windows::core::Result<()> {
        Ok(())
    }
}
