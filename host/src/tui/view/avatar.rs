//! A bot's character as the apps draw it (iOS `CharacterAvatar.swift`, desktop `Avatar.tsx`, Android
//! `CharacterAvatar.kt`): the square grid of dots inside its silhouette, shaded as a lit ball, with hollow
//! eyes. Small avatars are braille dots (one terminal cell holds 2 × 4 of them, on a square pitch); the
//! large one draws the apps' 9 × 9 grid a glyph per dot.

use std::f64::consts::PI;

use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};

use super::super::app::{App, Bot, Mark};
use super::style::{bot_color, bot_hex, rgb, theme};

/// How a bot stands outside its chat, as its face shows it (iOS `Bot.mood`).
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Mood {
    Idle,
    Working,
    NeedsYou,
}

fn mood(b: &Bot) -> Mood {
    match b.roster_mark() {
        Mark::Need => Mood::NeedsYou,
        Mark::Work => Mood::Working,
        _ => Mood::Idle,
    }
}

/// Where the light sits and where the eyes look (iOS `DottedBody.Pose`).
struct Pose {
    yaw: f64,
    glance: i8,
    blinking: bool,
    ripple: Option<f64>,
}

impl Pose {
    /// The mood at `t` seconds: a working face turns its light and glances; the others hold their still pose
    /// (iOS `Pose.still`), so a waiting card doesn't keep the terminal redrawing.
    fn at(mood: Mood, t: f64) -> Self {
        match mood {
            Mood::Idle => Self { yaw: -0.7, glance: 0, blinking: false, ripple: None },
            Mood::Working => {
                // Whole-cell steps left / center / right, like a small display.
                let look = ((t * 2.0 * PI) / 3.2).sin() * 1.4;
                let glance = if look >= 0.5 {
                    1
                } else if look <= -0.5 {
                    -1
                } else {
                    0
                };
                Self { yaw: t * 1.4, glance, blinking: (t / 4.7).fract() < 0.035, ripple: None }
            }
            Mood::NeedsYou => Self { yaw: 0.0, glance: 0, blinking: false, ripple: Some(0.6) },
        }
    }
}

/// One dot of the grid: grey ink (0.4…0.8) and how much of the bot's color shows (0…1).
#[derive(Clone, Copy)]
struct Ink {
    row: u8,
    col: u8,
    grey: f64,
    tint: f64,
}

/// The eye cells of a `cells` grid: the apps' 9 × 9 and 7 × 7 ones, and the terminal's 8 × 8 and 4 × 4.
fn eyes(cells: u8) -> (&'static [u8], &'static [u8]) {
    match cells {
        9 => (&[3, 4], &[3, 6]),
        8 => (&[3, 4], &[2, 5]),
        7 => (&[2, 3], &[2, 4]),
        _ => (&[1], &[1, 2]),
    }
}

/// The visible dots of `shape` on a `cells` grid, shaded for `pose`; the eyes stay hollow.
fn inks(shape: &str, cells: u8, pose: &Pose) -> Vec<Ink> {
    let (rows, cols) = eyes(cells);
    let rows = if pose.blinking { &rows[rows.len() - 1..] } else { rows };
    let (lx, ly, lz) = (pose.yaw.sin() * 0.8, 0.55, pose.yaw.cos() * 0.5 + 0.6); // never fully behind
    let ll = (lx * lx + ly * ly + lz * lz).sqrt();
    let step = 1.0 / f64::from(cells);
    let covered = coverage(shape, cells);
    let shown = |row: u8, col: u8| covered[usize::from(row) * usize::from(cells) + usize::from(col)];
    let mut out = Vec::new();
    for row in 0..cells {
        let is_eye = |col: u8| {
            rows.contains(&row) && cols.iter().any(|&c| i16::from(c) + i16::from(pose.glance) == i16::from(col))
        };
        // Eyes need a face around them: on a row of nothing but eyes (a 4 × 4 wedge's) they would erase it.
        let face = (0..cells).any(|c| !is_eye(c) && shown(row, c));
        for col in 0..cells {
            if (is_eye(col) && face) || !shown(row, col) {
                continue;
            }
            let (x, y) = ((f64::from(col) + 0.5) * step, (f64::from(row) + 0.5) * step);
            let (u, v) = (x * 2.0 - 1.0, 1.0 - y * 2.0);
            let z = (1.0 - u * u - v * v).max(0.2).sqrt();
            let nl = (u * u + v * v + z * z).sqrt();
            let mut shade = 0.3 + 0.7 * ((u * lx + v * ly + z * lz) / (nl * ll)).max(0.0);
            if let Some(phase) = pose.ripple {
                shade *= 0.6 + 0.4 * (0.5 + 0.5 * ((u * u + v * v).sqrt() * 9.0 - phase).sin());
            }
            let tint = if shade > 0.6 { (shade - 0.6) / 0.4 } else { 0.0 };
            out.push(Ink { row, col, grey: 0.4 + 0.4 * shade, tint });
        }
    }
    out
}

