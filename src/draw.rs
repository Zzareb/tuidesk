//! Drawing: wallpapers, glass surfaces, shadows, pills, the clock widget
//! and window chrome. Everything here reads colours from the active theme.

use std::cell::RefCell;

use chrono::{Local, Timelike};
use ratatui::{
    buffer::{Buffer, Cell},
    layout::{Position, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, BorderType, Widget},
};

use crate::{
    term::{Win, inner_of},
    theme::{Rgb, c, lerp, th, tint, wallpaper},
};

// ------------------------------------------------------------- helpers ----

/// Write a string at (x, y), clipped to the buffer.
pub fn put(buf: &mut Buffer, x: u16, y: u16, s: &str, st: Style) {
    let area = buf.area;
    if y < area.bottom() && x < area.right() && y >= area.top() {
        buf.set_stringn(x, y, s, (area.right() - x) as usize, st);
    }
}

pub fn width(s: &str) -> u16 {
    s.chars().count() as u16
}

/// Cut to `max` characters, ending in "…" if shortened.
pub fn ellipsize(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut t: String = s.chars().take(max.saturating_sub(1)).collect();
        t.push('…');
        t
    }
}

/// A rounded "pill". Nerd Fonts give true round caps; plain fonts get half blocks.
pub fn pill(buf: &mut Buffer, x: u16, y: u16, text: &str, fg: Rgb, bg: Rgb, bold: bool) -> Rect {
    let n = width(text);
    let (l, r) = if crate::theme::round_caps() {
        ("\u{e0b6}", "\u{e0b4}")
    } else {
        ("▐", "▌")
    };
    for (dx, sym) in [(0, l), (n + 1, r)] {
        if let Some(cell) = buf.cell_mut(Position::new(x + dx, y)) {
            cell.set_symbol(sym).set_fg(c(bg));
        }
    }
    let mut st = Style::new().fg(c(fg)).bg(c(bg));
    if bold {
        st = st.add_modifier(Modifier::BOLD);
    }
    put(buf, x + 1, y, text, st);
    Rect::new(x, y, n + 2, 1)
}

pub fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t.clamp(0.0, 1.0)).powi(3)
}

// --------------------------------------------------------------- glass ----

fn rgb_of(col: Color) -> Option<Rgb> {
    match col {
        Color::Rgb(r, g, b) => Some((r, g, b)),
        _ => None,
    }
}

/// The colour a cell shows overall (half blocks show two).
fn seen(cell: &Cell) -> Rgb {
    let bg = rgb_of(cell.bg).unwrap_or(th().base);
    match (cell.symbol(), rgb_of(cell.fg)) {
        ("▀" | "▄" | "▐" | "▌" | "\u{e0b6}" | "\u{e0b4}", Some(fg)) => lerp(fg, bg, 0.5),
        _ => bg,
    }
}

/// Frosted glass: a blurred, tinted copy of what is under `r` (row-major).
pub fn frost(buf: &Buffer, r: Rect, tint_col: Rgb, alpha: f32) -> Vec<Rgb> {
    let area = buf.area;
    let mut out = Vec::with_capacity(r.area() as usize);
    for y in r.top()..r.bottom() {
        for x in r.left()..r.right() {
            let (mut acc, mut n) = ([0f32; 3], 0f32);
            for dy in -1i32..=1 {
                for dx in -3i32..=3 {
                    let (sx, sy) = (x as i32 + dx, y as i32 + dy);
                    if sx < area.left() as i32
                        || sy < area.top() as i32
                        || sx >= area.right() as i32
                        || sy >= area.bottom() as i32
                    {
                        continue;
                    }
                    if let Some(cell) = buf.cell(Position::new(sx as u16, sy as u16)) {
                        let s = seen(cell);
                        acc[0] += s.0 as f32;
                        acc[1] += s.1 as f32;
                        acc[2] += s.2 as f32;
                        n += 1.0;
                    }
                }
            }
            let n = n.max(1.0);
            let avg = ((acc[0] / n) as u8, (acc[1] / n) as u8, (acc[2] / n) as u8);
            out.push(lerp(avg, tint_col, alpha));
        }
    }
    out
}

