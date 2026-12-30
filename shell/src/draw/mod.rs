// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Turns the operations of a scene into pixels with Direct2D. The overlay and the screenshots both use this.

mod icons;
pub mod offscreen;
pub mod text;

use crate::core::Picture;
use crate::ui::scene::{Align, Block, Caption, Color, Edge, Op, Paragraph, Point, Rect, Text};
use icons::Icons;
use std::collections::VecDeque;
use std::rc::Rc;
use std::sync::Arc;
use text::{Type, baseline, metrics};
use windows::Win32::Foundation::HMODULE;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Direct3D::{
    D3D_DRIVER_TYPE_UNKNOWN, D3D_DRIVER_TYPE_WARP, D3D_FEATURE_LEVEL_10_0, D3D_FEATURE_LEVEL_10_1,
    D3D_FEATURE_LEVEL_11_0,
};
use windows::Win32::Graphics::Direct3D11::{
    D3D11_CREATE_DEVICE_BGRA_SUPPORT, D3D11_SDK_VERSION, D3D11CreateDevice, ID3D11Device,
};
use windows::Win32::Graphics::DirectWrite::DWRITE_TEXT_RANGE;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::{IDXGIAdapter, IDXGIDevice};
use windows::core::{Interface, Result};
use windows_numerics::{Matrix3x2, Vector2};

/// Small pictures that stay on the graphics card for the next redraw.
const PICTURES_KEPT: usize = 4;

fn vector(p: Point) -> Vector2 {
    Vector2 { X: p.x, Y: p.y }
}

fn d2d_color(c: Color) -> D2D1_COLOR_F {
    D2D1_COLOR_F { r: c.r, g: c.g, b: c.b, a: c.a }
}

fn d2d_rect(r: Rect) -> D2D_RECT_F {
    D2D_RECT_F { left: r.x0, top: r.y0, right: r.x1, bottom: r.y1 }
}

pub fn pixel_format(alpha: D2D1_ALPHA_MODE) -> D2D1_PIXEL_FORMAT {
    D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: alpha }
}

/// A Direct3D device for drawing the interface: on `adapter`, or in software without one.
pub fn create_device(adapter: Option<&IDXGIAdapter>) -> Result<ID3D11Device> {
    let mut device = None;
    let levels = [D3D_FEATURE_LEVEL_11_0, D3D_FEATURE_LEVEL_10_1, D3D_FEATURE_LEVEL_10_0];
    let kind = if adapter.is_some() { D3D_DRIVER_TYPE_UNKNOWN } else { D3D_DRIVER_TYPE_WARP };
    unsafe {
        D3D11CreateDevice(
            adapter,
            kind,
            HMODULE::default(),
            D3D11_CREATE_DEVICE_BGRA_SUPPORT,
            Some(&levels),
            D3D11_SDK_VERSION,
            Some(&mut device),
            None,
            None,
        )?;
    }
    Ok(device.expect("D3D11CreateDevice succeeded"))
}

/// Stops of a black gradient that is `strength * level(t)` dark at `t`.
fn black_stops(
    dc: &ID2D1DeviceContext,
    strength: f32,
    level: impl Fn(f32) -> f32,
) -> Result<ID2D1GradientStopCollection> {
    let stops: Vec<D2D1_GRADIENT_STOP> = (0..=24)
        .map(|index| {
            let position = index as f32 / 24.0;
            D2D1_GRADIENT_STOP { position, color: d2d_color(Color::black(strength * level(position))) }
        })
        .collect();
    let target: &ID2D1RenderTarget = dc;
    unsafe { target.CreateGradientStopCollection(&stops, D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP) }
}

/// Draws on contexts of one Direct2D device.
pub struct Painter {
    pub device: ID2D1Device,
    factory: ID2D1Factory1,
    text: Rc<Type>,
    icons: Icons,
    round: ID2D1StrokeStyle,
    pictures: VecDeque<(Arc<Picture>, ID2D1Bitmap1)>,
}

impl Painter {
    pub fn new(d3d: &ID3D11Device, text: Rc<Type>) -> Result<Painter> {
        unsafe {
            let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
            let device = factory.CreateDevice(&d3d.cast::<IDXGIDevice>()?)?;
            let round = D2D1_STROKE_STYLE_PROPERTIES {
                startCap: D2D1_CAP_STYLE_ROUND,
                endCap: D2D1_CAP_STYLE_ROUND,
                lineJoin: D2D1_LINE_JOIN_ROUND,
                miterLimit: 1.0,
                ..Default::default()
            };
            let base: &ID2D1Factory = &factory;
            let round = base.CreateStrokeStyle(&round, None)?;
            Ok(Painter { device, icons: Icons::new(base)?, factory, text, round, pictures: VecDeque::new() })
        }
    }

