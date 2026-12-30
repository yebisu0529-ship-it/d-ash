// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The interface on top of the video: a topmost DirectComposition target on the player window with one visual
//! per layer. A layer is drawn again only when its operations change. Fades and movements are animations
//! that the compositor runs by itself. While nothing is visible the target has no root, so that Windows can
//! send the video straight to the monitor.

use crate::draw::text::Type;
use crate::draw::{Painter, create_device};
use crate::log;
use crate::time::{MS, SECOND};
use crate::ui::scene::{Layer, LayerId, Motion, Op};
use std::rc::Rc;
use windows::Win32::Foundation::{HWND, LUID, POINT};
use windows::Win32::Graphics::Direct2D::ID2D1DeviceContext;
use windows::Win32::Graphics::DirectComposition::{
    DCompositionCreateDevice2, IDCompositionDesktopDevice, IDCompositionSurface, IDCompositionTarget,
    IDCompositionVisual, IDCompositionVisual2, IDCompositionVisual3,
};
use windows::Win32::Graphics::Dxgi::Common::{DXGI_ALPHA_MODE_PREMULTIPLIED, DXGI_FORMAT_B8G8R8A8_UNORM};
use windows::Win32::Graphics::Dxgi::{CreateDXGIFactory1, IDXGIAdapter, IDXGIAdapter1, IDXGIFactory1};
use windows::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
use windows::core::{Interface, Result};

const FADE_IN: i64 = 120 * MS;
const FADE_OUT: i64 = 250 * MS;
/// Dimming what has been standing still is meant to go unnoticed.
const DIM: i64 = SECOND;
const GLIDE: i64 = 160 * MS;
const RETRY_AFTER: i64 = SECOND;

/// The graphics card that drives the monitor the window is on.
pub fn adapter_of(hwnd: HWND) -> Result<IDXGIAdapter> {
    unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1()?;
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let adapters = (0..).map_while(|index| factory.EnumAdapters1(index).ok());
        for adapter in adapters {
            let mut outputs = (0..).map_while(|index| adapter.EnumOutputs(index).ok());
            if outputs.any(|output| output.GetDesc().is_ok_and(|desc| desc.Monitor == monitor)) {
                return adapter.cast();
            }
        }
        factory.EnumAdapters1(0)?.cast()
    }
}

fn luid_of(adapter: &IDXGIAdapter) -> Result<LUID> {
    Ok(unsafe { adapter.cast::<IDXGIAdapter1>()?.GetDesc1()? }.AdapterLuid)
}

/// A value on its way: fast at first, slow at the end. The compositor runs the same curve.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Ramp {
    from: f32,
    to: f32,
    start: i64,
    length: i64,
}

impl Ramp {
    fn resting(value: f32) -> Ramp {
        Ramp { from: value, to: value, start: 0, length: 0 }
    }

    fn at(&self, now: i64) -> f32 {
        if now >= self.start + self.length {
            return self.to;
        }
        let u = ((now - self.start) as f32 / self.length as f32).clamp(0.0, 1.0);
        self.from + (self.to - self.from) * (2.0 * u - u * u)
    }

    fn end(&self) -> i64 {
        self.start + self.length
    }

    /// Go to a new value from wherever the old movement is now.
    fn towards(&self, to: f32, now: i64, length: i64) -> Ramp {
        Ramp { from: self.at(now), to, start: now, length }
    }
}

struct Part {
    id: LayerId,
    visual: IDCompositionVisual3,
    surface: Option<(IDCompositionSurface, u32, u32)>,
    drawn: Vec<Op>,
    drawn_scale: f32,
    x: i32,
    y: Ramp,
    opacity: Ramp,
    attached: bool,
}

impl Part {
    fn gone(&self, now: i64) -> bool {
        self.opacity.to == 0.0 && now >= self.opacity.end()
    }
}

/// Everything that lives on one graphics device.
struct Stage {
    painter: Painter,
    device: IDCompositionDesktopDevice,
    target: IDCompositionTarget,
    root: IDCompositionVisual2,
    root_attached: bool,
    parts: Vec<Part>,
    adapter: LUID,
}

pub struct Overlay {
    hwnd: HWND,
    text: Rc<Type>,
    stage: Option<Stage>,
    retry_at: i64,
    redraws: u64,
}

impl Overlay {
    pub fn new(hwnd: HWND, text: Rc<Type>) -> Overlay {
        Overlay { hwnd, text, stage: None, retry_at: 0, redraws: 0 }
    }