/// Which dots of a `cells` grid show, row by row: the apps test each dot's center; a grid coarser than theirs (the
/// terminal's 4 × 4) takes a dot the silhouette mostly covers, so a narrow top or side isn't lost.
fn coverage(shape: &str, cells: u8) -> Vec<bool> {
    let inside = silhouette(shape);
    let step = 1.0 / f64::from(cells);
    let at = |row: u8, col: u8| {
        if cells >= 7 {
            return inside((f64::from(col) + 0.5) * step, (f64::from(row) + 0.5) * step);
        }
        let hits = (0..16u8)
            .filter(|i| {
                let (dx, dy) = (f64::from(i % 4) + 0.5, f64::from(i / 4) + 0.5);
                inside((f64::from(col) + dx / 4.0) * step, (f64::from(row) + dy / 4.0) * step)
            })
            .count();
        hits >= 6
    };
    (0..cells).flat_map(|row| (0..cells).map(move |col| (row, col))).map(|(row, col)| at(row, col)).collect()
}

/// The silhouette as a test of a point (`x`, `y`) in the unit square (the apps' `CharacterShape`), its outline
/// built once.
fn silhouette(shape: &str) -> Box<dyn Fn(f64, f64) -> bool> {
    fn ellipse(x: f64, y: f64, (cx, cy, rx, ry): (f64, f64, f64, f64)) -> bool {
        ((x - cx) / rx).powi(2) + ((y - cy) / ry).powi(2) <= 1.0
    }
    fn rounded(x: f64, y: f64, (rx, ry, rw, rh, r): (f64, f64, f64, f64, f64)) -> bool {
        let (dx, dy) = ((rx + r - x).max(x - (rx + rw - r)).max(0.0), (ry + r - y).max(y - (ry + rh - r)).max(0.0));
        x >= rx && x <= rx + rw && y >= ry && y <= ry + rh && dx * dx + dy * dy <= r * r
    }
    match shape {
        "pebble" => Box::new(|x, y| ellipse(x, y, (0.5, 0.5, 0.5, 0.4))),
        "squircle" => Box::new(|x, y| rounded(x, y, (0.04, 0.04, 0.92, 0.92, 0.3))),
        "tablet" => Box::new(|x, y| rounded(x, y, (0.14, 0.0, 0.72, 1.0, 0.22))),
        "wedge" => {
            let mut p = vec![(0.5, 0.04)];
            quad(&mut p, (0.9, 0.4), (0.98, 0.86));
            quad(&mut p, (0.5, 1.04), (0.02, 0.86));
            quad(&mut p, (0.1, 0.4), (0.5, 0.04));
            Box::new(move |x, y| in_polygon(&p, x, y))
        }
        "hex" => {
            let p: Vec<(f64, f64)> = (0..6)
                .map(|i| {
                    let a = f64::from(i) * PI / 3.0 - PI / 2.0;
                    (0.5 + a.cos() * 0.49, 0.5 + a.sin() * 0.49)
                })
                .collect();
            // Its outline is stroked 0.08 wide, rounding the corners.
            Box::new(move |x, y| {
                in_polygon(&p, x, y) || (0..6).any(|i| segment_distance(p[i], p[(i + 1) % 6], x, y) <= 0.04)
            })
        }
        "cloud" => Box::new(|x, y| {
            ellipse(x, y, (0.275, 0.575, 0.275, 0.275))
                || ellipse(x, y, (0.725, 0.575, 0.275, 0.275))
                || ellipse(x, y, (0.5, 0.4, 0.32, 0.32))
                || rounded(x, y, (0.1, 0.5, 0.8, 0.35, 0.15))
        }),
        "teardrop" => {
            let mut p = vec![(0.5, 0.0)];
            cubic(&mut p, (0.62, 0.2), (0.94, 0.38), (0.94, 0.62));
            p.extend((1..=16).map(|i| {
                let a = f64::from(i) / 16.0 * PI;
                (0.5 + a.cos() * 0.44, 0.62 + a.sin() * 0.44)
            }));
            cubic(&mut p, (0.06, 0.38), (0.38, 0.2), (0.5, 0.0));
            Box::new(move |x, y| in_polygon(&p, x, y))
        }
        "diamond" => {
            let p = vec![(0.5, 0.02), (0.98, 0.5), (0.5, 0.98), (0.02, 0.5)];
            Box::new(move |x, y| {
                in_polygon(&p, x, y)
                    || (0..p.len()).any(|i| segment_distance(p[i], p[(i + 1) % p.len()], x, y) <= 0.035)
            })
        }
        "shield" => {
            let mut p = vec![(0.5, 0.02)];
            cubic(&mut p, (0.73, 0.02), (0.92, 0.08), (0.95, 0.22));
            cubic(&mut p, (0.97, 0.5), (0.83, 0.78), (0.5, 0.98));
            cubic(&mut p, (0.17, 0.78), (0.03, 0.5), (0.05, 0.22));
            cubic(&mut p, (0.08, 0.08), (0.27, 0.02), (0.5, 0.02));
            Box::new(move |x, y| in_polygon(&p, x, y))
        }
        "arch" => {
            let mut p = vec![(0.08, 0.98), (0.08, 0.48)];
            cubic(&mut p, (0.08, 0.18), (0.28, 0.04), (0.5, 0.04));
            cubic(&mut p, (0.72, 0.04), (0.92, 0.18), (0.92, 0.48));
            p.push((0.92, 0.98));
            Box::new(move |x, y| in_polygon(&p, x, y))
        }
        "bell" => {
            let mut p = vec![(0.5, 0.04)];
            cubic(&mut p, (0.8, 0.04), (0.88, 0.28), (0.88, 0.55));
            cubic(&mut p, (0.88, 0.7), (0.94, 0.8), (0.98, 0.92));
            quad(&mut p, (0.5, 1.02), (0.02, 0.92));
            cubic(&mut p, (0.06, 0.8), (0.12, 0.7), (0.12, 0.55));
            cubic(&mut p, (0.12, 0.28), (0.2, 0.04), (0.5, 0.04));
            Box::new(move |x, y| in_polygon(&p, x, y))
        }
        "crown" => {
            let p = vec![
                (0.08, 0.88),
                (0.08, 0.3),
                (0.22, 0.12),
                (0.36, 0.3),
                (0.5, 0.06),
                (0.64, 0.3),
                (0.78, 0.12),
                (0.92, 0.3),
                (0.92, 0.88),
            ];
            Box::new(move |x, y| {
                in_polygon(&p, x, y) || (0..p.len()).any(|i| segment_distance(p[i], p[(i + 1) % p.len()], x, y) <= 0.03)
            })
        }
        "kite" => {
            let p = vec![(0.5, 0.02), (0.94, 0.34), (0.5, 0.98), (0.06, 0.34)];
            Box::new(move |x, y| {
                in_polygon(&p, x, y) || (0..p.len()).any(|i| segment_distance(p[i], p[(i + 1) % p.len()], x, y) <= 0.03)
            })
        }
        "heart" => {
            let mut p = vec![(0.5, 0.32)];
            cubic(&mut p, (0.42, 0.12), (0.2, 0.08), (0.1, 0.24));
            cubic(&mut p, (0.0, 0.4), (0.08, 0.66), (0.5, 0.96));
            cubic(&mut p, (0.92, 0.66), (1.0, 0.4), (0.9, 0.24));
            cubic(&mut p, (0.8, 0.08), (0.58, 0.12), (0.5, 0.32));
            Box::new(move |x, y| in_polygon(&p, x, y))
        }
        "star" => {
            let p: Vec<(f64, f64)> = (0..10)
                .map(|i| {
                    let a = -PI / 2.0 + f64::from(i) * PI / 5.0;
                    let rr = if i % 2 == 0 { 0.49 } else { 0.25 };
                    (0.5 + a.cos() * rr, 0.5 + a.sin() * rr)
                })
                .collect();
            Box::new(move |x, y| {
                in_polygon(&p, x, y) || (0..p.len()).any(|i| segment_distance(p[i], p[(i + 1) % p.len()], x, y) <= 0.03)
            })
        }
        // blob
        _ => Box::new(|x, y| {
            let (dx, dy) = (x - 0.5, y - 0.5);
            (dx * dx + dy * dy).sqrt() <= 0.46 + 0.035 * (dy.atan2(dx) * 3.0 + 0.6).sin()
        }),
    }
}