    /// Draw operations with their origin at the pixel `origin` of the context's target.
    pub fn draw(
        &mut self,
        dc: &ID2D1DeviceContext,
        ops: &[Op],
        origin: (i32, i32),
        scale: f32,
    ) -> Result<()> {
        unsafe {
            dc.SetDpi(96.0, 96.0);
            dc.SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_GRAYSCALE);
            dc.SetAntialiasMode(D2D1_ANTIALIAS_MODE_PER_PRIMITIVE);
        }
        let view = Matrix3x2 {
            M11: scale,
            M12: 0.0,
            M21: 0.0,
            M22: scale,
            M31: origin.0 as f32,
            M32: origin.1 as f32,
        };
        for op in ops {
            unsafe { dc.SetTransform(&view) };
            self.draw_op(dc, op, view, scale)?;
        }
        unsafe { dc.SetTransform(&Matrix3x2::identity()) };
        Ok(())
    }

    fn draw_op(&mut self, dc: &ID2D1DeviceContext, op: &Op, view: Matrix3x2, scale: f32) -> Result<()> {
        // Edges on whole pixels stay sharp at every scale.
        let snap = |v: f32| (v * scale).round() / scale;
        unsafe {
            match op {
                Op::Fill { rect, color } => {
                    let brush = dc.CreateSolidColorBrush(&d2d_color(*color), None)?;
                    let (left, top) = (snap(rect.x0), snap(rect.y0));
                    let bottom = snap(rect.y1).max(top + 1.0 / scale);
                    dc.FillRectangle(&D2D_RECT_F { left, top, right: snap(rect.x1), bottom }, &brush);
                }
                Op::Disc { center, radius, color } => {
                    let brush = dc.CreateSolidColorBrush(&d2d_color(*color), None)?;
                    let disc = D2D1_ELLIPSE { point: vector(*center), radiusX: *radius, radiusY: *radius };
                    dc.FillEllipse(&disc, &brush);
                }
                Op::Shade { rect, strength, edge, soft } => {
                    // Slow at first so that no edge shows, and slow again before it is level.
                    let stops = black_stops(dc, *strength, |t| 1.0 - (1.0 - t * t).powf(2.2))?;
                    let (from, to) = match edge {
                        Edge::Bottom => (Point::new(rect.x0, rect.y0), Point::new(rect.x0, rect.y0 + soft)),
                        Edge::Left => (Point::new(rect.x1, rect.y0), Point::new(rect.x1 - soft, rect.y0)),
                        Edge::Right => (Point::new(rect.x0, rect.y0), Point::new(rect.x0 + soft, rect.y0)),
                    };
                    let line = D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES {
                        startPoint: vector(from),
                        endPoint: vector(to),
                    };
                    let brush = dc.CreateLinearGradientBrush(&line, None, &stops)?;
                    dc.FillRectangle(&d2d_rect(*rect), &brush);
                }
                Op::Glow { center, radius, strength } => {
                    let stops = black_stops(dc, *strength, |t| (1.0 - t * t).powf(1.5))?;
                    let circle = D2D1_RADIAL_GRADIENT_BRUSH_PROPERTIES {
                        center: vector(*center),
                        gradientOriginOffset: Vector2 { X: 0.0, Y: 0.0 },
                        radiusX: radius.w,
                        radiusY: radius.h,
                    };
                    let brush = dc.CreateRadialGradientBrush(&circle, None, &stops)?;
                    let disc = D2D1_ELLIPSE { point: vector(*center), radiusX: radius.w, radiusY: radius.h };
                    dc.FillEllipse(&disc, &brush);
                }
                Op::Text(text) => self.text(dc, text)?,
                Op::Paragraph(paragraph) => self.paragraph(dc, paragraph)?,
                Op::Block(block) => self.block(dc, block)?,
                Op::Caption(caption) => self.caption(dc, caption)?,
                Op::Icon { icon, rect, color } => {
                    let brush = dc.CreateSolidColorBrush(&d2d_color(*color), None)?;
                    let (x, y) = (snap(rect.x0), snap(rect.y0));
                    let place = Matrix3x2 { M31: view.M31 + x * scale, M32: view.M32 + y * scale, ..view };
                    dc.SetTransform(&place);
                    self.icons.draw(dc, *icon, &brush);
                }
                Op::Picture { rect, picture } => {
                    let bitmap = self.bitmap(dc, picture)?;
                    let rect =
                        Rect { x0: snap(rect.x0), y0: snap(rect.y0), x1: snap(rect.x1), y1: snap(rect.y1) };
                    let mode = D2D1_INTERPOLATION_MODE_HIGH_QUALITY_CUBIC;
                    dc.DrawBitmap(&bitmap, Some(&d2d_rect(rect)), 1.0, mode, None, None);
                }
                Op::Curve { points, width, color } => {
                    let brush = dc.CreateSolidColorBrush(&d2d_color(*color), None)?;
                    let path = self.factory.CreatePathGeometry()?;
                    let sink = path.Open()?;
                    let points: Vec<Vector2> = points.iter().copied().map(vector).collect();
                    sink.BeginFigure(points[0], D2D1_FIGURE_BEGIN_HOLLOW);
                    sink.AddLines(&points[1..]);
                    sink.EndFigure(D2D1_FIGURE_END_OPEN);
                    sink.Close()?;
                    dc.DrawGeometry(&path, &brush, *width, &self.round);
                }
            }
        }
        Ok(())
    }

    fn text(&self, dc: &ID2D1DeviceContext, text: &Text) -> Result<()> {
        let whole: String = text.spans.iter().map(|span| span.text.as_str()).collect();
        let layout = self.text.line(&whole, text.size, text.max_width)?;
        let mut start = 0;
        unsafe {
            for span in &text.spans {
                let length = span.text.encode_utf16().count() as u32;
                let brush = dc.CreateSolidColorBrush(&d2d_color(span.color), None)?;
                layout.SetDrawingEffect(&brush, DWRITE_TEXT_RANGE { startPosition: start, length })?;
                start += length;
            }
            if text.struck {
                layout.SetStrikethrough(true, DWRITE_TEXT_RANGE { startPosition: 0, length: start })?;
            }
            let width = metrics(&layout)?.widthIncludingTrailingWhitespace;
            let x = match text.align {
                Align::Left => text.at.x,
                Align::Center => text.at.x - width / 2.0,
                Align::Right => text.at.x - width,
            };
            let at = Vector2 { X: x, Y: text.at.y - baseline(&layout)? };
            let white = dc.CreateSolidColorBrush(&d2d_color(Color::white(1.0)), None)?;
            dc.DrawTextLayout(at, &layout, &white, D2D1_DRAW_TEXT_OPTIONS_NONE);
        }
        Ok(())
    }

    fn paragraph(&self, dc: &ID2D1DeviceContext, paragraph: &Paragraph) -> Result<()> {
        let layout = self.text.paragraph(&paragraph.text, paragraph.size, paragraph.rect.w())?;
        unsafe {
            let brush = dc.CreateSolidColorBrush(&d2d_color(paragraph.color), None)?;
            let x = paragraph.rect.middle().x - metrics(&layout)?.layoutWidth / 2.0;
            let at = Vector2 { X: x, Y: paragraph.rect.y0 };
            dc.DrawTextLayout(at, &layout, &brush, D2D1_DRAW_TEXT_OPTIONS_NONE);
        }
        Ok(())
    }

    fn block(&self, dc: &ID2D1DeviceContext, block: &Block) -> Result<()> {
        let layout = self.text.block(&block.text, block.size, block.rect.w(), block.lines)?;
        unsafe {
            let brush = dc.CreateSolidColorBrush(&d2d_color(block.color), None)?;
            let at = Vector2 { X: block.rect.x0, Y: block.rect.y0 };
            dc.DrawTextLayout(at, &layout, &brush, D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
        Ok(())
    }

    /// Glyphs on a black outline. The outline of the whole text lies under all of its glyphs.
    fn caption(&self, dc: &ID2D1DeviceContext, caption: &Caption) -> Result<()> {
        let font = caption.font.as_deref();
        let layout = self.text.caption(&caption.lines, caption.size, caption.rect.w(), caption.side, font)?;
        let glyphs = self.text.outlines(&self.factory, &layout)?;
        unsafe {
            let mut place = Matrix3x2::default();
            dc.GetTransform(&mut place);
            place.M31 += caption.rect.x0 * place.M11;
            place.M32 += caption.rect.y0 * place.M22;
            dc.SetTransform(&place);
            if caption.edge > 0.0 {
                let black = dc.CreateSolidColorBrush(&d2d_color(Color::black(0.92)), None)?;
                for run in &glyphs {
                    dc.DrawGeometry(run, &black, caption.size * caption.edge, &self.round);
                }
            }
            let color = dc.CreateSolidColorBrush(&d2d_color(caption.color), None)?;
            for run in &glyphs {
                dc.FillGeometry(run, &color, None);
            }
        }
        Ok(())
    }

    fn bitmap(&mut self, dc: &ID2D1DeviceContext, picture: &Arc<Picture>) -> Result<ID2D1Bitmap1> {
        if let Some((_, bitmap)) = self.pictures.iter().find(|(known, _)| Arc::ptr_eq(known, picture)) {
            return Ok(bitmap.clone());
        }
        let properties = D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: pixel_format(D2D1_ALPHA_MODE_IGNORE),
            dpiX: 96.0,
            dpiY: 96.0,
            ..Default::default()
        };
        let size = D2D_SIZE_U { width: picture.width, height: picture.height };
        let bitmap = unsafe {
            dc.CreateBitmap(size, Some(picture.bgra.as_ptr().cast()), picture.width * 4, &properties)?
        };
        if self.pictures.len() == PICTURES_KEPT {
            self.pictures.pop_front();
        }
        self.pictures.push_back((picture.clone(), bitmap.clone()));
        Ok(bitmap)
    }
}
