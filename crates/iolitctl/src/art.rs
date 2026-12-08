//! The icon's "io" drawn in the terminal: the crystal "i" turns around its
//! axis and a comet runs along the "o" while something is being searched.
//!
//! Coordinates are those of `resources/icon-dark.svg`. Each character cell is
//! two square pixels drawn with half blocks, so facets keep their colours.
use crate::term::{BRAND, Depth, FACET_1, FACET_2, FACET_3, FACET_4, RING, Rgb, Theme};

/// The part of the icon that is drawn: left, top, width, height.
const VIEW: (f32, f32, f32, f32) = (216.0, 178.0, 580.0, 668.0);
/// Axis of the crystal and the height the camera looks at.
const AXIS: f32 = 299.0;
const LEVEL: f32 = 600.0;
/// Camera tilt of 30 degrees, as the icon's facets are drawn.
const SIN: f32 = 0.5;
const COS: f32 = 0.866_025_4;
const RING_CENTRE: (f32, f32) = (593.0, 634.0);
const RING_RADII: (f32, f32) = (100.0, 196.0);
const SAMPLES: usize = 3;

type Vec3 = [f32; 3];

fn dot(a: Vec3, b: Vec3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

/// Rotation around the vertical axis.
fn turn(v: Vec3, angle: f32) -> Vec3 {
    let (s, c) = angle.sin_cos();
    [v[0] * c + v[2] * s, v[1], -v[0] * s + v[2] * c]
}

/// A convex solid as half-spaces `normal · p <= offset`.
struct Solid {
    planes: Vec<(Vec3, f32)>,
}

impl Solid {
    fn new(planes: impl IntoIterator<Item = (Vec3, f32)>) -> Self {
        Self {
            planes: planes
                .into_iter()
                .map(|(n, k)| {
                    let len = dot(n, n).sqrt();
                    ([n[0] / len, n[1] / len, n[2] / len], k / len)
                })
                .collect(),
        }
    }

    /// Distance and face normal where a ray enters the solid.
    fn hit(&self, origin: Vec3, direction: Vec3) -> Option<(f32, Vec3)> {
        let (mut enter, mut exit) = (f32::MIN, f32::MAX);
        let mut normal = [0.0; 3];
        for &(n, k) in &self.planes {
            let along = dot(n, direction);
            let distance = k - dot(n, origin);
            if along.abs() < 1e-6 {
                if distance < 0.0 {
                    return None;
                }
                continue;
            }
            let t = distance / along;
            if along < 0.0 && t > enter {
                (enter, normal) = (t, n);
            } else if along > 0.0 && t < exit {
                exit = t;
            }
        }
        (enter <= exit).then_some((enter, normal))
    }
}

/// Horizontal normals of a square seen corner first.
const SIDES: [(f32, f32); 4] = [(-1.0, 1.0), (1.0, 1.0), (1.0, -1.0), (-1.0, -1.0)];
const HALF: f32 = std::f32::consts::FRAC_1_SQRT_2;

fn height(icon_y: f32) -> f32 {
    (LEVEL - icon_y) / COS
}

/// The square prism with its low pointed top: the body of the "i".
fn prism() -> Solid {
    // Half-diagonal 64, as from x 235 to the axis at 299.
    let face = 64.0 * HALF;
    let (top, bottom, apex) = (height(398.0), height(770.0), height(334.0));
    let rise = apex - top;
    let sides = SIDES.iter().flat_map(|&(x, z)| {
        let (x, z) = (x * HALF, z * HALF);
        [
            ([x, 0.0, z], face),
            ([x * rise, face, z * rise], face * apex),
        ]
    });
    Solid::new(sides.chain([([0.0, -1.0, 0.0], -bottom)]))
}

/// The diamond above it: the dot of the "i".
fn diamond() -> Solid {
    // Equator from x 249 to 349 at y 240, tips at y 190 and 290.
    let face = 50.0 * HALF;
    let (centre, half) = (height(240.0), 50.0 / COS);
    Solid::new(SIDES.iter().flat_map(|&(x, z)| {
        let (x, z) = (x * HALF * half, z * HALF * half);
        [
            ([x, face, z], face * half + face * centre),
            ([x, -face, z], face * half - face * centre),
        ]
    }))
}

fn mix(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    let part = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
    (part(a.0, b.0), part(a.1, b.1), part(a.2, b.2))
}

fn gradient(stops: &[(f32, Rgb)], at: f32) -> Rgb {
    let mut previous = stops[0];
    for &stop in stops {
        if at <= stop.0 {
            let span = (stop.0 - previous.0).max(1e-6);
            return mix(previous.1, stop.1, (at - previous.0) / span);
        }
        previous = stop;
    }
    previous.1
}

/// Facet colour for a face lit from the upper left. The stops sit at the
/// light each visible face gets at rest, so the resting crystal wears the
/// icon's four violets: left roof, right roof, left side, right side.
fn shade(normal: Vec3) -> Rgb {
    let light = [-0.2516, 0.956, 0.151];
    gradient(
        &[
            (-0.6, (0x55, 0x40, 0xb8)),
            (-0.071, FACET_4),
            (0.285, FACET_3),
            (0.438, FACET_2),
            (0.742, FACET_1),
            (1.0, (0xe4, 0xdc, 0xff)),
        ],
        dot(normal, light),
    )
}

struct Scene {
    prism: Solid,
    diamond: Solid,
    angle: f32,
    comet: Option<f32>,
    light_theme: bool,
}

impl Scene {
    fn sample(&self, x: f32, y: f32) -> Option<Rgb> {
        let (dx, dy) = (x - RING_CENTRE.0, y - RING_CENTRE.1);
        let radius = dx.hypot(dy);
        if radius >= RING_RADII.0 && radius <= RING_RADII.1 {
            return Some(self.ring(dy.atan2(dx)));
        }
        // An orthographic ray through the screen point.
        let (sx, sy) = (x - AXIS, LEVEL - y);
        let direction = [0.0, -SIN, -COS];
        let origin = [sx, sy * COS + 2000.0 * SIN, -sy * SIN + 2000.0 * COS];
        let mut nearest: Option<(f32, Vec3)> = None;
        for (solid, angle) in [(&self.prism, self.angle), (&self.diamond, -self.angle)] {
            let hit = solid.hit(turn(origin, -angle), turn(direction, -angle));
            if let Some((t, normal)) = hit
                && nearest.is_none_or(|(best, _)| t < best)
            {
                nearest = Some((t, turn(normal, angle)));
            }
        }
        nearest.map(|(_, normal)| shade(normal))
    }

    fn ring(&self, angle: f32) -> Rgb {
        let solid = if self.light_theme { BRAND } else { RING };
        let Some(position) = self.comet else {
            return solid;
        };
        // Zero at the comet's head, growing along its tail.
        let behind = (position - angle / std::f32::consts::TAU).rem_euclid(1.0);
        // A bright head with a violet tail, so the ring stays readable.
        if self.light_theme {
            gradient(&[(0.0, FACET_1), (0.3, FACET_3), (1.0, BRAND)], behind)
        } else {
            gradient(
                &[
                    (0.0, solid),
                    (0.15, FACET_1),
                    (0.45, FACET_2),
                    (1.0, FACET_4),
                ],
                behind,
            )
        }
    }

    /// Average colour of a square pixel, or nothing if mostly empty.
    fn pixel(&self, left: f32, top: f32, size: f32) -> Option<Rgb> {
        let (mut sum, mut hits) = ([0u32; 3], 0u32);
        for row in 0..SAMPLES {
            for column in 0..SAMPLES {
                let at = |i: usize| (i as f32 + 0.5) / SAMPLES as f32 * size;
                if let Some((r, g, b)) = self.sample(left + at(column), top + at(row)) {
                    sum = [sum[0] + r as u32, sum[1] + g as u32, sum[2] + b as u32];
                    hits += 1;
                }
            }
        }
        (hits * 5 >= (SAMPLES * SAMPLES) as u32 * 2).then(|| {
            let part = |i: usize| (sum[i] / hits) as u8;
            (part(0), part(1), part(2))
        })
    }
}

/// Columns taken by a logo of the given rows.
pub fn columns(rows: usize) -> usize {
    (VIEW.2 / (VIEW.3 / (rows * 2) as f32)).ceil() as usize
}

/// The logo as `rows` lines of equal width. `angle` turns the crystal and
/// `comet` (turns, any value) puts a running highlight on the ring.
pub fn logo(theme: &Theme, rows: usize, angle: f32, comet: Option<f32>) -> Vec<String> {
    let scene = Scene {
        prism: prism(),
        diamond: diamond(),
        angle,
        comet,
        light_theme: theme.light,
    };
    let size = VIEW.3 / (rows * 2) as f32;
    let pixel = |column: usize, row: usize| {
        scene.pixel(
            VIEW.0 + column as f32 * size,
            VIEW.1 + row as f32 * size,
            size,
        )
    };
    (0..rows)
        .map(|row| {
            let cells = (0..columns(rows))
                .map(|column| (pixel(column, row * 2), pixel(column, row * 2 + 1)));
            line(theme, cells)
        })
        .collect()
}

fn line(theme: &Theme, cells: impl Iterator<Item = (Option<Rgb>, Option<Rgb>)>) -> String {
    let mut text = String::new();
    let mut current = String::new();
    for (top, bottom) in cells {
        if theme.depth == Depth::None {
            text.push(plain(top, bottom));
            continue;
        }
        let (symbol, style) = match (top, bottom) {
            (None, None) => (' ', String::new()),
            (Some(top), None) => ('▀', theme.sgr(top, false)),
            (None, Some(bottom)) => ('▄', theme.sgr(bottom, false)),
            (Some(top), Some(bottom)) => {
                let (top, under) = (theme.sgr(top, false), theme.sgr(bottom, false));
                if top == under {
                    ('█', top)
                } else {
                    ('▀', format!("{top};{}", theme.sgr(bottom, true)))
                }
            }
        };
        if style != current {
            if !current.is_empty() {
                text.push_str("\x1b[0m");
            }
            if !style.is_empty() {
                text.push_str(&format!("\x1b[{style}m"));
            }
            current = style;
        }
        text.push(symbol);
    }
    if !current.is_empty() {
        text.push_str("\x1b[0m");
    }
    text
}

/// Without colour the facets become characters of different density.
fn plain(top: Option<Rgb>, bottom: Option<Rgb>) -> char {
    let luma = |(r, g, b): Rgb| (299 * r as u32 + 587 * g as u32 + 114 * b as u32) / 1000;
    match (top.map(luma), bottom.map(luma)) {
        (None, None) => ' ',
        (Some(_), None) => '\'',
        (None, Some(_)) => '.',
        (Some(a), Some(b)) => match (a + b) / 2 {
            0..90 => ':',
            90..130 => '+',
            130..170 => '*',
            170..215 => '#',
            _ => '@',
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::term::width;

    fn full() -> Theme {
        Theme {
            depth: Depth::Full,
            light: false,
            tty: true,
        }
    }

    #[test]
    fn every_frame_has_the_same_shape() {
        for step in 0..16 {
            let frame = logo(&full(), 13, step as f32 * 0.4, Some(step as f32 / 16.0));
            assert_eq!(frame.len(), 13);
            assert!(frame.iter().all(|line| width(line) == columns(13)));
        }
    }

    #[test]
    fn the_resting_logo_wears_the_icon_colours() {
        let drawn = logo(&full(), 13, 0.0, None).join("\n");
        for colour in [FACET_1, FACET_2, FACET_3, FACET_4, RING] {
            let (r, g, b) = colour;
            // Faces are flat, so their exact colour appears (lighting rounds
            // to within a couple of steps).
            let near = (-4i16..=4).any(|d| {
                let f = |v: u8| (v as i16 + d).clamp(0, 255);
                drawn.contains(&format!("2;{};{};{}", f(r), f(g), f(b)))
            });
            assert!(near, "missing {colour:?}");
        }
    }

    #[test]
    fn the_crystal_turns() {
        let theme = full();
        assert_ne!(logo(&theme, 13, 0.0, None), logo(&theme, 13, 0.6, None));
    }
}