    /// The window may have moved to a monitor on another graphics card.
    pub fn check_monitor(&mut self) {
        let Some(stage) = &self.stage else { return };
        if adapter_of(self.hwnd).and_then(|adapter| luid_of(&adapter)).is_ok_and(|luid| luid != stage.adapter)
        {
            log::info("the window moved to another graphics card");
            self.stage = None;
        }
    }

    pub fn show(&mut self, scene: &[Layer], scale: f32, now: i64) {
        let visible = scene.iter().any(|layer| layer.opacity > 0.0);
        if self.stage.is_none() {
            if !visible || now < self.retry_at {
                return;
            }
            match Stage::new(self.hwnd, self.text.clone()) {
                Ok(stage) => self.stage = Some(stage),
                Err(e) => return self.lost(&e, now),
            }
        }
        if let Some(stage) = &mut self.stage {
            match stage.show(scene, scale, now) {
                Ok(redraws) => self.redraws += redraws,
                Err(e) => self.lost(&e, now),
            }
        }
    }

    /// A driver update or a crash takes every device with it. Start again with new ones.
    fn lost(&mut self, error: &windows::core::Error, now: i64) {
        log::warn(&format!("the overlay lost its graphics device: {error}"));
        self.stage = None;
        self.retry_at = now + RETRY_AFTER;
    }

    /// How many layers have been drawn so far, and whether anything lies over the video now.
    pub fn work_done(&self) -> (u64, bool) {
        (self.redraws, self.stage.as_ref().is_some_and(|stage| stage.root_attached))
    }

    /// When a layer has finished fading out and can be taken away.
    pub fn next_change(&self, now: i64) -> Option<i64> {
        let Some(stage) = &self.stage else { return (self.retry_at > now).then_some(self.retry_at) };
        let leaving = stage.parts.iter().filter(|part| part.attached && part.opacity.to == 0.0);
        leaving.map(|part| part.opacity.end()).min()
    }
}

impl Stage {
    fn new(hwnd: HWND, text: Rc<Type>) -> Result<Stage> {
        unsafe {
            let adapter = adapter_of(hwnd)?;
            let painter = Painter::new(&create_device(Some(&adapter))?, text)?;
            let device: IDCompositionDesktopDevice = DCompositionCreateDevice2(&painter.device)?;
            let target = device.CreateTargetForHwnd(hwnd, true)?;
            let root = device.CreateVisual()?;
            Ok(Stage {
                adapter: luid_of(&adapter)?,
                painter,
                device,
                target,
                root,
                root_attached: false,
                parts: Vec::new(),
            })
        }
    }

    /// Returns how many layers had to be drawn.
    fn show(&mut self, scene: &[Layer], scale: f32, now: i64) -> Result<u64> {
        let mut changed = false;
        let mut redraws = 0;
        if self.parts.is_empty() {
            for layer in scene {
                self.parts.push(Part {
                    id: layer.id,
                    visual: unsafe { self.device.CreateVisual()?.cast()? },
                    surface: None,
                    drawn: Vec::new(),
                    drawn_scale: 0.0,
                    x: 0,
                    y: Ramp::resting(0.0),
                    opacity: Ramp::resting(0.0),
                    attached: false,
                });
            }
        }
        for (index, layer) in scene.iter().enumerate() {
            debug_assert_eq!(self.parts[index].id, layer.id);
            if layer.opacity > 0.0 {
                let drawn = self.draw(index, layer, scale)?;
                redraws += drawn as u64;
                changed |= drawn;
                changed |= self.place(index, layer, scale, now)?;
            }
            changed |= self.fade(index, layer, now)?;
        }
        changed |= self.arrange(now)?;
        if changed {
            unsafe { self.device.Commit()? };
        }
        Ok(redraws)
    }

    fn draw(&mut self, index: usize, layer: &Layer, scale: f32) -> Result<bool> {
        let part = &mut self.parts[index];
        let (_, _, width, height) = layer.pixels(scale);
        let same_size = part.surface.as_ref().is_some_and(|(_, w, h)| (*w, *h) == (width, height));
        if same_size && part.drawn_scale == scale && part.drawn == layer.ops {
            return Ok(false);
        }
        unsafe {
            if !same_size {
                let format = DXGI_FORMAT_B8G8R8A8_UNORM;
                let surface =
                    self.device.CreateSurface(width, height, format, DXGI_ALPHA_MODE_PREMULTIPLIED)?;
                part.visual.SetContent(&surface)?;
                part.surface = Some((surface, width, height));
            }
            let (surface, ..) = part.surface.as_ref().expect("the surface was just made");
            let mut origin = POINT::default();
            let dc: ID2D1DeviceContext = surface.BeginDraw(None, &mut origin)?;
            dc.Clear(None);
            let drawn = self.painter.draw(&dc, &layer.ops, (origin.x, origin.y), scale);
            surface.EndDraw()?;
            drawn?;
        }
        part.drawn = layer.ops.clone();
        part.drawn_scale = scale;
        Ok(true)
    }

