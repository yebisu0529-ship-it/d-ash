// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! The icons as paths on a field of 20 x 20. Edges lie on whole units, so they are sharp at 100 %.

use crate::ui::scene::Icon;
use std::f32::consts::PI;
use windows::Win32::Graphics::Direct2D::Common::{
    D2D_SIZE_F, D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_CLOSED,
    D2D1_FIGURE_END_OPEN,
};
use windows::Win32::Graphics::Direct2D::{
    D2D1_ARC_SEGMENT, D2D1_ARC_SIZE_LARGE, D2D1_ARC_SIZE_SMALL, D2D1_ELLIPSE, D2D1_SWEEP_DIRECTION_CLOCKWISE,
    ID2D1Brush, ID2D1DeviceContext, ID2D1Factory, ID2D1Geometry, ID2D1GeometrySink,
};
use windows::core::{Interface, Result};
use windows_numerics::Vector2;

type Points = &'static [(f32, f32)];

const PLAY: &[Points] = &[&[(4.0, 2.0), (18.0, 10.0), (4.0, 18.0)]];
const PAUSE: &[Points] = &[
    &[(4.0, 3.0), (8.0, 3.0), (8.0, 17.0), (4.0, 17.0)],
    &[(12.0, 3.0), (16.0, 3.0), (16.0, 17.0), (12.0, 17.0)],
];
const PREVIOUS: &[Points] =
    &[&[(3.0, 3.5), (5.0, 3.5), (5.0, 16.5), (3.0, 16.5)], &[(17.0, 3.5), (6.5, 10.0), (17.0, 16.5)]];
const NEXT: &[Points] =
    &[&[(15.0, 3.5), (17.0, 3.5), (17.0, 16.5), (15.0, 16.5)], &[(3.0, 3.5), (13.5, 10.0), (3.0, 16.5)]];
/// Three lines, the last one shorter, with a triangle in the corner that it leaves.
const LIST_LINES: &[Points] =
    &[&[(2.0, 4.0), (18.0, 4.0)], &[(2.0, 9.0), (18.0, 9.0)], &[(2.0, 14.0), (9.0, 14.0)]];
const LIST_HEAD: &[Points] = &[&[(12.5, 11.5), (18.5, 15.0), (12.5, 18.5)]];
const SPEAKER: &[Points] = &[&[(1.0, 7.0), (5.0, 7.0), (10.0, 2.5), (10.0, 17.5), (5.0, 13.0), (1.0, 13.0)]];
const CROSS: &[Points] = &[&[(13.0, 7.5), (18.0, 12.5)], &[(18.0, 7.5), (13.0, 12.5)]];
const ENTER: &[Points] = &[
    &[(8.0, 3.0), (3.0, 3.0), (3.0, 8.0)],
    &[(12.0, 3.0), (17.0, 3.0), (17.0, 8.0)],
    &[(3.0, 12.0), (3.0, 17.0), (8.0, 17.0)],
    &[(17.0, 12.0), (17.0, 17.0), (12.0, 17.0)],
];
const LEAVE: &[Points] = &[
    &[(8.0, 3.0), (8.0, 8.0), (3.0, 8.0)],
    &[(12.0, 3.0), (12.0, 8.0), (17.0, 8.0)],
    &[(3.0, 12.0), (8.0, 12.0), (8.0, 17.0)],
    &[(17.0, 12.0), (12.0, 12.0), (12.0, 17.0)],
];
/// An arrow that leaves a tray.
const EXPORT: &[Points] = &[
    &[(3.0, 11.0), (3.0, 17.0), (17.0, 17.0), (17.0, 11.0)],
    &[(10.0, 13.0), (10.0, 2.5)],
    &[(6.0, 6.5), (10.0, 2.5), (14.0, 6.5)],
];
/// The head of the replay arrow. Its tip points along the circle.
const REPLAY_HEAD: &[Points] = &[&[(9.5, 0.0), (9.5, 7.0), (4.5, 3.5)]];

pub struct Icons {
    play: ID2D1Geometry,
    pause: ID2D1Geometry,
    previous: ID2D1Geometry,
    next: ID2D1Geometry,
    list_lines: ID2D1Geometry,
    list_head: ID2D1Geometry,
    speaker: ID2D1Geometry,
    waves: ID2D1Geometry,
    cross: ID2D1Geometry,
    export: ID2D1Geometry,
    enter: ID2D1Geometry,
    leave: ID2D1Geometry,
    replay_circle: ID2D1Geometry,
    replay_head: ID2D1Geometry,
}

/// An arc around a center, from one angle to another, clockwise from the right.
struct Arc {
    center: (f32, f32),
    radius: f32,
    from: f32,
    to: f32,
}

impl Arc {
    fn at(&self, angle: f32) -> Vector2 {
        Vector2 { X: self.center.0 + self.radius * angle.cos(), Y: self.center.1 + self.radius * angle.sin() }
    }

