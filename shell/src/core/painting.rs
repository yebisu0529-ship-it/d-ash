// SPDX-License-Identifier: GPL-3.0-or-later
// Copyright (C) 2026 Studio Yebisu. Additional permission for NVIDIA's libraries: LICENSE-NVIDIA-EXCEPTION.txt
//! Two painted scenes that stand in for a video: a bright coast and a dark city. They are drawn on the CPU,
//! because the graphics cards of this PC are usually busy with other work.

use super::Picture;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scene {
    /// Noon at the sea. White sand lies exactly where the control bar has to stay readable.
    Coast,
    /// Night over a bay with lit windows.
    City,
}

type Rgb = [f32; 3];

/// Paint the scene as it looks `seconds` into the video. `detail` below 1 paints fewer pixels and enlarges
/// them, like a video before upscaling.
pub fn paint(scene: Scene, width: u32, height: u32, seconds: f32, detail: f32) -> Picture {
    let shade = match scene {
        Scene::Coast => coast,
        Scene::City => city,
    };
    let (w, h) = (width as f32, height as f32);
    let (cells_x, cells_y) = ((w * detail).max(1.0), (h * detail).max(1.0));
    let sample = |x: f32, y: f32| {
        shade(((x + 0.5) / cells_x).min(1.0), ((y + 0.5) / cells_y).min(1.0), w / h, seconds)
    };

    let mut bgra = vec![255u8; (width * height * 4) as usize];
    let rows = bgra.chunks_exact_mut((width * 4) as usize).enumerate();
    let threads = 8;
    std::thread::scope(|scope| {
        let mut work: Vec<Vec<(usize, &mut [u8])>> = (0..threads).map(|_| Vec::new()).collect();
        for (y, row) in rows {
            work[y % threads].push((y, row));
        }
        for part in work {
            scope.spawn(|| {
                for (y, row) in part {
                    for (x, pixel) in row.as_chunks_mut::<4>().0.iter_mut().enumerate() {
                        let color = if detail >= 1.0 {
                            sample(x as f32, y as f32)
                        } else {
                            let (u, v) = ((x as f32 + 0.5) * detail - 0.5, (y as f32 + 0.5) * detail - 0.5);
                            smooth_between(u, v, sample)
                        };
                        for channel in 0..3 {
                            pixel[2 - channel] = (color[channel].clamp(0.0, 1.0) * 255.0 + 0.5) as u8;
                        }
                    }
                }
            });
        }
    });
    Picture { width, height, bgra }
}

/// Bilinear mix of the four samples around a point.
fn smooth_between(u: f32, v: f32, sample: impl Fn(f32, f32) -> Rgb) -> Rgb {
    let (x, y) = (u.floor(), v.floor());
    let top = mix(sample(x, y), sample(x + 1.0, y), u - x);
    let bottom = mix(sample(x, y + 1.0), sample(x + 1.0, y + 1.0), u - x);
    mix(top, bottom, v - y)
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t)
}

