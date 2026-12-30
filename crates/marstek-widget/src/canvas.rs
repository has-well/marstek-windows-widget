//! Drawing with Direct2D into a bitmap in memory. All coordinates are in units of 1/96 inch.

use std::{
    cell::{Cell, RefCell},
    ffi::c_void,
};

#[allow(clippy::wildcard_imports, reason = "Direct2D needs dozens of names")]
use windows::{
    Win32::{
        Foundation::RECT,
        Graphics::{
            Direct2D::{Common::*, *},
            DirectWrite::*,
            Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM,
            Gdi::{
                BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC,
                DeleteObject, HBITMAP, HDC, HGDIOBJ, SelectObject,
            },
        },
    },
    core::{Interface, Result, w},
};
use windows_numerics::{Matrix3x2, Vector2};

const DEFAULT_DPI: f32 = 96.0;

/// A color with parts from 0 to 1.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Color {
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub a: f32,
}

impl Color {
    /// From a number like `0xRRGGBB`.
    pub const fn hex(rgb: u32) -> Self {
        Self {
            r: ((rgb >> 16) & 0xFF) as f32 / 255.0,
            g: ((rgb >> 8) & 0xFF) as f32 / 255.0,
            b: (rgb & 0xFF) as f32 / 255.0,
            a: 1.0,
        }
    }

    /// The same color with another opacity.
    pub const fn alpha(self, a: f32) -> Self {
        Self { a, ..self }
    }

    fn native(self, opacity: f32) -> D2D1_COLOR_F {
        D2D1_COLOR_F {
            r: self.r,
            g: self.g,
            b: self.b,
            a: self.a * opacity,
        }
    }
}

/// A rectangle.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    pub const fn new(x: f32, y: f32, width: f32, height: f32) -> Self {
        Self { x, y, width, height }
    }

    pub fn right(&self) -> f32 {
        self.x + self.width
    }

    pub fn bottom(&self) -> f32 {
        self.y + self.height
    }

    pub fn center(&self) -> (f32, f32) {
        (self.x + self.width / 2.0, self.y + self.height / 2.0)
    }

    pub fn contains(&self, (x, y): (f32, f32)) -> bool {
        (self.x..self.right()).contains(&x) && (self.y..self.bottom()).contains(&y)
    }

    /// Larger by `margin` on every side.
    pub fn grown(&self, margin: f32) -> Self {
        Self::new(
            self.x - margin,
            self.y - margin,
            self.width + 2.0 * margin,
            self.height + 2.0 * margin,
        )
    }

    fn native(self) -> D2D_RECT_F {
        D2D_RECT_F {
            left: self.x,
            top: self.y,
            right: self.right(),
            bottom: self.bottom(),
        }
    }
}

/// How a text looks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TextStyle {
    pub size: f32,
    pub is_bold: bool,
    pub is_icon: bool,
    /// Long text continues on the next line instead of ending with an ellipsis.
    pub is_wrapped: bool,
}

/// A text that is ready to be drawn.
#[derive(Debug, Clone)]
pub struct Text {
    layout: IDWriteTextLayout,
    pub width: f32,
    pub height: f32,
}

/// Creates texts and drawings.
#[derive(Debug)]
pub struct Canvas {
    factory: ID2D1Factory,
    fonts: IDWriteFactory,
    target: ID2D1DCRenderTarget,
    round_stroke: ID2D1StrokeStyle,
    background: RefCell<Option<Background>>,
}

/// A part that looks the same in every picture and is drawn only once.
#[derive(Debug)]
struct Background {
    size: (f32, f32),
    scale: f32,
    bitmap: ID2D1Bitmap,
}

impl Canvas {
    /// Connects to Direct2D.
    pub fn new() -> Result<Self> {
        let properties = D2D1_RENDER_TARGET_PROPERTIES {
            r#type: D2D1_RENDER_TARGET_TYPE_SOFTWARE,
            pixelFormat: D2D1_PIXEL_FORMAT {
                format: DXGI_FORMAT_B8G8R8A8_UNORM,
                alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED,
            },
            ..Default::default()
        };
        let stroke = D2D1_STROKE_STYLE_PROPERTIES {
            startCap: D2D1_CAP_STYLE_ROUND,
            endCap: D2D1_CAP_STYLE_ROUND,
            lineJoin: D2D1_LINE_JOIN_ROUND,
            miterLimit: 10.0,
            ..Default::default()
        };
        // SAFETY: the structures live until the calls return.
        unsafe {
            let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let target = factory.CreateDCRenderTarget(&raw const properties)?;
            // Colored fringes of ClearType do not work on a transparent window.
            target.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            let round_stroke = factory.CreateStrokeStyle(&raw const stroke, None)?;
            Ok(Self {
                fonts: DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?,
                factory,
                target,
                round_stroke,
                background: RefCell::new(None),
            })
        }
    }