    fn add_to(&self, sink: &ID2D1GeometrySink) {
        let size = D2D_SIZE_F { width: self.radius, height: self.radius };
        let arc_size = if self.to - self.from > PI { D2D1_ARC_SIZE_LARGE } else { D2D1_ARC_SIZE_SMALL };
        unsafe {
            sink.BeginFigure(self.at(self.from), D2D1_FIGURE_BEGIN_HOLLOW);
            sink.AddArc(&D2D1_ARC_SEGMENT {
                point: self.at(self.to),
                size,
                rotationAngle: 0.0,
                sweepDirection: D2D1_SWEEP_DIRECTION_CLOCKWISE,
                arcSize: arc_size,
            });
            sink.EndFigure(D2D1_FIGURE_END_OPEN);
        }
    }
}

fn path(factory: &ID2D1Factory, build: impl FnOnce(&ID2D1GeometrySink)) -> Result<ID2D1Geometry> {
    unsafe {
        let path = factory.CreatePathGeometry()?;
        let sink = path.Open()?;
        build(&sink);
        sink.Close()?;
        path.cast()
    }
}

fn shape(factory: &ID2D1Factory, figures: &[Points], filled: bool) -> Result<ID2D1Geometry> {
    path(factory, |sink| {
        for points in figures {
            let points: Vec<Vector2> = points.iter().map(|&(x, y)| Vector2 { X: x, Y: y }).collect();
            let (begin, end) = if filled {
                (D2D1_FIGURE_BEGIN_FILLED, D2D1_FIGURE_END_CLOSED)
            } else {
                (D2D1_FIGURE_BEGIN_HOLLOW, D2D1_FIGURE_END_OPEN)
            };
            unsafe {
                sink.BeginFigure(points[0], begin);
                sink.AddLines(&points[1..]);
                sink.EndFigure(end);
            }
        }
    })
}

impl Icons {
    pub fn new(factory: &ID2D1Factory) -> Result<Icons> {
        let wave = |radius: f32| Arc { center: (9.5, 10.0), radius, from: -PI / 4.0, to: PI / 4.0 };
        let circle = Arc { center: (10.0, 10.5), radius: 7.0, from: -PI / 2.0, to: PI * 1.2 };
        Ok(Icons {
            play: shape(factory, PLAY, true)?,
            pause: shape(factory, PAUSE, true)?,
            previous: shape(factory, PREVIOUS, true)?,
            next: shape(factory, NEXT, true)?,
            list_lines: shape(factory, LIST_LINES, false)?,
            list_head: shape(factory, LIST_HEAD, true)?,
            speaker: shape(factory, SPEAKER, true)?,
            waves: path(factory, |sink| {
                wave(4.5).add_to(sink);
                wave(8.5).add_to(sink);
            })?,
            cross: shape(factory, CROSS, false)?,
            export: shape(factory, EXPORT, false)?,
            enter: shape(factory, ENTER, false)?,
            leave: shape(factory, LEAVE, false)?,
            replay_circle: path(factory, |sink| circle.add_to(sink))?,
            replay_head: shape(factory, REPLAY_HEAD, true)?,
        })
    }

    pub fn draw(&self, dc: &ID2D1DeviceContext, icon: Icon, brush: &impl Interface) {
        let Ok(brush) = brush.cast::<ID2D1Brush>() else { return };
        let fill = |shape: &ID2D1Geometry| unsafe { dc.FillGeometry(shape, &brush, None) };
        let line = |shape: &ID2D1Geometry, width: f32| unsafe { dc.DrawGeometry(shape, &brush, width, None) };
        match icon {
            Icon::Play => fill(&self.play),
            Icon::Pause => fill(&self.pause),
            Icon::Previous => fill(&self.previous),
            Icon::Next => fill(&self.next),
            Icon::List => {
                line(&self.list_lines, 2.0);
                fill(&self.list_head);
            }
            Icon::Menu => {
                for x in [3.5, 10.0, 16.5] {
                    let dot = D2D1_ELLIPSE { point: Vector2 { X: x, Y: 10.0 }, radiusX: 1.75, radiusY: 1.75 };
                    unsafe { dc.FillEllipse(&dot, &brush) };
                }
            }
            Icon::Replay => {
                line(&self.replay_circle, 2.0);
                fill(&self.replay_head);
            }
            Icon::Speaker => {
                fill(&self.speaker);
                line(&self.waves, 1.75);
            }
            Icon::SpeakerOff => {
                fill(&self.speaker);
                line(&self.cross, 1.75);
            }
            Icon::Export => line(&self.export, 2.0),
            Icon::EnterFullscreen => line(&self.enter, 2.0),
            Icon::LeaveFullscreen => line(&self.leave, 2.0),
        }
    }
}