pub fn paint_glass(buf: &mut Buffer, r: Rect, glass: &[Rgb]) {
    for (i, col) in glass.iter().enumerate() {
        let p = Position::new(r.x + (i as u16 % r.width), r.y + (i as u16 / r.width));
        if let Some(cell) = buf.cell_mut(p) {
            cell.reset();
            cell.set_bg(c(*col));
        }
    }
}

/// A glass card with a rounded border; returns the glass colours.
pub fn card(buf: &mut Buffer, r: Rect, clip: Rect, alpha: f32, border: Rgb) -> Vec<Rgb> {
    shadow(buf, r, clip);
    let g = frost(buf, r, th().base, alpha);
    paint_glass(buf, r, &g);
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(c(border)))
        .render(r, buf);
    g
}

/// Soft drop shadow below and to the right of `r`.
pub fn shadow(buf: &mut Buffer, r: Rect, clip: Rect) {
    let t = th();
    let (col, deep, soft) = if t.light {
        (t.overlay1, 0.35, 0.18)
    } else {
        ((0, 0, 0), 0.45, 0.22)
    };
    let s = Rect::new(r.x + 2, r.y + 1, r.width, r.height).intersection(clip);
    for y in s.top()..s.bottom() {
        for x in s.left()..s.right() {
            let p = Position::new(x, y);
            if r.contains(p) {
                continue;
            }
            let edge = x + 1 >= s.right() || y + 1 >= s.bottom();
            let k = if edge { soft } else { deep };
            if let Some(cell) = buf.cell_mut(p) {
                let (fg, bg) = (cell.fg, cell.bg);
                cell.set_fg(tint(fg, col, k)).set_bg(tint(bg, col, k));
            }
        }
    }
}

/// Faint coloured halo around `r`.
pub fn glow(buf: &mut Buffer, r: Rect, clip: Rect, col: Rgb, strength: f32) {
    let outer = Rect::new(
        r.x.saturating_sub(4),
        r.y.saturating_sub(2),
        r.width + 8,
        r.height + 4,
    )
    .intersection(clip);
    for y in outer.top()..outer.bottom() {
        for x in outer.left()..outer.right() {
            let p = Position::new(x, y);
            if r.contains(p) {
                continue;
            }
            let dx = if x < r.x {
                r.x - x
            } else if x >= r.right() {
                x - r.right() + 1
            } else {
                0
            };
            let dy = if y < r.y {
                r.y - y
            } else if y >= r.bottom() {
                y - r.bottom() + 1
            } else {
                0
            };
            let dist = ((dx as f32 / 2.0).powi(2) + (dy as f32).powi(2)).sqrt();
            let k = strength * (-dist * 0.9).exp();
            if let Some(cell) = buf.cell_mut(p) {
                let (fg, bg) = (cell.fg, cell.bg);
                cell.set_fg(tint(fg, col, k)).set_bg(tint(bg, col, k));
            }
        }
    }
}

// ----------------------------------------------------------- wallpaper ----

/// Fill `area` with half-block pixels (two per cell) from `px(x, y)`,
/// where y counts half rows.
fn pixels(buf: &mut Buffer, area: Rect, px: impl Fn(f32, f32) -> Rgb) {
    for row in 0..area.height {
        for col in 0..area.width {
            if let Some(cell) = buf.cell_mut(Position::new(area.x + col, area.y + row)) {
                let top = px(col as f32, row as f32 * 2.0);
                let bot = px(col as f32, row as f32 * 2.0 + 1.0);
                cell.reset();
                cell.set_symbol("▀").set_fg(c(top)).set_bg(c(bot));
            }
        }
    }
}

fn stars(buf: &mut Buffer, area: Rect, until_row: u16) {
    let t = th();
    if t.light {
        return;
    }
    for row in 0..until_row.min(area.height) {
        for col in 0..area.width {
            let hash =
                (col as u32).wrapping_mul(73_856_093) ^ (row as u32).wrapping_mul(19_349_663);
            if !hash.is_multiple_of(89) {
                continue;
            }
            if let Some(cell) = buf.cell_mut(Position::new(area.x + col, area.y + row)) {
                let under = seen(cell);
                let bright = if hash.is_multiple_of(7) { 0.7 } else { 0.4 };
                cell.set_symbol(if hash.is_multiple_of(7) { "✶" } else { "·" })
                    .set_fg(c(lerp(under, t.text, bright)))
                    .set_bg(c(under));
            }
        }
    }
}

