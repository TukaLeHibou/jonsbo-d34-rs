//! A thin layer over the GDI+ flat API (gdiplus.dll, part of every Windows): anti-aliased shapes and text,
//! private fonts from memory. Enough to paint the window the way the original WinForms app does.

use crate::win::wide;
use std::ptr::null_mut;
use windows_sys::Win32::Graphics::Gdi::HDC;
use windows_sys::Win32::Graphics::GdiPlus::*;

pub fn startup() {
    unsafe {
        let mut token = 0usize;
        let mut input: GdiplusStartupInput = std::mem::zeroed();
        input.GdiplusVersion = 1;
        GdiplusStartup(&mut token, &input, null_mut());
    }
}

/// Font style for Font::system_styled.
pub const BOLD: i32 = 1;

pub struct Font {
    f: *mut GpFont,
    /// Line spacing in pixels (WinForms' Font.Height).
    pub height: f32,
}

impl Font {
    /// A font from an installed family; None if the family isn't there.
    pub fn system(family: &str, px: f32) -> Option<Font> {
        Font::system_styled(family, px, 0)
    }

    /// style: 0 regular, 1 bold.
    pub fn system_styled(family: &str, px: f32, style: i32) -> Option<Font> {
        unsafe {
            let name = wide(family);
            let mut fam = null_mut();
            if GdipCreateFontFamilyFromName(name.as_ptr(), null_mut(), &mut fam) != 0 {
                return None;
            }
            let f = Font::from_family(fam, px, style);
            GdipDeleteFontFamily(fam);
            f
        }
    }

    unsafe fn from_family(fam: *mut GpFontFamily, px: f32, style: i32) -> Option<Font> {
        let mut f = null_mut();
        if GdipCreateFont(fam, px, style, UnitPixel, &mut f) != 0 {
            return None;
        }
        let mut height = 0f32;
        GdipGetFontHeight(f, null_mut(), &mut height);
        Some(Font { f, height: height.ceil() })
    }
}

impl Drop for Font {
    fn drop(&mut self) {
        unsafe { GdipDeleteFont(self.f) };
    }
}

/// A font family loaded from memory (the embedded DSEG7 font), kept for the process lifetime.
pub struct PrivateFamily {
    family: *mut GpFontFamily,
}

impl PrivateFamily {
    pub fn load(data: &'static [u8]) -> Option<PrivateFamily> {
        unsafe {
            let mut collection = null_mut();
            if GdipNewPrivateFontCollection(&mut collection) != 0 {
                return None;
            }
            if GdipPrivateAddMemoryFont(collection, data.as_ptr().cast(), data.len() as i32) != 0 {
                return None;
            }
            let mut family = null_mut();
            let mut found = 0;
            GdipGetFontCollectionFamilyList(collection, 1, &mut family, &mut found);
            (found == 1).then_some(PrivateFamily { family })
        }
    }

    pub fn font(&self, px: f32) -> Option<Font> {
        unsafe { Font::from_family(self.family, px, 0) }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Rect {
        Rect { x, y, w, h }
    }

    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && py >= self.y && px < self.x + self.w && py < self.y + self.h
    }

    pub fn inflate(&self, d: f32) -> Rect {
        Rect::new(self.x - d, self.y - d, self.w + 2.0 * d, self.h + 2.0 * d)
    }

    pub fn right(&self) -> f32 {
        self.x + self.w
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
}

pub struct Gfx {
    g: *mut GpGraphics,
    typographic: *mut GpStringFormat,
}

impl Gfx {
    pub fn from_hdc(hdc: HDC) -> Option<Gfx> {
        unsafe {
            let mut g = null_mut();
            if GdipCreateFromHDC(hdc, &mut g) != 0 {
                return None;
            }
            let mut typographic = null_mut();
            GdipStringFormatGetGenericTypographic(&mut typographic);
            Some(Gfx { g, typographic })
        }
    }

    pub fn clear(&self, color: u32) {
        unsafe { GdipGraphicsClear(self.g, color) };
    }

    pub fn smooth(&self, on: bool) {
        unsafe {
            GdipSetSmoothingMode(self.g, if on { SmoothingModeAntiAlias } else { SmoothingModeNone });
            GdipSetTextRenderingHint(self.g, TextRenderingHintAntiAliasGridFit);
        }
    }

    pub fn scale(&self, z: f32) {
        unsafe { GdipScaleWorldTransform(self.g, z, z, MatrixOrderPrepend) };
    }

    pub fn reset_transform(&self) {
        unsafe { GdipResetWorldTransform(self.g) };
    }

    fn with_brush(&self, color: u32, f: impl FnOnce(*mut GpBrush)) {
        unsafe {
            let mut b = null_mut();
            if GdipCreateSolidFill(color, &mut b) == 0 {
                f(b.cast());
                GdipDeleteBrush(b.cast());
            }
        }
    }

    fn with_pen(&self, color: u32, width: f32, f: impl FnOnce(*mut GpPen)) {
        unsafe {
            let mut p = null_mut();
            if GdipCreatePen1(color, width, UnitWorld, &mut p) == 0 {
                f(p);
                GdipDeletePen(p);
            }
        }
    }