    /// Prepares a text that fits into `max_width`.
    pub fn text(&self, text: &str, style: TextStyle, max_width: f32) -> Result<Text> {
        let characters: Vec<u16> = text.encode_utf16().collect();
        let family = if style.is_icon {
            w!("Segoe MDL2 Assets")
        } else {
            w!("Segoe UI")
        };
        let weight = if style.is_bold {
            DWRITE_FONT_WEIGHT_SEMI_BOLD
        } else {
            DWRITE_FONT_WEIGHT_NORMAL
        };
        let mut metrics = DWRITE_TEXT_METRICS::default();
        // SAFETY: the characters and the structures live until the calls return.
        unsafe {
            let format = self.fonts.CreateTextFormat(
                family,
                None,
                weight,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                style.size,
                w!("en-us"),
            )?;
            if !style.is_wrapped {
                format.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
                let trimming = DWRITE_TRIMMING {
                    granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER,
                    ..Default::default()
                };
                format.SetTrimming(&raw const trimming, &self.fonts.CreateEllipsisTrimmingSign(&format)?)?;
            }
            let layout = self
                .fonts
                .CreateTextLayout(&characters, &format, max_width.max(0.0), f32::MAX)?;
            layout.GetMetrics(&raw mut metrics)?;
            Ok(Text {
                layout,
                width: metrics.widthIncludingTrailingWhitespace.min(max_width),
                height: metrics.height,
            })
        }
    }

    /// Draws a new picture.
    pub fn draw(&self, surface: &Surface, scale: f32, paint: impl FnOnce(&Painter<'_>) -> Result<()>) -> Result<()> {
        let area = RECT {
            left: 0,
            top: 0,
            right: surface.width,
            bottom: surface.height,
        };
        let target = self.target.cast()?;
        // SAFETY: the surface keeps its device context alive.
        unsafe {
            self.target.BindDC(surface.context, &raw const area)?;
            self.target.SetDpi(scale * DEFAULT_DPI, scale * DEFAULT_DPI);
            self.target.BeginDraw();
            self.target.Clear(None);
        }
        let result = paint(&Painter::new(self, target, scale));
        // SAFETY: follows `BeginDraw`.
        let finished = unsafe { self.target.EndDraw(None, None) };
        if finished.is_err() {
            self.background.take(); // it may belong to a lost device
        }
        result.and(finished)
    }
}

/// Draws one picture.
#[derive(Debug)]
pub struct Painter<'a> {
    canvas: &'a Canvas,
    target: ID2D1RenderTarget,
    scale: f32,
    opacity: Cell<f32>,
    transform: Cell<Matrix3x2>,
}

impl<'a> Painter<'a> {
    fn new(canvas: &'a Canvas, target: ID2D1RenderTarget, scale: f32) -> Self {
        let painter = Self {
            canvas,
            target,
            scale,
            opacity: Cell::new(1.0),
            transform: Cell::new(Matrix3x2::identity()),
        };
        painter.set_transform(Matrix3x2::identity());
        painter
    }