pub fn draw_wallpaper(buf: &mut Buffer, area: Rect) {
    if area.width == 0 || area.height == 0 {
        return;
    }
    match wallpaper() {
        0 => sunset(buf, area),
        1 => aurora(buf, area),
        _ => mist(buf, area),
    }
}

/// Toned-down synthwave: soft sky, a striped sun and a perspective grid.
fn sunset(buf: &mut Buffer, d: Rect) {
    let t = th();
    let (w, h) = (d.width as f32, d.height as f32);
    let horizon = ((h * 0.62).round() as u16).max(1);
    let hp = horizon as f32 * 2.0;
    let total = h * 2.0;
    let gp = (total - hp).max(1.0);
    let (sx, sy) = (w * 0.66, hp * 0.6);
    let radius = (hp * 0.42).min(w * 0.15).max(3.0);
    let horizon_col = lerp(t.base, t.mauve, if t.light { 0.25 } else { 0.28 });

    let sky = |py: f32| lerp(t.crust, horizon_col, (py / hp).powf(1.6));
    let ground_base = |yrel: f32| lerp(lerp(t.mantle, t.mauve, 0.08), t.crust, yrel);

    pixels(buf, d, |x, py| {
        if py < hp {
            let (dx, dy) = (x + 0.5 - sx, py + 0.5 - sy);
            let dist = (dx * dx + dy * dy).sqrt();
            let k = ((py - (sy - radius)) / (2.0 * radius)).clamp(0.0, 1.0);
            if dist <= radius {
                let cut = k > 0.5 && {
                    let n = (py - sy).max(0.0) as i32;
                    n.rem_euclid(5) < (((k - 0.5) * 6.0) as i32).min(3)
                };
                if !cut {
                    let col = if k < 0.5 {
                        lerp(t.yellow, t.peach, k * 2.0)
                    } else {
                        lerp(t.peach, t.pink, (k - 0.5) * 2.0)
                    };
                    return lerp(sky(py), col, 0.82);
                }
            }
            let g = (-(dist - radius).max(0.0) / (radius * 0.9)).exp() * 0.22;
            return lerp(sky(py), t.pink, g);
        }
        // ground
        let yrel = (py - hp + 1.0) / gp;
        let base = lerp(ground_base(yrel), t.mauve, 0.25 * (-(py - hp) / 3.0).exp());
        if py < hp + 1.0 {
            return lerp(horizon_col, t.pink, 0.45);
        }
        let line = lerp(t.surface1, t.mauve, 0.35 + yrel * 0.35);
        let dyp = py - hp + 1.0;
        const K: f32 = 2.4;
        let z = |py: f32| K * gp / (py - hp + 1.0);
        if z(py).floor() != z(py + 1.0).floor() {
            let alpha = ((dyp * dyp / (K * gp) - 1.4) / 3.0).clamp(0.0, 1.0) * 0.75;
            return lerp(base, line, alpha);
        }
        let cell_w = w * 0.17;
        let wx = |x: f32, py: f32| (x - sx) / (((py - hp + 1.0) / gp) * cell_w);
        let cs = [
            wx(x, py).floor(),
            wx(x + 1.0, py).floor(),
            wx(x, py + 1.0).floor(),
            wx(x + 1.0, py + 1.0).floor(),
        ];
        if cs.iter().any(|&v| v != cs[0]) {
            let alpha = ((yrel * cell_w - 3.5) / 7.0).clamp(0.0, 1.0) * 0.6;
            return lerp(base, line, alpha);
        }
        base
    });
    stars(buf, d, horizon * 2 / 3);
}

