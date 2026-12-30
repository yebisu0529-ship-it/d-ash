// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Shows the demo core's painted scene in the player window, through a swap chain of its own like the real
//! core. That way the overlay is tested above a real video surface.

use super::demo::DemoCore;
use super::{Core, Opt, PixelRect, PlayState, Snapshot, View, painting};
use crate::draw::{create_device, pixel_format};
use crate::log;
use crate::overlay::adapter_of;
use std::sync::Weak;
use std::time::Duration;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_RECT_F, D2D_SIZE_U, D2D1_ALPHA_MODE_IGNORE, D2D1_COLOR_F,
};
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::Dxgi::Common::{
    DXGI_FORMAT_B8G8R8A8_UNORM, DXGI_FORMAT_UNKNOWN, DXGI_SAMPLE_DESC,
};
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{Interface, Result};
use windows_numerics::Matrix3x2;

/// The painting is small and gets enlarged, as painting it on the CPU takes time.
const PAINTED: (u32, u32) = (480, 270);
const FRAME: Duration = Duration::from_millis(33);

pub fn start(core: Weak<DemoCore>, hwnd: HWND) {
    let hwnd = hwnd.0 as isize;
    let thread = std::thread::Builder::new().name("koma demo screen".into());
    let _ = thread.spawn(move || {
        if let Err(e) = show(core, HWND(hwnd as *mut _)) {
            log::error(&format!("the demo screen stopped: {e}"));
        }
    });
}

fn show(core: Weak<DemoCore>, hwnd: HWND) -> Result<()> {
    unsafe {
        let adapter = adapter_of(hwnd)?;
        let d3d = create_device(Some(&adapter))?;
        let factory: ID2D1Factory1 = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let device = factory.CreateDevice(&d3d.cast::<IDXGIDevice>()?)?;
        let dc = device.CreateDeviceContext(D2D1_DEVICE_CONTEXT_OPTIONS_NONE)?;
        let dxgi: IDXGIFactory2 = adapter.GetParent()?;
        let description = DXGI_SWAP_CHAIN_DESC1 {
            Format: DXGI_FORMAT_B8G8R8A8_UNORM,
            SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 },
            BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT,
            BufferCount: 2,
            SwapEffect: DXGI_SWAP_EFFECT_FLIP_DISCARD,
            ..Default::default()
        };
        let chain = dxgi.CreateSwapChainForHwnd(&d3d, hwnd, &description, None, None)?;
        dxgi.MakeWindowAssociation(hwnd, DXGI_MWA_NO_WINDOW_CHANGES)?;
        let mut size = (0, 0);
        while let Some(core) = core.upgrade() {
            core.tick();
            let window = core.window();
            if window != size && window.0 > 0 && window.1 > 0 {
                chain.ResizeBuffers(0, window.0, window.1, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG(0))?;
                size = window;
            }
            let properties = |options| D2D1_BITMAP_PROPERTIES1 {
                pixelFormat: pixel_format(D2D1_ALPHA_MODE_IGNORE),
                dpiX: 96.0,
                dpiY: 96.0,
                bitmapOptions: options,
                ..Default::default()
            };
            let surface: IDXGISurface = chain.GetBuffer(0)?;
            let options = D2D1_BITMAP_OPTIONS_TARGET | D2D1_BITMAP_OPTIONS_CANNOT_DRAW;
            let target = dc.CreateBitmapFromDxgiSurface(&surface, Some(&properties(options)))?;
            dc.SetTarget(&target);
            dc.BeginDraw();
            dc.Clear(Some(&D2D1_COLOR_F { r: 0.0, g: 0.0, b: 0.0, a: 1.0 }));
            let snapshot = core.snapshot();
            if has_picture(&snapshot) {
                let seconds = snapshot.position_ns as f32 / 1e9;
                let place = snapshot.place;
                // The two pictures meet inside the part that is in the window.
                let edge = |x: i32| x.clamp(0, size.0 as i32) as f32;
                let (left, right) = (edge(place.x), edge(place.x + place.width));
                let draw = |detail: f32, share: (f32, f32)| -> Result<()> {
                    let picture = painting::paint(core.scene(), PAINTED.0, PAINTED.1, seconds, detail);
                    let pixels = Some(picture.bgra.as_ptr().cast());
                    let bitmap = dc.CreateBitmap(
                        D2D_SIZE_U { width: PAINTED.0, height: PAINTED.1 },
                        pixels,
                        PAINTED.0 * 4,
                        &properties(D2D1_BITMAP_OPTIONS_NONE),
                    )?;
                    let part = D2D_RECT_F {
                        left: left + (right - left) * share.0,
                        top: 0.0,
                        right: left + (right - left) * share.1,
                        bottom: size.1 as f32,
                    };
                    dc.PushAxisAlignedClip(&part, D2D1_ANTIALIAS_MODE_ALIASED);
                    dc.SetTransform(&way_to(&core.view(), place));
                    dc.DrawBitmap(&bitmap, None, 1.0, D2D1_INTERPOLATION_MODE_LINEAR, None, None);
                    dc.SetTransform(&Matrix3x2::identity());
                    dc.PopAxisAlignedClip();
                    Ok(())
                };
                match core.get_option(Opt::Compare) {
                    1 => {
                        let split = core.get_option(Opt::CompareAt) as f32 / 1000.0;
                        draw(0.3, (0.0, split))?;
                        draw(1.0, (split, 1.0))?;
                    }
                    2 => draw(0.3, (0.0, 1.0))?,
                    _ => draw(1.0, (0.0, 1.0))?,
                }
            }
            dc.EndDraw(None, None)?;
            dc.SetTarget(None);
            chain.Present(1, DXGI_PRESENT(0)).ok()?;
            drop(core);
            std::thread::sleep(FRAME);
        }
        Ok(())
    }
}

fn has_picture(snapshot: &Snapshot) -> bool {
    let shows = !matches!(snapshot.state, PlayState::Empty | PlayState::Opening | PlayState::Failed);
    shows && snapshot.place.width > 0 && snapshot.place.height > 0
}

/// From the painting to its place in the window: turned, then mirrored, then enlarged.
fn way_to(view: &View, place: PixelRect) -> Matrix3x2 {
    let (w, h) = (PAINTED.0 as f32, PAINTED.1 as f32);
    let (across, down) = if view.turn % 2 == 1 { (h, w) } else { (w, h) };
    let sign = |swapped: bool| if swapped { -1.0 } else { 1.0 };
    let (wide, high) = (place.width as f32, place.height as f32);
    let sideways = sign(view.mirror.sideways) * wide / across;
    let upwards = sign(view.mirror.upside_down) * high / down;
    Matrix3x2::translation(-w / 2.0, -h / 2.0)
        * Matrix3x2::rotation(view.turn as f32 * 90.0)
        * Matrix3x2::scale(sideways, upwards)
        * Matrix3x2::translation(place.x as f32 + wide / 2.0, place.y as f32 + high / 2.0)
}