const CURVE_STEPS: u32 = 16;

fn quad(p: &mut Vec<(f64, f64)>, c: (f64, f64), to: (f64, f64)) {
    let from = *p.last().expect("a curve starts from a point");
    p.extend((1..=CURVE_STEPS).map(|i| {
        let t = f64::from(i) / f64::from(CURVE_STEPS);
        let m = 1.0 - t;
        (m * m * from.0 + 2.0 * m * t * c.0 + t * t * to.0, m * m * from.1 + 2.0 * m * t * c.1 + t * t * to.1)
    }));
}

fn cubic(p: &mut Vec<(f64, f64)>, c1: (f64, f64), c2: (f64, f64), to: (f64, f64)) {
    let from = *p.last().expect("a curve starts from a point");
    p.extend((1..=CURVE_STEPS).map(|i| {
        let t = f64::from(i) / f64::from(CURVE_STEPS);
        let m = 1.0 - t;
        let at =
            |a: f64, b: f64, c: f64, d: f64| m * m * m * a + 3.0 * m * m * t * b + 3.0 * m * t * t * c + t * t * t * d;
        (at(from.0, c1.0, c2.0, to.0), at(from.1, c1.1, c2.1, to.1))
    }));
}

fn in_polygon(p: &[(f64, f64)], x: f64, y: f64) -> bool {
    let mut inside = false;
    for (i, &(xi, yi)) in p.iter().enumerate() {
        let (xj, yj) = p[(i + p.len() - 1) % p.len()];
        if (yi > y) != (yj > y) && x < (xj - xi) * (y - yi) / (yj - yi) + xi {
            inside = !inside;
        }
    }
    inside
}