/// Slow ribbons of colour over a dark gradient.
fn aurora(buf: &mut Buffer, d: Rect) {
    let t = th();
    let total = d.height as f32 * 2.0;
    let bands = [
        (t.teal, 0.30, 0.07, 0.045, 0.0, 0.065),
        (t.mauve, 0.42, 0.09, 0.030, 1.7, 0.085),
        (t.blue, 0.56, 0.05, 0.060, 3.1, 0.055),
    ];
    let strength = if t.light { 0.35 } else { 0.42 };
    pixels(buf, d, |x, py| {
        let y = py / total;
        let mut col = lerp(t.crust, t.base, y.powf(0.8));
        for (band, centre, amp, freq, phase, width) in bands {
            let mid =
                centre + amp * (x * freq + phase).sin() + 0.02 * (x * freq * 3.1 + phase).sin();
            // ribbons fade out below their centre line and shimmer along x
            let d = (y - mid) / width;
            let k = (-d * d).exp() * if d > 0.0 { (-d).exp() } else { 1.0 };
            let shimmer = 0.75 + 0.25 * (x * 0.21 + phase * 2.0).sin();
            col = lerp(col, band, k * shimmer * strength);
        }
        col
    });
    stars(buf, d, d.height / 2);
}

/// Minimal: a soft diagonal gradient with a gentle light.
fn mist(buf: &mut Buffer, d: Rect) {
    let t = th();
    let (w, h2) = (d.width as f32, d.height as f32 * 2.0);
    pixels(buf, d, |x, py| {
        let diag = ((x / w) * 0.6 + (py / h2) * 0.4).clamp(0.0, 1.0);
        let mut col = lerp(t.crust, lerp(t.base, t.mauve, 0.14), diag);
        let (dx, dy) = ((x - w * 0.78) / w, (py - h2 * 0.2) / h2);
        let light = (-(dx * dx + dy * dy) * 9.0).exp();
        col = lerp(col, t.lavender, light * 0.16);
        col
    });
}

// -------------------------------------------------------------- widget ----

/// Thin, rounded digits drawn with box-drawing lines, 5 wide and 3 tall.
const DIGITS: [[&str; 3]; 10] = [
    ["╭───╮", "│   │", "╰───╯"],
    ["╶─╮  ", "  │  ", "╶─┴─╴"],
    ["╶───╮", "╭───╯", "╰───╴"],
    ["╶───╮", " ───┤", "╶───╯"],
    ["╷   ╷", "╰───┤", "    ╵"],
    ["╭───╴", "╰───╮", "╶───╯"],
    ["╭───╴", "├───╮", "╰───╯"],
    ["╶───╮", "    │", "    ╵"],
    ["╭───╮", "├───┤", "╰───╯"],
    ["╭───╮", "╰───┤", "╶───╯"],
];

pub const BIG_TIME_W: u16 = 5 + 1 + 5 + 3 + 5 + 1 + 5;

/// Big "HH:MM"; the colon dims on odd seconds.
#[allow(clippy::too_many_arguments)]
pub fn big_time(
    buf: &mut Buffer,
    x: u16,
    y: u16,
    hh: u32,
    mm: u32,
    colon_on: bool,
    fg: Rgb,
    dim: Rgb,
) {
    let st = Style::new().fg(c(fg)).add_modifier(Modifier::BOLD);
    let digit = |buf: &mut Buffer, x: u16, d: u32| {
        for (row, line) in DIGITS[d as usize].iter().enumerate() {
            put(buf, x, y + row as u16, line, st);
        }
    };
    digit(buf, x, hh / 10);
    digit(buf, x + 6, hh % 10);
    put(
        buf,
        x + 12,
        y + 1,
        "•",
        Style::new().fg(c(if colon_on { fg } else { dim })),
    );
    digit(buf, x + 14, mm / 10);
    digit(buf, x + 20, mm % 10);
}

struct SysInfo {
    second: u32,
    line: String,
}

thread_local! {
    static SYS: RefCell<SysInfo> = const { RefCell::new(SysInfo { second: 99, line: String::new() }) };
}

