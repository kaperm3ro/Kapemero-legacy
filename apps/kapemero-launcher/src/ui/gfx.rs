//! Thin Direct2D / DirectWrite layer. One `Res` per render target; everything drawn goes through it.
//!
//! Layout units are DIPs (1280x760); the render target DPI does the scaling.

use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HWND};
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Imaging::*;
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};
use windows::core::{HSTRING, Interface, Result, w};
use windows_numerics::{Matrix3x2, Vector2};

use super::theme;

/// Balanced RAII COM STA initializer so `CoInitializeEx` is always paired with `CoUninitialize`.
pub struct ComGuard {
    active: bool,
}

impl ComGuard {
    pub fn new() -> Self {
        // SAFETY: STA initialization for UI/WIC/Shell operations on the current thread.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        Self { active: hr.is_ok() }
    }
}

impl Drop for ComGuard {
    fn drop(&mut self) {
        if self.active {
            // SAFETY: balanced with successful `CoInitializeEx` on the same thread.
            unsafe { CoUninitialize() };
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
    pub fn inset(&self, d: f32) -> Rect {
        Rect::new(self.x + d, self.y + d, (self.w - 2.0 * d).max(0.0), (self.h - 2.0 * d).max(0.0))
    }
    pub fn offset(&self, dx: f32, dy: f32) -> Rect {
        Rect::new(self.x + dx, self.y + dy, self.w, self.h)
    }
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w / 2.0, self.y + self.h / 2.0)
    }
    fn d2d(&self) -> D2D_RECT_F {
        D2D_RECT_F { left: self.x, top: self.y, right: self.x + self.w, bottom: self.y + self.h }
    }
    fn rounded(&self, r: f32) -> D2D1_ROUNDED_RECT {
        D2D1_ROUNDED_RECT { rect: self.d2d(), radiusX: r, radiusY: r }
    }
}

pub type Color = D2D1_COLOR_F;