fn segment_distance(a: (f64, f64), b: (f64, f64), x: f64, y: f64) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((x - a.0) * dx + (y - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    (x - a.0 - t * dx).hypot(y - a.1 - t * dy)
}

/// A dot's color: the grey ink over the ground, then the bot's color where the light falls.
fn dot_style(color: &str, grey: f64, tint: f64) -> Style {
    let t = theme();
    if !t.color {
        return t.text;
    }
    let mix = |a: u32, b: u32, k: f64| f64::from(a & 0xFF) + (f64::from(b & 0xFF) - f64::from(a & 0xFF)) * k;
    let own = bot_hex(color);
    let channel = |shift: u32| {
        let base = mix(t.ground >> shift, t.ink >> shift, grey);
        u32::from(to_channel(base + (f64::from((own >> shift) & 0xFF) - base) * tint)) << shift
    };
    Style::default().fg(rgb(channel(16) | channel(8) | channel(0)))
}

#[expect(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "float to integer, which std can't check: clamped to 0…255 first"
)]
fn to_channel(v: f64) -> u8 {
    v.round().clamp(0.0, 255.0) as u8
}

/// The braille dot numbering: 1-2-3-7 down the left column, 4-5-6-8 down the right.
const BIT: [[u32; 2]; 4] = [[0x01, 0x08], [0x02, 0x10], [0x04, 0x20], [0x40, 0x80]];