/// "load 0.12 · mem 23% · up 3h 12m", refreshed once a second.
pub fn sysinfo() -> String {
    let now = Local::now().second();
    SYS.with(|s| {
        let mut s = s.borrow_mut();
        if s.second != now {
            s.second = now;
            let mut parts = Vec::new();
            if let Ok(l) = std::fs::read_to_string("/proc/loadavg")
                && let Some(v) = l.split_whitespace().next()
            {
                parts.push(format!("load {v}"));
            }
            if let Ok(m) = std::fs::read_to_string("/proc/meminfo") {
                let get = |k: &str| {
                    m.lines()
                        .find(|l| l.starts_with(k))
                        .and_then(|l| l.split_whitespace().nth(1))
                        .and_then(|v| v.parse::<f64>().ok())
                };
                if let (Some(total), Some(avail)) = (get("MemTotal:"), get("MemAvailable:")) {
                    parts.push(format!("mem {:.0}%", 100.0 * (1.0 - avail / total)));
                }
            }
            if let Ok(u) = std::fs::read_to_string("/proc/uptime")
                && let Some(secs) = u
                    .split_whitespace()
                    .next()
                    .and_then(|v| v.parse::<f64>().ok())
            {
                let m = (secs / 60.0) as u64;
                parts.push(if m >= 60 {
                    format!("up {}h {}m", m / 60, m % 60)
                } else {
                    format!("up {m}m")
                });
            }
            s.line = parts.join(" · ");
        }
        s.line.clone()
    })
}

pub const WIDGET_W: u16 = 34;
pub const WIDGET_H: u16 = 7;

/// Clock + date + system line on a glass card.
pub fn clock_widget(buf: &mut Buffer, r: Rect, clip: Rect) {
    let t = th();
    card(buf, r, clip, 0.6, t.surface1);
    let now = Local::now();
    big_time(
        buf,
        r.x + (r.width - BIG_TIME_W) / 2,
        r.y + 1,
        now.hour(),
        now.minute(),
        now.second().is_multiple_of(2),
        t.lavender,
        t.surface2,
    );
    let date = now.format("%A, %d %B").to_string();
    put(
        buf,
        r.x + (r.width.saturating_sub(width(&date))) / 2,
        r.y + 4,
        &date,
        Style::new().fg(c(t.subtext0)),
    );
    let info = ellipsize(&sysinfo(), r.width as usize - 4);
    put(
        buf,
        r.x + (r.width.saturating_sub(width(&info))) / 2,
        r.y + 5,
        &info,
        Style::new().fg(c(t.overlay1)),
    );
}

// ------------------------------------------------------------- windows ----

pub const OPEN_MS: f32 = 170.0;

/// Which title-bar button the pointer is over: 0 minimise, 1 maximise, 2 close.
pub fn title_button(r: Rect, p: Position) -> Option<usize> {
    if p.y != r.y {
        return None;
    }
    let right = r.right();
    (0..3).find(|&i| {
        let start = right.saturating_sub(10 - 3 * i as u16);
        (start..start + 3).contains(&p.x)
    })
}

/// Rounded border with a centred title and the three title-bar dots;
/// `first` is the symbol the first dot shows when hovered.
pub fn frame(
    buf: &mut Buffer,
    r: Rect,
    label: &str,
    focused: bool,
    hover: Option<Position>,
    first: &str,
) {
    let t = th();
    let hovered = hover.and_then(|p| title_button(r, p));
    let dot = |i: usize, col: Rgb, sym: &str| {
        let col = if focused || hovered.is_some() {
            col
        } else {
            t.surface2
        };
        if hovered == Some(i) {
            Span::styled(
                format!(" {sym} "),
                Style::new().fg(c(col)).add_modifier(Modifier::BOLD),
            )
        } else {
            Span::styled(" ● ", Style::new().fg(c(col)))
        }
    };
    let buttons = Line::from(vec![
        dot(0, t.yellow, first),
        dot(1, t.green, "⊕"),
        dot(2, t.red, "⊗"),
    ])
    .right_aligned();
    let label = ellipsize(label, r.width.saturating_sub(16) as usize);
    let title = Line::from(Span::styled(
        format!(" {label} "),
        if focused {
            Style::new().fg(c(t.text)).add_modifier(Modifier::BOLD)
        } else {
            Style::new().fg(c(t.overlay1))
        },
    ))
    .centered();
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(c(if focused { t.lavender } else { t.surface1 })))
        .title(title)
        .title(buttons)
        .render(r, buf);
}