    fn with_round(&self, r: Rect, radius: f32, f: impl FnOnce(*mut GpPath)) {
        unsafe {
            let mut p = null_mut();
            if GdipCreatePath(FillModeAlternate, &mut p) != 0 {
                return;
            }
            let d = radius * 2.0;
            GdipAddPathArc(p, r.x, r.y, d, d, 180.0, 90.0);
            GdipAddPathArc(p, r.right() - d, r.y, d, d, 270.0, 90.0);
            GdipAddPathArc(p, r.right() - d, r.bottom() - d, d, d, 0.0, 90.0);
            GdipAddPathArc(p, r.x, r.bottom() - d, d, d, 90.0, 90.0);
            GdipClosePathFigure(p);
            f(p);
            GdipDeletePath(p);
        }
    }

    pub fn fill_rect(&self, color: u32, r: Rect) {
        self.with_brush(color, |b| unsafe {
            GdipFillRectangle(self.g, b, r.x, r.y, r.w, r.h);
        });
    }

    pub fn fill_ellipse(&self, color: u32, r: Rect) {
        self.with_brush(color, |b| unsafe {
            GdipFillEllipse(self.g, b, r.x, r.y, r.w, r.h);
        });
    }

    pub fn line(&self, color: u32, width: f32, x1: f32, y1: f32, x2: f32, y2: f32) {
        self.with_pen(color, width, |p| unsafe {
            GdipDrawLine(self.g, p, x1, y1, x2, y2);
        });
    }

    pub fn outline(&self, color: u32, r: Rect) {
        self.with_pen(color, 1.0, |p| unsafe {
            GdipDrawRectangle(self.g, p, r.x, r.y, r.w, r.h);
        });
    }

    pub fn fill_round(&self, color: u32, r: Rect, radius: f32) {
        self.with_brush(color, |b| {
            self.with_round(r, radius, |p| unsafe {
                GdipFillPath(self.g, b, p);
            })
        });
    }

    pub fn draw_round(&self, color: u32, width: f32, r: Rect, radius: f32) {
        self.with_pen(color, width, |pen| {
            self.with_round(r, radius, |p| unsafe {
                GdipDrawPath(self.g, pen, p);
            })
        });
    }

    /// Fills a rounded rectangle with a linear gradient from (x1, y1) in `from` to (x2, y2) in `to`.
    #[allow(clippy::too_many_arguments)]
    pub fn fill_round_gradient(&self, r: Rect, radius: f32, from: u32, to: u32, x1: f32, y1: f32, x2: f32, y2: f32) {
        unsafe {
            let (p1, p2) = (PointF { X: x1, Y: y1 }, PointF { X: x2, Y: y2 });
            let mut b = null_mut();
            if GdipCreateLineBrush(&p1, &p2, from, to, WrapModeTileFlipXY, &mut b) != 0 {
                return;
            }
            self.with_round(r, radius, |p| {
                GdipFillPath(self.g, b.cast(), p);
            });
            GdipDeleteBrush(b.cast());
        }
    }

    pub fn fill_polygon(&self, color: u32, points: &[(f32, f32)]) {
        let pts: Vec<PointF> = points.iter().map(|&(x, y)| PointF { X: x, Y: y }).collect();
        self.with_brush(color, |b| unsafe {
            GdipFillPolygon(self.g, b, pts.as_ptr(), pts.len() as i32, FillModeAlternate);
        });
    }

    /// Restricts drawing to a rounded rectangle until reset_clip.
    pub fn clip_round(&self, r: Rect, radius: f32) {
        self.with_round(r, radius, |p| unsafe {
            GdipSetClipPath(self.g, p, CombineModeReplace);
        });
    }

    pub fn reset_clip(&self) {
        unsafe { GdipResetClip(self.g) };
    }

    /// Draws text with its top-left at (x, y), typographic layout (no padding).
    pub fn text(&self, font: &Font, s: &str, color: u32, x: f32, y: f32) {
        let w: Vec<u16> = s.encode_utf16().collect();
        let layout = RectF { X: x, Y: y, Width: 0.0, Height: 0.0 };
        self.with_brush(color, |b| unsafe {
            GdipDrawString(self.g, w.as_ptr(), w.len() as i32, font.f, &layout, self.typographic, b);
        });
    }

    /// Width and height of the text, typographic layout.
    pub fn measure(&self, font: &Font, s: &str) -> (f32, f32) {
        let w: Vec<u16> = s.encode_utf16().collect();
        let layout = RectF { X: 0.0, Y: 0.0, Width: 0.0, Height: 0.0 };
        let mut bbox = RectF { X: 0.0, Y: 0.0, Width: 0.0, Height: 0.0 };
        unsafe {
            GdipMeasureString(self.g, w.as_ptr(), w.len() as i32, font.f, &layout, self.typographic, &mut bbox, null_mut(), null_mut());
        }
        (bbox.Width, bbox.Height)
    }
}

impl Drop for Gfx {
    fn drop(&mut self) {
        unsafe { GdipDeleteGraphics(self.g) };
    }
}