/// `shape` in braille, `rows` lines of `2 × rows` cells (a `4·rows` square grid of dots).
pub(super) fn braille(shape: &str, color: &str, mood: Mood, t: f64, rows: u8) -> Vec<Line<'static>> {
    let cols = usize::from(rows) * 2;
    let rows_n = usize::from(rows);
    let mut bits = vec![0u32; rows_n * cols];
    let mut sums = vec![(0.0, 0.0, 0u32); rows_n * cols];
    for d in inks(shape, rows * 4, &Pose::at(mood, t)) {
        let (row, col) = (usize::from(d.row), usize::from(d.col));
        let cell = row / 4 * cols + col / 2;
        bits[cell] |= BIT[row % 4][col % 2];
        let s = &mut sums[cell];
        *s = (s.0 + d.grey, s.1 + d.tint, s.2 + 1);
    }
    (0..rows_n)
        .map(|r| {
            Line::from(
                (0..cols)
                    .map(|c| {
                        let i = r * cols + c;
                        let (ink, tint, n) = sums[i];
                        if n == 0 {
                            return Span::raw(" ");
                        }
                        let glyph = char::from_u32(0x2800 + bits[i]).expect("braille is valid");
                        Span::styled(glyph.to_string(), dot_style(color, ink / f64::from(n), tint / f64::from(n)))
                    })
                    .collect::<Vec<_>>(),
            )
        })
        .collect()
}

/// `shape` as large as the apps draw it: their 9 × 9 grid, a `●` per dot (a gap between), 17 cells by 9 lines.
pub(super) fn large(shape: &str, color: &str, mood: Mood) -> Vec<Line<'static>> {
    let dots = inks(shape, 9, &Pose::at(mood, 0.0));
    (0..9u8)
        .map(|row| {
            let mut spans = Vec::new();
            for col in 0..9u8 {
                if col > 0 {
                    spans.push(Span::raw(" "));
                }
                spans.push(dots.iter().find(|d| d.row == row && d.col == col).map_or_else(
                    || Span::raw(" "),
                    |d| Span::styled("●", dot_style(color, d.grey, d.tint).add_modifier(Modifier::BOLD)),
                ));
            }
            Line::from(spans)
        })
        .collect()
}

/// Seconds of animation, from the redraw ticks (10 a second).
fn seconds(app: &App) -> f64 {
    // The working pose loops well within an hour; keeping `t` small keeps it exact.
    f64::from(u32::try_from(app.frame % 36_000).expect("under 36,000")) / 10.0
}

/// A bot's face on one line, 2 cells: its character (4 × 4 dots), or a group's first two members' initials.
pub(super) fn avatar(app: &App, b: &Bot) -> Line<'static> {
    if b.group {
        let mut v: Vec<Span<'static>> = b.members.iter().take(2).map(|m| person(app, m)).collect();
        v.resize(2, Span::raw(" "));
        return Line::from(v);
    }
    braille(&b.shape, &b.color, mood(b), seconds(app), 1).remove(0)
}

/// A bot's face on two lines, 4 cells (8 × 8 dots), as the roster shows it: a group clusters its members like the
/// apps' `GroupAvatar` (two diagonally, three in a triangle, four in a grid, past four the last counts the rest); the
/// lead wears its star in the bottom-right corner, like the apps' badge.
pub(super) fn avatar_large(app: &App, b: &Bot) -> [Line<'static>; 2] {
    let t = theme();
    let mut lines = if b.group {
        let members: Vec<&Bot> = b.members.iter().filter_map(|m| app.bots.get(m)).collect();
        let face = |m: &Bot| braille(&m.shape, &m.color, mood(m), seconds(app), 1).remove(0).spans;
        let blank = || vec![Span::raw("  ")];
        let (top, bottom) = match members.as_slice() {
            [] => (vec![Span::raw("    ")], vec![Span::raw("    ")]),
            [one] => return braille2(app, one),
            [a, b] => ([blank(), face(b)].concat(), [face(a), blank()].concat()),
            [a, b, c] => ([vec![Span::raw(" ")], face(a), vec![Span::raw(" ")]].concat(), [face(b), face(c)].concat()),
            [a, b, c, d] => ([face(a), face(b)].concat(), [face(c), face(d)].concat()),
            [a, b, c, ..] => {
                let more = Span::styled(format!("+{}", (members.len() - 3).min(9)), t.secondary);
                ([face(a), face(b)].concat(), [face(c), vec![more]].concat())
            }
        };
        [Line::from(top), Line::from(bottom)]
    } else {
        braille2(app, b)
    };
    if b.lead {
        let star = match t.amber.fg {
            Some(badge) if t.color => Style::default().fg(Color::White).bg(badge),
            _ => t.amber,
        };
        let bottom = &mut lines[1].spans;
        bottom.truncate(3);
        bottom.push(Span::styled("★", star));
    }
    lines
}