/// Draw a window: floating glass on the desktop, or a solid pane when
/// `tiled` (focused panes on base, the rest a shade darker).
pub fn draw_window(
    buf: &mut Buffer,
    w: &Win,
    focused: bool,
    desk: Rect,
    hover: Option<Position>,
    tiled: bool,
) {
    let t = th();
    // opening animation: grow from 90% and fade in (tiled panes only fade)
    let k = ease_out(w.born.elapsed().as_secs_f32() * 1000.0 / OPEN_MS);
    let full = w.rect;
    let r = if k < 1.0 && !tiled {
        let s = 0.9 + 0.1 * k;
        let (nw, nh) = (
            ((full.width as f32) * s) as u16,
            ((full.height as f32) * s) as u16,
        );
        Rect::new(
            full.x + (full.width - nw) / 2,
            full.y + (full.height - nh) / 2,
            nw.max(4),
            nh.max(3),
        )
    } else {
        full
    };

    let glass = if tiled {
        let bg = if focused {
            t.base
        } else {
            lerp(t.base, t.mantle, 0.7)
        };
        vec![bg; r.area() as usize]
    } else {
        shadow(buf, r, desk);
        if focused && !t.light {
            glow(buf, r, desk, t.lavender, 0.05);
        }
        let alpha = if focused { 0.74 } else { 0.82 } * (0.5 + 0.5 * k);
        frost(buf, r, t.base, alpha)
    };
    paint_glass(buf, r, &glass);

    // floating: minimise, maximise, close; tiled: split, zoom, close
    let label = format!("{}  {}", w.icon(), w.title());
    frame(
        buf,
        r,
        &label,
        focused,
        hover,
        if tiled { "◫" } else { "⊖" },
    );

    let inner = inner_of(r);
    let parser = w.parser.lock().unwrap();
    let screen = parser.screen();
    for row in 0..inner.height {
        for col in 0..inner.width {
            let Some(cell) = screen.cell(row, col) else {
                continue;
            };
            if cell.is_wide_continuation() {
                continue;
            }
            let under = glass[((row + 1) * r.width + col + 1) as usize];
            if let Some(out) = buf.cell_mut(Position::new(inner.x + col, inner.y + row)) {
                let sym = cell.contents();
                out.set_symbol(if sym.is_empty() { " " } else { sym });
                out.set_style(cell_style(cell, under, k));
            }
        }
    }

    // scrolled back into the history: say how far, and how to get back
    let back = screen.scrollback();
    if back > 0 {
        let t = th();
        let note = format!(
            " ↑ {back} line{}  ·  type or Shift+PgDn to return ",
            if back == 1 { "" } else { "s" }
        );
        let short = format!(" ↑ {back} ");
        let note = if width(&note) + 2 <= inner.width {
            note
        } else {
            short
        };
        let x = inner.right().saturating_sub(width(&note) + 1);
        put(
            buf,
            x,
            inner.y,
            &note,
            Style::new()
                .fg(c(t.base))
                .bg(c(t.mauve))
                .add_modifier(Modifier::BOLD),
        );
    }
}

/// Where a snapped window would land, drawn while dragging.
pub fn snap_preview(buf: &mut Buffer, r: Rect) {
    let t = th();
    let g = frost(buf, r, t.lavender, 0.18);
    paint_glass(buf, r, &g);
    Block::bordered()
        .border_type(BorderType::Rounded)
        .border_style(Style::new().fg(c(t.lavender)))
        .render(r, buf);
}

pub fn idx_rgb(i: u8) -> Rgb {
    match i {
        0..=15 => th().ansi(i),
        16..=231 => {
            let i = i - 16;
            let v = |n: u8| if n == 0 { 0 } else { 55 + n * 40 };
            (v(i / 36), v((i / 6) % 6), v(i % 6))
        }
        _ => {
            let g = 8 + (i - 232) * 10;
            (g, g, g)
        }
    }
}