pub fn col(hex: u32, a: f32) -> Color {
    D2D1_COLOR_F {
        r: ((hex >> 16) & 0xFF) as f32 / 255.0,
        g: ((hex >> 8) & 0xFF) as f32 / 255.0,
        b: (hex & 0xFF) as f32 / 255.0,
        a: a.clamp(0.0, 1.0),
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub enum FontKind {
    Ui,
    Icon,
    Mono,
}

#[derive(Clone, Copy)]
pub struct Font {
    pub size: f32,
    pub weight: u16,
    pub kind: FontKind,
}

impl Font {
    pub const fn text(size: f32, weight: u16) -> Self {
        Self { size, weight, kind: FontKind::Ui }
    }
    pub const fn icon(size: f32) -> Self {
        Self { size, weight: 400, kind: FontKind::Icon }
    }
    pub const fn mono(size: f32) -> Self {
        Self { size, weight: 400, kind: FontKind::Mono }
    }
}

pub struct Gfx {
    pub factory: ID2D1Factory,
    pub dw: IDWriteFactory,
}

impl Gfx {
    pub fn new() -> Result<Self> {
        // SAFETY: plain factory creation.
        unsafe {
            Ok(Self {
                factory: D2D1CreateFactory::<ID2D1Factory>(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?,
                dw: DWriteCreateFactory::<IDWriteFactory>(DWRITE_FACTORY_TYPE_SHARED)?,
            })
        }
    }

    pub fn wic_target(&self, wic: &IWICBitmap, dpi: f32) -> Result<ID2D1RenderTarget> {
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            dpiX: dpi,
            dpiY: dpi,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        // SAFETY: valid WIC bitmap and property struct.
        unsafe { self.factory.CreateWicBitmapRenderTarget(wic, &props) }
    }

    pub fn hwnd_target(&self, hwnd: HWND, px_w: u32, px_h: u32, dpi: f32) -> Result<ID2D1HwndRenderTarget> {
        let props = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_DEFAULT,
            pixelFormat: D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_UNKNOWN, alphaMode: D2D1_ALPHA_MODE_IGNORE },
            dpiX: dpi,
            dpiY: dpi,
            usage: D2D1_RENDER_TARGET_USAGE_NONE,
            minLevel: D2D1_FEATURE_LEVEL_DEFAULT,
        };
        let hp = D2D1_HWND_RENDER_TARGET_PROPERTIES {
            hwnd,
            pixelSize: D2D_SIZE_U { width: px_w, height: px_h },
            presentOptions: D2D1_PRESENT_OPTIONS_NONE,
        };
        // SAFETY: valid window handle and property structs.
        unsafe { self.factory.CreateHwndRenderTarget(&props, &hp) }
    }
}

/// Device-dependent resources for one render target.
pub struct Res {
    pub rt: ID2D1RenderTarget,
    pub hwnd_rt: Option<ID2D1HwndRenderTarget>,
    dw: IDWriteFactory,
    pub factory: ID2D1Factory,
    brush: ID2D1SolidColorBrush,
    _grad_stops: ID2D1GradientStopCollection,
    grad: ID2D1LinearGradientBrush,
    fmts: RefCell<HashMap<(u32, u16, FontKind), IDWriteTextFormat>>,
    trim_signs: RefCell<HashMap<(u32, u16, FontKind), IDWriteInlineObject>>,
    bitmap_brush_cache: RefCell<Option<(usize, ID2D1BitmapBrush)>>,
    /// Global opacity multiplier (page transitions).
    alpha: Cell<f32>,
    pub bg: RefCell<Option<ID2D1Bitmap>>,
    pub banner: RefCell<Option<ID2D1Bitmap>>,
    pub glow: RefCell<Option<ID2D1Bitmap>>,
}

fn vec2(x: f32, y: f32) -> Vector2 {
    Vector2 { X: x, Y: y }
}

impl Res {
    pub fn new(gfx: &Gfx, rt: ID2D1RenderTarget, hwnd_rt: Option<ID2D1HwndRenderTarget>) -> Result<Self> {
        // SAFETY: resources are created on the render target they are used with.
        unsafe {
            rt.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let brush = rt.CreateSolidColorBrush(&col(theme::TEXT, 1.0), None)?;
            let stops: Vec<D2D1_GRADIENT_STOP> =
                theme::GRADIENT.iter().map(|&(p, c)| D2D1_GRADIENT_STOP { position: p, color: col(c, 1.0) }).collect();
            let grad_stops = rt.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
            let grad = rt.CreateLinearGradientBrush(
                &D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: vec2(0.0, 0.0), endPoint: vec2(100.0, 100.0) },
                None,
                &grad_stops,
            )?;
            Ok(Self {
                rt,
                hwnd_rt,
                dw: gfx.dw.clone(),
                factory: gfx.factory.clone(),
                brush,
                _grad_stops: grad_stops,
                grad,
                fmts: RefCell::new(HashMap::new()),
                trim_signs: RefCell::new(HashMap::new()),
                bitmap_brush_cache: RefCell::new(None),
                alpha: Cell::new(1.0),
                bg: RefCell::new(None),
                banner: RefCell::new(None),
                glow: RefCell::new(None),
            })
        }
    }

    pub fn set_alpha(&self, a: f32) {
        self.alpha.set(a.clamp(0.0, 1.0));
    }

    fn solid(&self, mut c: Color) -> &ID2D1SolidColorBrush {
        c.a *= self.alpha.get();
        // SAFETY: the brush belongs to this render target.
        unsafe { self.brush.SetColor(&c) };
        &self.brush
    }

    pub fn begin(&self, clear: u32) {
        // SAFETY: balanced with `end`.
        unsafe {
            self.rt.BeginDraw();
            self.rt.Clear(Some(&col(clear, 1.0)));
        }
    }

    /// Ends the frame; `Err` means the target was lost and must be recreated.
    pub fn end(&self) -> Result<()> {
        // SAFETY: balanced with `begin`.
        unsafe { self.rt.EndDraw(None, None) }
    }

    pub fn translate(&self, dx: f32, dy: f32) {
        // SAFETY: plain state change.
        unsafe { self.rt.SetTransform(&Matrix3x2::translation(dx, dy)) };
    }

    pub fn reset_transform(&self) {
        // SAFETY: plain state change.
        unsafe { self.rt.SetTransform(&Matrix3x2::identity()) };
    }

    pub fn clip(&self, r: Rect) {
        // SAFETY: popped by `unclip`.
        unsafe { self.rt.PushAxisAlignedClip(&r.d2d(), D2D1_ANTIALIAS_MODE_PER_PRIMITIVE) };
    }

    pub fn unclip(&self) {
        // SAFETY: pairs with `clip`.
        unsafe { self.rt.PopAxisAlignedClip() };
    }

    pub fn fill_rr(&self, r: Rect, rad: f32, c: Color) {
        let b = self.solid(c);
        // SAFETY: valid brush on this target.
        unsafe { self.rt.FillRoundedRectangle(&r.rounded(rad), b) };
    }

    pub fn stroke_rr(&self, r: Rect, rad: f32, width: f32, c: Color) {
        let b = self.solid(c);
        // SAFETY: valid brush on this target.
        unsafe { self.rt.DrawRoundedRectangle(&r.rounded(rad), b, width, None) };
    }

    fn grad_for(&self, r: Rect, opacity: f32) -> &ID2D1LinearGradientBrush {
        // 135 degrees: top-left to bottom-right of the rectangle.
        // SAFETY: the brush belongs to this render target.
        unsafe {
            self.grad.SetStartPoint(vec2(r.x, r.y));
            self.grad.SetEndPoint(vec2(r.x + r.w, r.y + r.h));
            self.grad.SetOpacity(opacity * self.alpha.get());
        }
        &self.grad
    }

    /// Signature gradient fill (CTA, active borders and slider fills only).
    pub fn fill_rr_grad(&self, r: Rect, rad: f32, opacity: f32) {
        let b = self.grad_for(r, opacity);
        // SAFETY: valid brush on this target.
        unsafe { self.rt.FillRoundedRectangle(&r.rounded(rad), b) };
    }

    pub fn stroke_rr_grad(&self, r: Rect, rad: f32, width: f32, opacity: f32) {
        let b = self.grad_for(r, opacity);
        // SAFETY: valid brush on this target.
        unsafe { self.rt.DrawRoundedRectangle(&r.rounded(rad), b, width, None) };
    }

    pub fn fill_ellipse(&self, cx: f32, cy: f32, rx: f32, ry: f32, c: Color) {
        let b = self.solid(c);
        let e = D2D1_ELLIPSE { point: vec2(cx, cy), radiusX: rx, radiusY: ry };
        // SAFETY: valid brush on this target.
        unsafe { self.rt.FillEllipse(&e, b) };
    }

    pub fn stroke_ellipse(&self, cx: f32, cy: f32, rx: f32, ry: f32, width: f32, c: Color) {
        let b = self.solid(c);
        let e = D2D1_ELLIPSE { point: vec2(cx, cy), radiusX: rx, radiusY: ry };
        // SAFETY: valid brush on this target.
        unsafe { self.rt.DrawEllipse(&e, b, width, None) };
    }

    pub fn fill_rect(&self, r: Rect, c: Color) {
        let b = self.solid(c);
        // SAFETY: valid brush on this target.
        unsafe { self.rt.FillRectangle(&r.d2d(), b) };
    }

    pub fn line(&self, x0: f32, y0: f32, x1: f32, y1: f32, width: f32, c: Color) {
        let b = self.solid(c);
        // SAFETY: valid brush on this target.
        unsafe { self.rt.DrawLine(vec2(x0, y0), vec2(x1, y1), b, width, None) };
    }

    /// Vertical linear gradient with explicit stops (used by baked art only).
    pub fn fill_vgrad(&self, r: Rect, stops: &[(f32, u32, f32)]) {
        let st: Vec<D2D1_GRADIENT_STOP> =
            stops.iter().map(|&(p, c, a)| D2D1_GRADIENT_STOP { position: p, color: col(c, a) }).collect();
        // SAFETY: resources created and used on this target.
        unsafe {
            let Ok(coll) = self.rt.CreateGradientStopCollection(&st, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) else { return };
            let props = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: vec2(r.x, r.y), endPoint: vec2(r.x, r.bottom()) };
            if let Ok(b) = self.rt.CreateLinearGradientBrush(&props, None, &coll) {
                b.SetOpacity(self.alpha.get());
                self.rt.FillRectangle(&r.d2d(), &b);
            }
        }
    }

    /// Radial gradient disc: `stops` are (position, rgb, alpha).
    pub fn fill_radial(&self, cx: f32, cy: f32, rx: f32, ry: f32, stops: &[(f32, u32, f32)]) {
        let st: Vec<D2D1_GRADIENT_STOP> =
            stops.iter().map(|&(p, c, a)| D2D1_GRADIENT_STOP { position: p, color: col(c, a) }).collect();
        // SAFETY: resources created and used on this target.
        unsafe {
            let Ok(coll) = self.rt.CreateGradientStopCollection(&st, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) else { return };
            let props = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                center: vec2(cx, cy),
                gradientOriginOffset: vec2(0.0, 0.0),
                radiusX: rx,
                radiusY: ry,
            };
            if let Ok(b) = self.rt.CreateRadialGradientBrush(&props, None, &coll) {
                b.SetOpacity(self.alpha.get());
                let e = D2D1_ELLIPSE { point: vec2(cx, cy), radiusX: rx, radiusY: ry };
                self.rt.FillEllipse(&e, &b);
            }
        }
    }

    pub fn bitmap(&self, b: &ID2D1Bitmap, r: Rect, opacity: f32) {
        // SAFETY: bitmap created on a compatible target.
        unsafe {
            self.rt.DrawBitmap(b, Some(&r.d2d()), opacity * self.alpha.get(), D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
        }
    }

    fn format(&self, f: Font) -> Option<IDWriteTextFormat> {
        let key = ((f.size * 10.0) as u32, f.weight, f.kind);
        if let Some(t) = self.fmts.borrow().get(&key) {
            return Some(t.clone());
        }
        let family = match f.kind {
            FontKind::Ui => w!("Segoe UI"),
            FontKind::Icon => w!("Segoe MDL2 Assets"),
            FontKind::Mono => w!("Consolas"),
        };
        // SAFETY: plain DirectWrite call.
        let fmt = unsafe {
            self.dw.CreateTextFormat(
                family,
                None::<&IDWriteFontCollection>,
                DWRITE_FONT_WEIGHT(i32::from(f.weight)),
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                f.size,
                w!("pt-BR"),
            )
        }
        .ok()?;
        self.fmts.borrow_mut().insert(key, fmt.clone());
        Some(fmt)
    }

    fn trimming_sign(&self, f: Font) -> Option<IDWriteInlineObject> {
        let key = ((f.size * 10.0) as u32, f.weight, f.kind);
        if let Some(sign) = self.trim_signs.borrow().get(&key) {
            return Some(sign.clone());
        }
        let fmt = self.format(f)?;
        // SAFETY: cached per font format to avoid per-frame COM churn.
        let sign = unsafe { self.dw.CreateEllipsisTrimmingSign(&fmt) }.ok()?;
        self.trim_signs.borrow_mut().insert(key, sign.clone());
        Some(sign)
    }

    fn layout(&self, s: &str, f: Font, mw: f32, mh: f32, al: Align, wrap: bool) -> Option<IDWriteTextLayout> {
        let fmt = self.format(f)?;
        let wide: Vec<u16> = s.encode_utf16().collect();
        // SAFETY: plain DirectWrite calls on a layout we own.
        unsafe {
            let l = self.dw.CreateTextLayout(&wide, &fmt, mw.max(1.0), mh.max(1.0)).ok()?;
            let _ = l.SetTextAlignment(match al {
                Align::Left => DWRITE_TEXT_ALIGNMENT_LEADING,
                Align::Center => DWRITE_TEXT_ALIGNMENT_CENTER,
                Align::Right => DWRITE_TEXT_ALIGNMENT_TRAILING,
            });
            let _ = l.SetParagraphAlignment(if wrap { DWRITE_PARAGRAPH_ALIGNMENT_NEAR } else { DWRITE_PARAGRAPH_ALIGNMENT_CENTER });
            let _ = l.SetWordWrapping(if wrap { DWRITE_WORD_WRAPPING_WRAP } else { DWRITE_WORD_WRAPPING_NO_WRAP });
            Some(l)
        }
    }

    /// Single-line text, vertically centred in `r`.
    pub fn text(&self, s: &str, r: Rect, f: Font, c: Color, al: Align) {
        if s.is_empty() {
            return;
        }
        let Some(l) = self.layout(s, f, r.w, r.h, al, false) else { return };
        let b = self.solid(c);
        // SAFETY: valid layout and brush.
        unsafe { self.rt.DrawTextLayout(vec2(r.x, r.y), &l, b, D2D1_DRAW_TEXT_OPTIONS_NONE) };
    }

    /// Wrapped paragraph anchored at the top of `r`.
    pub fn paragraph(&self, s: &str, r: Rect, f: Font, c: Color) {
        let Some(l) = self.layout(s, f, r.w, r.h, Align::Left, true) else { return };
        let b = self.solid(c);
        // SAFETY: valid layout and brush.
        unsafe { self.rt.DrawTextLayout(vec2(r.x, r.y), &l, b, D2D1_DRAW_TEXT_OPTIONS_NONE) };
    }

    /// Width and height of `s` laid out on one line.
    pub fn measure(&self, s: &str, f: Font) -> (f32, f32) {
        let Some(l) = self.layout(s, f, 4000.0, 200.0, Align::Left, false) else { return (0.0, 0.0) };
        let mut m = DWRITE_TEXT_METRICS::default();
        // SAFETY: valid layout, writable metrics.
        unsafe {
            let _ = l.GetMetrics(&mut m);
        }
        (m.widthIncludingTrailingWhitespace, m.height)
    }

    /// Renders `draw` once into an off-screen bitmap of `w` x `h` DIPs.
    pub fn bake(&self, gfx: &Gfx, w: f32, h: f32, draw: impl FnOnce(&Res)) -> Option<ID2D1Bitmap> {
        // SAFETY: compatible bitmap target of this render target.
        unsafe {
            let size = D2D_SIZE_F { width: w, height: h };
            let t = self.rt.CreateCompatibleRenderTarget(Some(&size), None, None, D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE).ok()?;
            let sub = Res::new(gfx, t.cast().ok()?, None).ok()?;
            sub.rt.BeginDraw();
            sub.rt.Clear(Some(&col(0, 0.0)));
            draw(&sub);
            sub.rt.EndDraw(None, None).ok()?;
            t.GetBitmap().ok()
        }
    }

    pub fn fill_poly(&self, pts: &[(f32, f32)], c: Color) {
        if pts.len() < 3 {
            return;
        }
        // SAFETY: path geometry built and filled on this target.
        unsafe {
            let Ok(geom) = self.factory.CreatePathGeometry() else { return };
            let Ok(sink) = geom.Open() else { return };
            sink.SetFillMode(D2D1_FILL_MODE_WINDING);
            sink.BeginFigure(vec2(pts[0].0, pts[0].1), D2D1_FIGURE_BEGIN_FILLED);
            for &(x, y) in &pts[1..] {
                sink.AddLine(vec2(x, y));
            }
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            if sink.Close().is_ok() {
                let b = self.solid(c);
                self.rt.FillGeometry(&geom, b, None::<&ID2D1Brush>);
            }
        }
    }

    pub fn stroke_curve(&self, p0: (f32, f32), p1: (f32, f32), p2: (f32, f32), width: f32, c: Color) {
        // SAFETY: path geometry built and stroked on this target.
        unsafe {
            let Ok(geom) = self.factory.CreatePathGeometry() else { return };
            let Ok(sink) = geom.Open() else { return };
            sink.BeginFigure(vec2(p0.0, p0.1), D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                point1: vec2(p1.0, p1.1),
                point2: vec2(p2.0, p2.1),
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
            if sink.Close().is_ok() {
                let b = self.solid(c);
                self.rt.DrawGeometry(&geom, b, width, None);
            }
        }
    }

    pub fn fill_bezier_leaf(&self, start: (f32, f32), c1: (f32, f32), tip: (f32, f32), c2: (f32, f32), c: Color) {
        // SAFETY: path geometry leaf built and filled on this target.
        unsafe {
            let Ok(geom) = self.factory.CreatePathGeometry() else { return };
            let Ok(sink) = geom.Open() else { return };
            sink.BeginFigure(vec2(start.0, start.1), D2D1_FIGURE_BEGIN_FILLED);
            sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                point1: vec2(c1.0, c1.1),
                point2: vec2(tip.0, tip.1),
            });
            sink.AddQuadraticBezier(&D2D1_QUADRATIC_BEZIER_SEGMENT {
                point1: vec2(c2.0, c2.1),
                point2: vec2(start.0, start.1),
            });
            sink.EndFigure(D2D1_FIGURE_END_CLOSED);
            if sink.Close().is_ok() {
                let b = self.solid(c);
                self.rt.FillGeometry(&geom, b, None::<&ID2D1Brush>);
            }
        }
    }

    pub fn load_bitmap_file(&self, path: &std::path::Path) -> Option<ID2D1Bitmap> {
        if !path.is_file() {
            return None;
        }
        let _com = ComGuard::new();
        // SAFETY: COM/WIC decoding of user-provided local image file.
        unsafe {
            let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
            let wide = HSTRING::from(path.as_os_str());
            let dec = wic
                .CreateDecoderFromFilename(&wide, None, GENERIC_READ, WICDecodeMetadataCacheOnLoad)
                .ok()?;
            let frame = dec.GetFrame(0).ok()?;
            let conv = wic.CreateFormatConverter().ok()?;
            conv.Initialize(
                &frame,
                &GUID_WICPixelFormat32bppPBGRA,
                WICBitmapDitherTypeNone,
                None::<&IWICPalette>,
                0.0,
                WICBitmapPaletteTypeCustom,
            )
            .ok()?;
            self.rt.CreateBitmapFromWicBitmap(&conv, None).ok()
        }
    }

    pub fn bitmap_cover(&self, b: &ID2D1Bitmap, dst: Rect, opacity: f32) {
        // SAFETY: queries bitmap size and blits preserving aspect ratio (cover crop).
        unsafe {
            let sz = b.GetSize();
            if sz.width <= 0.0 || sz.height <= 0.0 {
                return;
            }
            let dst_ar = dst.w / dst.h;
            let src_ar = sz.width / sz.height;
            let src = if src_ar > dst_ar {
                let w = sz.height * dst_ar;
                let x = (sz.width - w) * 0.5;
                D2D_RECT_F { left: x, top: 0.0, right: x + w, bottom: sz.height }
            } else {
                let h = sz.width / dst_ar;
                let y = (sz.height - h) * 0.5;
                D2D_RECT_F { left: 0.0, top: y, right: sz.width, bottom: y + h }
            };
            self.rt.DrawBitmap(
                b,
                Some(&dst.d2d()),
                opacity * self.alpha.get(),
                D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                Some(&src),
            );
        }
    }

    /// Rounded cover-cropped bitmap fill via cached `ID2D1BitmapBrush` (zero per-frame brush allocation).
    pub fn bitmap_cover_rounded(&self, b: &ID2D1Bitmap, dst: Rect, rad: f32, opacity: f32) {
        // SAFETY: reuses cached bitmap brush bound to this render target.
        unsafe {
            let sz = b.GetSize();
            if sz.width <= 0.0 || sz.height <= 0.0 || dst.w <= 0.0 || dst.h <= 0.0 {
                return;
            }
            let scale = (dst.w / sz.width).max(dst.h / sz.height);
            let draw_w = sz.width * scale;
            let draw_h = sz.height * scale;
            let ox = dst.x + (dst.w - draw_w) * 0.5;
            let oy = dst.y + (dst.h - draw_h) * 0.5;
            let transform = Matrix3x2 {
                M11: scale,
                M12: 0.0,
                M21: 0.0,
                M22: scale,
                M31: ox,
                M32: oy,
            };
            let op = (opacity * self.alpha.get()).clamp(0.0, 1.0);
            let key = b.as_raw() as usize;

            let brush = {
                let mut cache = self.bitmap_brush_cache.borrow_mut();
                if let Some((cached_key, cached_brush)) = cache.as_ref()
                    && *cached_key == key
                {
                    Some(cached_brush.clone())
                } else {
                    let bprops = D2D1_BITMAP_BRUSH_PROPERTIES {
                        extendModeX: D2D1_EXTEND_MODE_CLAMP,
                        extendModeY: D2D1_EXTEND_MODE_CLAMP,
                        interpolationMode: D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    };
                    if let Ok(created) = self.rt.CreateBitmapBrush(b, Some(&bprops), None) {
                        *cache = Some((key, created.clone()));
                        Some(created)
                    } else {
                        None
                    }
                }
            };
            if let Some(brush) = brush {
                brush.SetTransform(&transform);
                brush.SetOpacity(op);
                self.rt.FillRoundedRectangle(&dst.rounded(rad), &brush);
            } else {
                self.bitmap_cover(b, dst, opacity);
            }
        }
    }

    pub fn text_ellipsis(&self, s: &str, r: Rect, f: Font, c: Color, al: Align) {
        if s.is_empty() {
            return;
        }
        let Some(l) = self.layout(s, f, r.w, r.h, al, false) else { return };
        let trim = DWRITE_TRIMMING {
            granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
            delimiter: 0,
            delimiterCount: 0,
        };
        // SAFETY: sets cached ellipsis trimming sign on owned layout.
        unsafe {
            if let Some(sign) = self.trimming_sign(f) {
                let _ = l.SetTrimming(&trim, &sign);
            }
            let b = self.solid(c);
            self.rt.DrawTextLayout(vec2(r.x, r.y), &l, b, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
    }

    pub fn mono_paragraph(&self, s: &str, r: Rect, size: f32, c: Color) {
        let Some(fmt) = self.format(Font::mono(size)) else {
            self.paragraph(s, r, Font::text(size, 400), c);
            return;
        };
        let wide: Vec<u16> = s.encode_utf16().collect();
        // SAFETY: draws paragraph using cached Consolas DirectWrite text format.
        unsafe {
            let Ok(l) = self.dw.CreateTextLayout(&wide, &fmt, r.w.max(1.0), r.h.max(1.0)) else { return };
            let _ = l.SetWordWrapping(DWRITE_WORD_WRAPPING_WRAP);
            let b = self.solid(c);
            self.rt.DrawTextLayout(vec2(r.x, r.y), &l, b, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
    }
}

pub fn create_wic_bitmap(w: u32, h: u32) -> Result<(IWICImagingFactory, IWICBitmap)> {
    // SAFETY: expects COM STA initialized on the current thread (via `ComGuard`).
    unsafe {
        let wic: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let bmp = wic.CreateBitmap(w, h, &GUID_WICPixelFormat32bppPBGRA, WICBitmapCacheOnLoad)?;
        Ok((wic, bmp))
    }
}

pub fn save_wic_png(wic: &IWICImagingFactory, bmp: &IWICBitmap, path: &std::path::Path) -> Result<()> {
    // SAFETY: standard WIC PNG encoding pipeline.
    unsafe {
        let stream = wic.CreateStream()?;
        let wide = HSTRING::from(path.as_os_str());
        stream.InitializeFromFilename(&wide, GENERIC_WRITE.0)?;
        let enc = wic.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        enc.Initialize(&stream, WICBitmapEncoderNoCache)?;
        let mut frame = None;
        let mut bag = None;
        enc.CreateNewFrame(&mut frame, &mut bag)?;
        let frame = frame.ok_or_else(windows::core::Error::empty)?;
        frame.Initialize(bag.as_ref())?;
        let (mut pw, mut ph) = (0u32, 0u32);
        bmp.GetSize(&mut pw, &mut ph)?;
        frame.SetSize(pw, ph)?;
        let mut fmt = GUID_WICPixelFormat32bppPBGRA;
        frame.SetPixelFormat(&mut fmt)?;
        frame.WriteSource(bmp, std::ptr::null())?;
        frame.Commit()?;
        enc.Commit()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rect_hit_and_inset() {
        let r = Rect::new(10.0, 20.0, 100.0, 50.0);
        assert!(r.contains(10.0, 20.0) && r.contains(109.9, 69.9));
        assert!(!r.contains(110.0, 20.0) && !r.contains(9.9, 20.0));
        let i = r.inset(5.0);
        assert_eq!(i, Rect::new(15.0, 25.0, 90.0, 40.0));
    }
}
