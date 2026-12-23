//! Terminal rendering of the same transparent crystal as the desktop.
//! The icon export supplies a small RGBA sample, so even the router CLI
//! doesn't need a runtime image decoder or a graphics library.
use crate::term::{Depth, Rgb, Theme};

const SIDE: usize = 48;
const CRYSTAL: &[u8; SIDE * SIDE * 4] = include_bytes!("crystal.rgba");
const SAMPLES: usize = 3;

/// Crop transparent padding, keeping the pixels square in half-block cells.
pub fn columns(rows: usize) -> usize {
    (rows * 2 * 38).div_ceil(44)
}

fn pixel(left: f32, top: f32, size: f32, phase: Option<f32>) -> Option<Rgb> {
    let mut sum = [0u32; 3];
    let mut coverage = 0;
    for row in 0..SAMPLES {
        for col in 0..SAMPLES {
            let at =
                |base: f32, i: usize| (base + (i as f32 + 0.5) * size / SAMPLES as f32) as usize;
            let (x, y) = (at(left, col), at(top, row));
            if x >= SIDE || y >= SIDE {
                continue;
            }
            let start = (y * SIDE + x) * 4;
            let alpha = CRYSTAL[start + 3] as u32;
            coverage += alpha;
            for (i, channel) in sum.iter_mut().enumerate() {
                *channel += CRYSTAL[start + i] as u32 * alpha;
            }
        }
    }
    if coverage < 102 * (SAMPLES * SAMPLES) as u32 {
        return None;
    }
    // A diagonal glint travels over fixed facets while a check is running.
    let glint = phase.map_or(0.0, |p| {
        let distance = (left + 0.55 * top - (p.rem_euclid(1.0) * 92.0 - 9.0)) / 9.0;
        0.42 * (1.0 - distance.abs()).max(0.0).powi(2)
    });
    let [r, g, b] = sum.map(|value| {
        let base = value as f32 / coverage as f32;
        (base + (255.0 - base) * glint).round() as u8
    });
    Some((r, g, b))
}

pub fn logo(theme: &Theme, rows: usize, phase: Option<f32>) -> Vec<String> {
    let size = 44.0 / (rows * 2) as f32;
    let sample = |column: usize, row: usize| {
        pixel(
            5.0 + column as f32 * size,
            2.0 + row as f32 * size,
            size,
            phase,
        )
    };
    (0..rows)
        .map(|row| {
            let cells =
                (0..columns(rows)).map(|col| (sample(col, row * 2), sample(col, row * 2 + 1)));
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
        for depth in [Depth::None, Depth::Ansi16, Depth::Ansi256, Depth::Full] {
            for rows in [9, 11, 13] {
                for step in 0..16 {
                    let frame = logo(&Theme { depth, ..full() }, rows, Some(step as f32 / 16.0));
                    assert_eq!(frame.len(), rows);
                    assert!(frame.iter().all(|line| width(line) == columns(rows)));
                }
            }
        }
    }

    #[test]
    fn transparent_corners_and_lighter_upper_facets() {
        assert_eq!(pixel(1.0, 1.0, 1.0, None), None);
        let top = pixel(24.0, 8.0, 1.0, None).unwrap();
        let bottom = pixel(24.0, 40.0, 1.0, None).unwrap();
        assert!(top.0 > bottom.0 && top.1 > bottom.1 && top.2 > bottom.2);
        assert!(bottom.2 > bottom.0 && bottom.2 > bottom.1);
        assert_ne!(logo(&full(), 9, None), logo(&full(), 9, Some(0.5)));
    }
}