fn step(from: f32, to: f32, x: f32) -> f32 {
    let t = ((x - from) / (to - from)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn random(x: i32, y: i32) -> f32 {
    let mut h = (x as u32).wrapping_mul(374_761_393).wrapping_add((y as u32).wrapping_mul(668_265_263));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    ((h ^ (h >> 16)) & 0xffff) as f32 / 65535.0
}

fn noise(x: f32, y: f32) -> f32 {
    let (ix, iy) = (x.floor(), y.floor());
    let (tx, ty) = (step(0.0, 1.0, x - ix), step(0.0, 1.0, y - iy));
    let at = |dx: i32, dy: i32| random(ix as i32 + dx, iy as i32 + dy);
    let top = at(0, 0) + (at(1, 0) - at(0, 0)) * tx;
    let bottom = at(0, 1) + (at(1, 1) - at(0, 1)) * tx;
    top + (bottom - top) * ty
}

fn clouds(x: f32, y: f32) -> f32 {
    (0..5)
        .map(|octave| noise(x * (1 << octave) as f32, y * (1 << octave) as f32) / (2 << octave) as f32)
        .sum()
}

fn coast(x: f32, y: f32, aspect: f32, seconds: f32) -> Rgb {
    const HORIZON: f32 = 0.52;
    let px = x * aspect;
    let shore = 0.74 + 0.05 * (x - 0.4) + 0.012 * noise(px * 5.0 + 3.0, seconds * 0.4);
    if y < HORIZON {
        let height = (HORIZON - y) / HORIZON;
        let sky = mix([0.90, 0.95, 0.98], [0.33, 0.60, 0.88], step(0.0, 1.1, height));
        let drift = px * 1.6 + seconds * 0.01;
        let puff = step(0.50, 0.74, clouds(drift, y * 5.5 + 2.0)) * step(0.02, 0.25, height);
        let sky = mix(sky, [1.0, 1.0, 1.0], puff * 0.92);
        let hills = HORIZON - 0.05 * clouds(px * 2.2 + 9.0, 0.5) * step(0.75, 0.35, x);
        return if y > hills { mix([0.55, 0.70, 0.74], sky, 0.35) } else { sky };
    }
    if y < shore {
        let near = (y - HORIZON) / (shore - HORIZON);
        let sea = mix([0.30, 0.62, 0.74], [0.45, 0.84, 0.82], step(0.0, 1.0, near));
        let wave = noise(px * (60.0 - 40.0 * near), y * 260.0 + seconds * 2.0);
        let glint = step(0.80, 0.98, wave) * 0.55 * step(0.95, 0.2, (x - 0.68).abs() * 2.0);
        let foam = step(0.93, 1.0, near + 0.04 * noise(px * 30.0, seconds));
        let sail = sail_boat(px - (0.95 + seconds * 0.002), y - 0.50);
        return sail.unwrap_or(mix(mix(sea, [1.0; 3], glint), [0.99, 1.0, 0.99], foam));
    }
    let grain = noise(px * 420.0, y * 420.0) * 0.035 + clouds(px * 6.0, y * 18.0) * 0.07;
    let wet = step(0.05, 0.0, y - shore);
    mix([0.985 - grain, 0.965 - grain, 0.925 - grain], [0.80, 0.80, 0.77], wet)
}

fn sail_boat(x: f32, y: f32) -> Option<Rgb> {
    let hull = y > 0.040 && y < 0.055 && x.abs() < 0.036 - (y - 0.040) * 0.8;
    let sail = y > -0.06 && y < 0.036 && x > 0.002 && x < 0.03 * (y + 0.06) / 0.096;
    let jib = y > -0.04 && y < 0.036 && x < -0.002 && x > -0.022 * (y + 0.04) / 0.076;
    if hull {
        Some([0.62, 0.20, 0.16])
    } else if sail || jib {
        Some([0.98, 0.98, 0.96])
    } else {
        None
    }
}

fn city(x: f32, y: f32, aspect: f32, seconds: f32) -> Rgb {
    const WATER: f32 = 0.70;
    let above = |y: f32| -> Rgb {
        let px = x * aspect;
        let glow = step(0.1, 0.72, y);
        let mut sky = mix([0.008, 0.012, 0.035], [0.085, 0.065, 0.10], glow * glow);
        let (sx, sy) = (px * 90.0, y * 90.0);
        let star = random(sx.floor() as i32, sy.floor() as i32);
        let place = (sx.fract() - 0.5).hypot(sy.fract() - 0.5);
        if star > 0.985 && y < 0.5 {
            sky = mix(sky, [0.75, 0.80, 0.95], step(0.22, 0.05, place) * (star - 0.985) * 60.0);
        }
        let moon = (px - 0.36 * aspect).hypot(y - 0.20);
        sky = mix(sky, [0.96, 0.94, 0.86], step(0.038, 0.035, moon));
        sky = mix(sky, [0.30, 0.32, 0.42], step(0.30, 0.03, moon) * 0.35);
        for (scale, base, depth) in [(13.0, 0.50, 0.55), (9.0, 0.44, 1.0)] {
            let column = (px * scale + depth * 7.0).floor();
            let id = column as i32 + (depth * 100.0) as i32;
            let roof = base + 0.20 * random(id, 1) + if random(id, 2) > 0.8 { -0.10 } else { 0.0 };
            let inside = (px * scale + depth * 7.0).fract();
            if y > roof && (0.03..0.97).contains(&inside) {
                let wall = [0.016 * depth, 0.018 * depth, 0.030 * depth];
                let (wx, wy) = (inside * 7.0, (y - roof) * 62.0);
                let window =
                    (0.25..0.75).contains(&wx.fract()) && (0.3..0.75).contains(&wy.fract()) && wy > 0.9;
                let light = random(id * 31 + wx as i32, wy as i32 * 17);
                sky = if window && light > 0.62 {
                    mix(wall, [1.0, 0.78, 0.46], (light - 0.55) * 1.7 * depth)
                } else {
                    wall
                };
            }
        }
        sky
    };
    if y < WATER {
        return above(y);
    }
    let depth = (y - WATER) / (1.0 - WATER);
    let ripple = (noise(x * aspect * 14.0, y * 150.0 + seconds * 1.5) - 0.5) * 0.035 * (0.4 + depth);
    let mirrored = above((WATER - (y - WATER) * 0.85 + ripple).clamp(0.0, WATER - 0.001));
    mix([0.012, 0.018, 0.034], mirrored, 0.55 - 0.35 * depth)
}
