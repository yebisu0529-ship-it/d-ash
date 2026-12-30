// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Drawing into a picture in memory, in software, so that the graphics cards are left alone.

use super::text::Type;
use super::{Painter, create_device, pixel_format};
use crate::core::Picture;
use crate::ui::scene::Layer;
use std::rc::Rc;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::core::Result;
use windows_numerics::Matrix3x2;

pub struct Offscreen {
    painter: Painter,
    dc: ID2D1DeviceContext,
}

impl Offscreen {
    pub fn new(text: Rc<Type>) -> Result<Offscreen> {
        let painter = Painter::new(&create_device(None)?, text)?;
        let dc = unsafe { painter.device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)? };
        Ok(Offscreen { painter, dc })
    }

    /// Draw layers over black, or over a picture of the same size.
    pub fn render(
        &mut self,
        layers: &[Layer],
        behind: Option<&Picture>,
        (width, height): (u32, u32),
        scale: f32,
    ) -> Result<Picture> {
        let size = D2D_SIZE_U { width, height };
        let bitmap = |options: D2D1_BITMAP_OPTIONS| D2D1_BITMAP_PROPERTIES1 {
            pixelFormat: pixel_format(D2D1_ALPHA_MODE_PREMULTIPLIED),
            dpiX: 96.0,
            dpiY: 96.0,
            bitmapOptions: options,
            ..Default::default()
        };
        let dc = self.dc.clone();
        unsafe {
            let options = D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW;
            let target = dc.CreateBitmap(size, None, 0, &bitmap(options))?;
            dc.SetTarget(&target);
            dc.BeginDraw();
            dc.SetTransform(&Matrix3x2::identity());
            dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 1.0 }));
            if let Some(picture) = behind {
                let pixels = Some(picture.bgra.as_ptr().cast());
                let image = dc.CreateBitmap(size, pixels, width * 4, &bitmap(D2D1_BITMAP_OPTIONS_NONE))?;
                dc.DrawBitmap(&image, None, 1.0, D2D1_INTERPOLATION_MODE_NEAREST_NEIGHBOR, None, None);
            }
            for layer in layers.iter().filter(|layer| layer.opacity > 0.0) {
                let (x, y, w, h) = layer.pixels(scale);
                let edge = D2D_RECT_F {
                    left: x as f32,
                    top: y as f32,
                    right: (x + w as i32) as f32,
                    bottom: (y + h as i32) as f32,
                };
                dc.PushAxisAlignedClip(&edge, D2D1_ANTIALIAS_MODE_ALIASED);
                self.painter.draw(&dc, &layer.ops, (x, y), scale)?;
                dc.PopAxisAlignedClip();
            }
            dc.EndDraw(None, None)?;
            dc.SetTarget(None);

            let options = D2D1_BITMAP_OPTIONS_CPU_READ | D2D1_BITMAP_OPTIONS_CANNOT_DRAW;
            let copy = dc.CreateBitmap(size, None, 0, &bitmap(options))?;
            copy.CopyFromBitmap(None, &target, None)?;
            let mapped = copy.Map(D2D1_MAP_OPTIONS_READ)?;
            let row = (width * 4) as usize;
            let mut bgra = Vec::with_capacity(row * height as usize);
            for y in 0..height as usize {
                let line = std::slice::from_raw_parts(mapped.bits.add(y * mapped.pitch as usize), row);
                bgra.extend_from_slice(line);
            }
            copy.Unmap()?;
            Ok(Picture { width, height, bgra })
        }
    }
}