    /// Draws a background that depends only on its size. It is kept for the next pictures.
    pub fn background(&self, size: (f32, f32), paint: impl FnOnce(&Painter<'_>) -> Result<()>) -> Result<()> {
        let mut kept = self.canvas.background.borrow_mut();
        #[allow(clippy::float_cmp, reason = "the same size is passed again unchanged")]
        let is_same = |old: &Background| old.size == size && old.scale == self.scale;
        if !kept.as_ref().is_some_and(is_same) {
            *kept = Some(Background {
                size,
                scale: self.scale,
                bitmap: self.bitmap(size, paint)?,
            });
        }
        if let Some(background) = &*kept {
            // SAFETY: the bitmap was made for this target.
            unsafe {
                self.target.DrawBitmap(
                    &background.bitmap,
                    None,
                    self.opacity.get(),
                    D2D1_BITMAP_INTERPOLATION_MODE_LINEAR,
                    None,
                );
            }
        }
        Ok(())
    }

    fn bitmap(
        &self,
        (width, height): (f32, f32),
        paint: impl FnOnce(&Painter<'_>) -> Result<()>,
    ) -> Result<ID2D1Bitmap> {
        let size = D2D_SIZE_F { width, height };
        // SAFETY: the structure lives until the call returns, and the drawing is opened and closed in the right order.
        unsafe {
            let target = self.target.CreateCompatibleRenderTarget(
                Some(&raw const size),
                None,
                None,
                D2D1_COMPATIBLE_RENDER_TARGET_OPTIONS_NONE,
            )?;
            let painter = Painter::new(self.canvas, target.cast()?, self.scale);
            target.BeginDraw();
            target.Clear(None);
            let result = paint(&painter);
            target.EndDraw(None, None)?;
            result?;
            target.GetBitmap()
        }
    }

    /// Draws a part with less opacity.
    pub fn faded(&self, opacity: f32, paint: impl FnOnce() -> Result<()>) -> Result<()> {
        let previous = self.opacity.replace(self.opacity.get() * opacity);
        let result = paint();
        self.opacity.set(previous);
        result
    }

    /// Draws a part that appears: `progress` goes from 0 to 1.
    pub fn appearing(&self, progress: f32, paint: impl FnOnce() -> Result<()>) -> Result<()> {
        const OFFSET: f32 = 14.0;
        self.transformed(Matrix3x2::translation(0.0, OFFSET * (1.0 - progress)), || {
            self.faded(progress, paint)
        })
    }

    /// Draws a part turned by `degrees` and resized around a point.
    pub fn turned(
        &self,
        (x, y): (f32, f32),
        degrees: f32,
        scale: f32,
        paint: impl FnOnce() -> Result<()>,
    ) -> Result<()> {
        let (sin, cos) = degrees.to_radians().sin_cos();
        let (sin, cos) = (sin * scale, cos * scale);
        let matrix = Matrix3x2 {
            m11: cos,
            m12: sin,
            m21: -sin,
            m22: cos,
            m31: x - x * cos + y * sin,
            m32: y - x * sin - y * cos,
        };
        self.transformed(matrix, paint)
    }

    /// Draws only inside of a rectangle.
    pub fn clipped(&self, area: Rect, paint: impl FnOnce() -> Result<()>) -> Result<()> {
        // SAFETY: the rectangle lives until the call returns.
        unsafe {
            self.target()
                .PushAxisAlignedClip(&area.native(), D2D1_ANTIALIAS_MODE_ALIASED);
        };
        let result = paint();
        // SAFETY: follows a successful push.
        unsafe { self.target().PopAxisAlignedClip() };
        result
    }

    /// Fills a rectangle with round corners.
    pub fn fill_rounded(&self, area: Rect, radius: f32, color: Color) -> Result<()> {
        let brush = self.solid(color)?;
        // SAFETY: the structure lives until the call returns.
        unsafe { self.target().FillRoundedRectangle(&rounded(area, radius), &brush) };
        Ok(())
    }

    /// Fills a rectangle with round corners with a gradient between two points.
    pub fn fill_gradient(
        &self,
        area: Rect,
        radius: f32,
        points: [(f32, f32); 2],
        stops: &[(f32, Color)],
    ) -> Result<()> {
        let brush = self.gradient(points, stops)?;
        // SAFETY: the structure lives until the call returns.
        unsafe { self.target().FillRoundedRectangle(&rounded(area, radius), &brush) };
        Ok(())
    }

    /// Draws a border inside of a rectangle with round corners.
    pub fn outline(&self, area: Rect, radius: f32, color: Color) -> Result<()> {
        let brush = self.solid(color)?;
        // SAFETY: the structure lives until the call returns.
        unsafe {
            self.target()
                .DrawRoundedRectangle(&rounded(area.grown(-0.5), radius - 0.5), &brush, 1.0, None);
        }
        Ok(())
    }

    /// Fills a circle.
    pub fn circle(&self, center: (f32, f32), radius: f32, color: Color) -> Result<()> {
        let brush = self.solid(color)?;
        let ellipse = D2D1_ELLIPSE {
            point: vector(center),
            radiusX: radius,
            radiusY: radius,
        };
        // SAFETY: the structure lives until the call returns.
        unsafe { self.target().FillEllipse(&raw const ellipse, &brush) };
        Ok(())
    }

    /// Draws a line.
    pub fn line(&self, from: (f32, f32), to: (f32, f32), thickness: f32, color: Color) -> Result<()> {
        let brush = self.solid(color)?;
        // SAFETY: the brush belongs to this target.
        unsafe {
            self.target()
                .DrawLine(vector(from), vector(to), &brush, thickness, None);
        }
        Ok(())
    }

    /// Draws a part of a ring clockwise from the top. `from` and `to` are shares of the full circle.
    pub fn arc(&self, ring: Ring, from: f32, to: f32, stops: &[(f32, Color)]) -> Result<()> {
        const ALMOST_FULL: f32 = 0.999;
        const ALMOST_EMPTY: f32 = 0.002;
        let Ring {
            center: (x, y),
            radius,
            thickness,
        } = ring;
        let outer = radius + thickness / 2.0;
        // The gradient goes under an angle of 60 degrees.
        let brush = self.gradient([(x - outer, y - outer), (x, y + outer * 0.73)], stops)?;
        if to - from >= ALMOST_FULL {
            let circle = D2D1_ELLIPSE {
                point: vector(ring.center),
                radiusX: radius,
                radiusY: radius,
            };
            // SAFETY: the structure lives until the call returns.
            unsafe { self.target().DrawEllipse(&raw const circle, &brush, thickness, None) };
        } else if to - from > ALMOST_EMPTY {
            let segment = D2D1_ARC_SEGMENT {
                point: vector(ring.point(radius, to)),
                size: D2D_SIZE_F {
                    width: radius,
                    height: radius,
                },
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: if to - from > 0.5 {
                    D2D1_ARC_SIZE_LARGE
                } else {
                    D2D1_ARC_SIZE_SMALL
                },
            };
            // SAFETY: the figure is opened and closed in the right order.
            unsafe {
                let path = self.canvas.factory.CreatePathGeometry()?;
                let sink = path.Open()?;
                sink.BeginFigure(vector(ring.point(radius, from)), D2D1_FIGURE_BEGIN_HOLLOW);
                sink.AddArc(&raw const segment);
                sink.EndFigure(D2D1_FIGURE_END_OPEN);
                sink.Close()?;
                self.target()
                    .DrawGeometry(&path, &brush, thickness, &self.canvas.round_stroke);
            }
        }
        Ok(())
    }

    /// Draws a line through all points.
    pub fn polyline(&self, points: &[(f32, f32)], thickness: f32, color: Color) -> Result<()> {
        let brush = self.solid(color)?;
        let path = self.path(points, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_OPEN)?;
        // SAFETY: the brush and the style belong to this target.
        unsafe {
            self.target()
                .DrawGeometry(&path, &brush, thickness, &self.canvas.round_stroke);
        }
        Ok(())
    }

    /// Fills the area between the points with a vertical gradient.
    pub fn area(&self, points: &[(f32, f32)], top: f32, bottom: f32, stops: &[(f32, Color)]) -> Result<()> {
        let brush = self.gradient([(0.0, top), (0.0, bottom)], stops)?;
        let path = self.path(points, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED)?;
        // SAFETY: the brush belongs to this target.
        unsafe { self.target().FillGeometry(&path, &brush, None) };
        Ok(())
    }

    /// Draws a text with its top left corner at a point.
    pub fn text(&self, text: &Text, position: (f32, f32), color: Color) -> Result<()> {
        let brush = self.solid(color)?;
        // SAFETY: the brush belongs to this target.
        unsafe {
            self.target()
                .DrawTextLayout(vector(position), &text.layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
        };
        Ok(())
    }

    fn target(&self) -> &ID2D1RenderTarget {
        &self.target
    }

    fn transformed(&self, matrix: Matrix3x2, paint: impl FnOnce() -> Result<()>) -> Result<()> {
        let previous = self.transform.get();
        self.set_transform(matrix * previous);
        let result = paint();
        self.set_transform(previous);
        result
    }

    fn set_transform(&self, matrix: Matrix3x2) {
        self.transform.set(matrix);
        // SAFETY: the matrix lives until the call returns.
        unsafe { self.target().SetTransform(&raw const matrix) };
    }

    fn solid(&self, color: Color) -> Result<ID2D1SolidColorBrush> {
        // SAFETY: the color lives until the call returns.
        unsafe {
            self.target()
                .CreateSolidColorBrush(&color.native(self.opacity.get()), None)
        }
    }

    fn gradient(&self, points: [(f32, f32); 2], stops: &[(f32, Color)]) -> Result<ID2D1LinearGradientBrush> {
        let opacity = self.opacity.get();
        let stops: Vec<_> = stops
            .iter()
            .map(|&(position, color)| D2D1_GRADIENT_STOP {
                position,
                color: color.native(opacity),
            })
            .collect();
        let line = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
            startPoint: vector(points[0]),
            endPoint: vector(points[1]),
        };
        // SAFETY: the structures live until the calls return.
        unsafe {
            let stops = self
                .target()
                .CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP)?;
            self.target().CreateLinearGradientBrush(&raw const line, None, &stops)
        }
    }

    fn path(&self, points: &[(f32, f32)], begin: D2D1_FIGURE_BEGIN, end: D2D1_FIGURE_END) -> Result<ID2D1PathGeometry> {
        let points: Vec<Vector2> = points.iter().copied().map(vector).collect();
        // SAFETY: the figure is opened and closed in the right order.
        unsafe {
            let path = self.canvas.factory.CreatePathGeometry()?;
            let sink = path.Open()?;
            if let Some(first) = points.first() {
                sink.BeginFigure(*first, begin);
                sink.AddLines(&points);
                sink.EndFigure(end);
            }
            sink.Close()?;
            Ok(path)
        }
    }
}

/// A circle drawn with a thick line.
#[derive(Debug, Clone, Copy)]
pub struct Ring {
    pub center: (f32, f32),
    pub radius: f32,
    pub thickness: f32,
}

impl Ring {
    /// A point at `share` of the circle, clockwise from the top.
    pub fn point(&self, radius: f32, share: f32) -> (f32, f32) {
        let (sin, cos) = (share * std::f32::consts::TAU).sin_cos();
        (self.center.0 + radius * sin, self.center.1 - radius * cos)
    }
}

/// A bitmap in memory with a device context.
#[derive(Debug)]
pub struct Surface {
    pub context: HDC,
    pub bitmap: HBITMAP,
    pub width: i32,
    pub height: i32,
    previous: HGDIOBJ,
    pixels: *const u8,
}

impl Surface {
    /// Creates a transparent bitmap. The size is in pixels.
    pub fn new(width: i32, height: i32) -> Result<Self> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height, // the first row is at the top
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut pixels: *mut c_void = std::ptr::null_mut();
        // SAFETY: everything created here is released in `drop`.
        unsafe {
            let context = CreateCompatibleDC(None);
            let bitmap = CreateDIBSection(Some(context), &raw const info, DIB_RGB_COLORS, &raw mut pixels, None, 0)
                .inspect_err(|_| {
                    let _ = DeleteDC(context);
                })?;
            let previous = SelectObject(context, bitmap.into());
            Ok(Self {
                context,
                bitmap,
                width,
                height,
                previous,
                pixels: pixels.cast(),
            })
        }
    }

    /// Rows of pixels from the top: blue, green, red, alpha, with colors multiplied by alpha.
    pub fn pixels(&self) -> &[u8] {
        let length = usize::try_from(self.width * self.height * 4).unwrap_or_default();
        // SAFETY: the bitmap has exactly this many bytes and lives as long as `self`.
        unsafe { std::slice::from_raw_parts(self.pixels, length) }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: the objects were created in `new` and are not used after this.
        unsafe {
            SelectObject(self.context, self.previous);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.context);
        }
    }
}

fn vector((x, y): (f32, f32)) -> Vector2 {
    Vector2 { x, y }
}

fn rounded(area: Rect, radius: f32) -> D2D1_ROUNDED_RECT {
    D2D1_ROUNDED_RECT {
        rect: area.native(),
        radiusX: radius,
        radiusY: radius,
    }
}