fn braille2(app: &App, b: &Bot) -> [Line<'static>; 2] {
    let mut v = braille(&b.shape, &b.color, mood(b), seconds(app), 2);
    let second = v.pop().expect("two lines");
    [v.pop().expect("two lines"), second]
}

/// One cell for a bot id (its initial on its color) or `"user"` (Y), as in a group's avatar stack.
pub(super) fn person(app: &App, id: &str) -> Span<'static> {
    let t = theme();
    if id == "user" {
        return Span::styled("Y", t.text.patch(t.btn).add_modifier(Modifier::BOLD));
    }
    let Some(b) = app.bots.get(id) else { return Span::styled("?", t.dim) };
    let initial: String = b.name.chars().next().map_or_else(|| "?".into(), |c| c.to_uppercase().collect());
    let style = if t.color {
        Style::default().fg(t.on_color).bg(bot_color(&b.color)).add_modifier(Modifier::BOLD)
    } else {
        t.bold
    };
    Span::styled(initial, style)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(shape: &str, cells: u8) -> String {
        picture_at(shape, cells, &Pose::at(Mood::Idle, 0.0))
    }

    fn picture_at(shape: &str, cells: u8, pose: &Pose) -> String {
        let dots = inks(shape, cells, pose);
        (0..cells)
            .map(|r| {
                (0..cells).map(|c| if dots.iter().any(|d| d.row == r && d.col == c) { '●' } else { '·' }).collect()
            })
            .collect::<Vec<String>>()
            .join("\n")
    }

    #[test]
    fn the_apps_nine_by_nine_grid_with_its_hollow_eyes() {
        // The apps' default character, center-sampled as iOS `DottedBody.grid` and the desktop's `grid` do.
        assert_eq!(
            picture("blob", 9),
            "···●●●···\n··●●●●●··\n·●●●●●●●·\n·●●·●●·●·\n·●●·●●·●●\n●●●●●●●●●\n·●●●●●●●·\n·●●●●●●··\n·········"
        );
    }

    #[test]
    fn the_roster_draws_eight_by_eight_dots_in_four_braille_cells() {
        assert_eq!(
            picture("tablet", 8),
            "··●●●●··\n·●●●●●●·\n·●●●●●●·\n·●·●●·●·\n·●·●●·●·\n·●●●●●●·\n·●●●●●●·\n··●●●●··"
        );
        let text = |l: &Line<'_>| l.spans.iter().map(|s| s.content.to_string()).collect::<String>();
        let lines = braille("tablet", "blue", Mood::Idle, 0.0, 2);
        assert_eq!(lines.iter().map(text).collect::<Vec<_>>(), ["⢰⢿⡿⡆", "⠸⣾⣷⠇"]);
    }

    #[test]
    fn a_coarse_grid_keeps_a_narrow_top_and_skips_eyes_with_no_face_around_them() {
        assert_eq!(picture("wedge", 4), "·●●·\n·●●·\n●●●●\n●●●●");
        assert_eq!(picture("tablet", 4), "·●●·\n●··●\n●●●●\n·●●·");
    }

    fn text(line: &Line<'_>) -> String {
        line.spans.iter().map(|s| s.content.to_string()).collect()
    }

    fn app_with(bots: &[serde_json::Value]) -> App {
        let mut app = super::super::super::app::test_app();
        for v in bots {
            let b = Bot::parse(v).expect("valid bot");
            app.bots.insert(b.id.clone(), b);
        }
        app
    }

    #[test]
    fn a_working_face_glances_whole_cells_and_blinks() {
        let pose = Pose { yaw: 0.0, glance: 1, blinking: false, ripple: None };
        assert_eq!(
            picture_at("tablet", 8, &pose).lines().nth(3),
            Some("·●●·●●··"),
            "both eyes one cell right: columns 3 and 6, not 2 and 5"
        );
        let blink = Pose { yaw: 0.0, glance: 0, blinking: true, ripple: None };
        assert_eq!(picture_at("tablet", 8, &blink).lines().nth(3), Some("·●●●●●●·"), "the upper row closes");
    }

    #[tokio::test]
    async fn the_lead_wears_its_star_in_the_roster_avatars_corner() {
        use serde_json::json;
        let app = app_with(&[json!({"id": "l", "name": "Lead", "lead": true, "avatarShape": "blob"})]);
        let [top, bottom] = avatar_large(&app, &app.bots["l"]);
        assert_eq!((top.width(), bottom.width()), (4, 4));
        assert!(text(&bottom).ends_with('★'));
    }

    #[tokio::test]
    async fn a_group_clusters_its_members_like_the_apps() {
        use serde_json::json;
        let ids = ["a", "b", "c", "d", "e"];
        let mut bots: Vec<_> = ids.iter().map(|id| json!({"id": id, "name": id, "avatarShape": "squircle"})).collect();
        let group = |n: usize| json!({"id": "g", "kind": "group", "name": "G", "members": ids[..n]});
        let face = text(&braille("squircle", "blue", Mood::Idle, 0.0, 1)[0]);
        for (n, top, bottom) in [
            (2, format!("  {face}"), format!("{face}  ")),
            (3, format!(" {face} "), format!("{face}{face}")),
            (4, format!("{face}{face}"), format!("{face}{face}")),
            (5, format!("{face}{face}"), format!("{face}+2")),
        ] {
            bots.push(group(n));
            let app = app_with(&bots);
            bots.pop();
            let lines = avatar_large(&app, &app.bots["g"]);
            assert_eq!([text(&lines[0]), text(&lines[1])], [top, bottom], "{n} members");
        }
    }

    #[test]
    fn every_catalog_shape_has_a_face_around_its_hollow_eyes() {
        for shape in crate::store::AVATAR_SHAPES {
            let dots = inks(shape, 9, &Pose::at(Mood::Idle, 0.0));
            assert!(dots.len() >= 20, "{shape}: enough dots to read as a character");
            for row in [3, 4] {
                assert!(
                    dots.iter().any(|d| d.row == row && ![3, 6].contains(&d.col)),
                    "{shape}: face beside the eyes on row {row}"
                );
                assert!(
                    !dots.iter().any(|d| d.row == row && [3, 6].contains(&d.col)),
                    "{shape}: hollow eyes on row {row}"
                );
            }
            assert!(!inks(shape, 4, &Pose::at(Mood::Idle, 0.0)).is_empty(), "{shape}: terminal braille coverage");
        }
    }

    #[test]
    fn every_catalog_shape_covers_its_eye_cells_before_they_are_hollowed() {
        for cells in [9, 7] {
            let (rows, cols) = eyes(cells);
            for shape in crate::store::AVATAR_SHAPES {
                let covered = coverage(shape, cells);
                let at = |row: u8, col: u8| covered[usize::from(row) * usize::from(cells) + usize::from(col)];
                for &row in rows {
                    for &col in cols {
                        assert!(at(row, col), "{shape} {cells}x{cells}: no face behind the eye at {row},{col}");
                    }
                }
            }
        }
    }

    #[test]
    fn every_catalog_shape_has_a_distinct_mask() {
        for cells in [9, 7] {
            let masks: Vec<Vec<bool>> =
                crate::store::AVATAR_SHAPES.iter().map(|shape| coverage(shape, cells)).collect();
            for (i, shape) in crate::store::AVATAR_SHAPES.iter().enumerate() {
                assert!(
                    !masks.iter().skip(i + 1).any(|other| *other == masks[i]),
                    "{shape} {cells}x{cells}: same mask as a later shape"
                );
            }
        }
    }

    #[test]
    fn a_dot_is_grey_ink_until_the_light_brings_out_the_bots_color() {
        let t = theme();
        if !t.color {
            return;
        }
        assert_eq!(dot_style("blue", 1.0, 0.0).fg, Some(rgb(t.ink)), "full ink, no light");
        assert_eq!(dot_style("blue", 0.5, 1.0).fg, Some(rgb(bot_hex("blue"))), "fully lit");
    }
}