    fn place(&mut self, index: usize, layer: &Layer, scale: f32, now: i64) -> Result<bool> {
        let (x, y, ..) = layer.pixels(scale);
        let part = &mut self.parts[index];
        let mut changed = false;
        unsafe {
            if part.x != x || !part.attached {
                part.x = x;
                part.visual.SetOffsetX2(x as f32)?;
                changed = true;
            }
            if part.y.to != y as f32 || !part.attached {
                let glides = layer.motion == Motion::Glide && part.attached;
                if glides {
                    part.y = part.y.towards(y as f32, now, GLIDE);
                    part.visual.SetOffsetY(&animation(&self.device, part.y)?)?;
                } else {
                    part.y = Ramp::resting(y as f32);
                    part.visual.SetOffsetY2(y as f32)?;
                }
                changed = true;
            }
        }
        Ok(changed)
    }

    fn fade(&mut self, index: usize, layer: &Layer, now: i64) -> Result<bool> {
        let part = &mut self.parts[index];
        let to = layer.opacity;
        if part.opacity.to == to {
            return Ok(false);
        }
        let from = part.opacity.at(now);
        let length = match layer.motion {
            Motion::Glide | Motion::Cut => 0,
            Motion::Fade if to == 0.0 => FADE_OUT,
            Motion::Fade if to < from => DIM,
            Motion::Fade => FADE_IN,
        };
        unsafe {
            if length == 0 {
                part.opacity = Ramp::resting(to);
                part.visual.SetOpacity2(to)?;
            } else {
                part.opacity = part.opacity.towards(to, now, length);
                part.visual.SetOpacity(&animation(&self.device, part.opacity)?)?;
            }
        }
        Ok(true)
    }

    /// Put visible layers into the tree in their order and take away the ones that have faded out.
    fn arrange(&mut self, now: i64) -> Result<bool> {
        let mut changed = false;
        for part in &mut self.parts {
            let wanted = !part.gone(now);
            changed |= part.attached != wanted;
            part.attached = wanted;
            if !wanted && part.surface.is_some() {
                part.surface = None;
                part.drawn.clear();
                unsafe { part.visual.SetContent(None)? };
                changed = true;
            }
        }
        if !changed {
            return Ok(false);
        }
        unsafe {
            self.root.RemoveAllVisuals()?;
            let mut below: Option<&IDCompositionVisual> = None;
            for part in self.parts.iter().filter(|part| part.attached) {
                let visual: &IDCompositionVisual = &part.visual;
                self.root.AddVisual(visual, below.is_some(), below)?;
                below = Some(visual);
            }
            let any = below.is_some();
            if any != self.root_attached {
                let root: &IDCompositionVisual = &self.root;
                self.target.SetRoot(any.then_some(root))?;
                self.root_attached = any;
            }
        }
        Ok(true)
    }
}

fn animation(
    device: &IDCompositionDesktopDevice,
    ramp: Ramp,
) -> Result<windows::Win32::Graphics::DirectComposition::IDCompositionAnimation> {
    let seconds = ramp.length as f64 / SECOND as f64;
    let (way, time) = (ramp.to - ramp.from, seconds as f32);
    unsafe {
        let animation = device.CreateAnimation()?;
        animation.AddCubic(0.0, ramp.from, 2.0 * way / time, -way / (time * time), 0.0)?;
        animation.End(seconds, ramp.to)?;
        Ok(animation)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_fade_that_turns_back_continues_from_where_it_is() {
        let shown = Ramp::resting(0.0).towards(1.0, 0, 120 * MS);
        assert_eq!(shown.at(0), 0.0);
        assert_eq!(shown.at(60 * MS), 0.75, "fast at first");
        assert_eq!(shown.at(120 * MS), 1.0);
        let hidden = shown.towards(0.0, 60 * MS, 250 * MS);
        assert_eq!(hidden.at(60 * MS), 0.75, "no jump");
        assert_eq!(hidden.at(310 * MS), 0.0);
    }
}