/// Relative luminance, 0 (black) to 1 (white).
fn luma((r, g, b): Rgb) -> f32 {
    let lin = |v: u8| {
        let v = v as f32 / 255.0;
        if v <= 0.04045 {
            v / 12.92
        } else {
            ((v + 0.055) / 1.055).powf(2.4)
        }
    };
    0.2126 * lin(r) + 0.7152 * lin(g) + 0.0722 * lin(b)
}

/// WCAG contrast ratio between two colours, 1 to 21.
fn contrast(a: Rgb, b: Rgb) -> f32 {
    let (x, y) = (luma(a), luma(b));
    (x.max(y) + 0.05) / (x.min(y) + 0.05)
}

/// `fg` if it reads well on `bg`, else whichever of the theme's darkest and
/// lightest text colours reads better.
fn readable(fg: Rgb, bg: Rgb, t: &crate::theme::Theme) -> Rgb {
    if contrast(fg, bg) >= 4.5 {
        return fg;
    }
    let (dark, light) = if t.light {
        (t.text, t.base)
    } else {
        (t.crust, t.text)
    };
    if contrast(dark, bg) >= contrast(light, bg) {
        dark
    } else {
        light
    }
}

/// An app background over the glass. On dark flavours a very light colour is
/// mixed in less, so highlight bars read as tinted rather than white blocks.
fn soft(glass: Rgb, col: Rgb, k: f32, t: &crate::theme::Theme) -> Rgb {
    let k = if !t.light && luma(col) > 0.35 {
        k.min(0.62)
    } else {
        k
    };
    lerp(glass, col, k)
}

/// Style for one cell of an app's screen, on glass `glass`, faded in by `k`.
fn cell_style(cell: &vt100::Cell, glass: Rgb, k: f32) -> Style {
    let t = th();
    let black = if t.light { t.surface0 } else { t.crust };
    let fg = match cell.fgcolor() {
        vt100::Color::Default => t.text,
        vt100::Color::Idx(i) => idx_rgb(i),
        vt100::Color::Rgb(r, g, b) => (r, g, b),
    };
    // app backgrounds stay slightly see-through; blue panels become a quiet tint,
    // black panels a soft shade of the theme
    let bg = match cell.bgcolor() {
        vt100::Color::Default => glass,
        vt100::Color::Idx(0 | 16) | vt100::Color::Rgb(0, 0, 0) => lerp(glass, black, 0.5),
        vt100::Color::Idx(4) => lerp(glass, t.blue, 0.16),
        vt100::Color::Idx(12) => lerp(glass, t.blue, 0.26),
        vt100::Color::Idx(i) => soft(glass, idx_rgb(i), 0.88, t),
        vt100::Color::Rgb(r, g, b) => soft(glass, (r, g, b), 0.88, t),
    };
    // reverse video is resolved here, so it swaps the themed colours
    let (fg, bg) = if cell.inverse() {
        (
            if bg == glass { t.base } else { bg },
            soft(glass, fg, 0.85, t),
        )
    } else {
        (fg, bg)
    };
    // a highlighted bar must stay readable: light text on a light bar (or dark on
    // dark) switches to the theme's darkest or lightest text
    let fg = readable(fg, bg, t);
    let fg = if k < 1.0 { lerp(bg, fg, k) } else { fg };
    let mut st = Style::new().fg(c(fg)).bg(c(bg));
    for (on, m) in [
        (cell.bold(), Modifier::BOLD),
        (cell.dim(), Modifier::DIM),
        (cell.italic(), Modifier::ITALIC),
        (cell.underline(), Modifier::UNDERLINED),
    ] {
        if on {
            st = st.add_modifier(m);
        }
    }
    st
}

#[cfg(test)]
mod contrast_tests {
    use super::*;

    #[test]
    fn light_bars_get_dark_text() {
        let t = th();
        // white text on a near-white bar turns dark
        assert!(contrast(readable(t.text, (235, 235, 240), t), (235, 235, 240)) >= 4.5);
        // dark text on a dark bar turns light
        assert!(contrast(readable((20, 20, 30), t.base, t), t.base) >= 4.5);
        // a readable pair is left alone
        assert_eq!(readable(t.text, t.base, t), t.text);
    }
}
