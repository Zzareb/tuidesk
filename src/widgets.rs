//! Widget panes for tiling mode: a clock and a system monitor. They sit in
//! the split tree like app panes, without a pty behind them.

use std::{cell::RefCell, collections::VecDeque};

use chrono::{Local, Timelike};
use ratatui::{
    buffer::Buffer,
    layout::{Position, Rect},
    style::{Modifier, Style},
};

use crate::{
    draw::{BIG_TIME_W, big_time, ellipsize, frame, put, sysinfo, width},
    term::inner_of,
    theme::{Rgb, c, icon, lerp, th},
};

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Clock,
    System,
}

impl Kind {
    pub const ALL: [Kind; 2] = [Kind::Clock, Kind::System];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Clock => "Clock",
            Kind::System => "System",
        }
    }

    pub fn icon(self) -> &'static str {
        match self {
            Kind::Clock => icon("◔", "\u{f017}"),
            Kind::System => icon("≈", "\u{f080}"),
        }
    }
}

pub struct Widget {
    pub id: usize,
    pub kind: Kind,
}

// ---------------------------------------------------------------- stats --

const HISTORY: usize = 240;

#[derive(Default)]
struct Stats {
    second: Option<u32>,
    prev: Option<(u64, u64)>, // (idle, total) jiffies
    cpu: f32,                 // 0..1
    history: VecDeque<f32>,
    mem: (f64, f64),  // used, total in KiB
    swap: (f64, f64), // used, total in KiB
    load: String,
    uptime: String,
    cores: usize,
}

thread_local! {
    static STATS: RefCell<Stats> = RefCell::new(Stats::default());
}

fn read_cpu() -> Option<(u64, u64)> {
    let text = std::fs::read_to_string("/proc/stat").ok()?;
    let line = text.lines().next()?.strip_prefix("cpu ")?;
    let v: Vec<u64> = line
        .split_whitespace()
        .filter_map(|x| x.parse().ok())
        .collect();
    let idle = v.get(3)? + v.get(4).unwrap_or(&0); // idle + iowait
    Some((idle, v.iter().take(8).sum()))
}

/// Sample once a second, whichever widget asks first.
fn with_stats<T>(f: impl FnOnce(&Stats) -> T) -> T {
    STATS.with(|s| {
        let mut s = s.borrow_mut();
        let now = Local::now().second();
        if s.second != Some(now) {
            s.second = Some(now);
            if let Some((idle, total)) = read_cpu() {
                if let Some((pi, pt)) = s.prev {
                    let dt = total.saturating_sub(pt).max(1) as f32;
                    s.cpu = 1.0 - idle.saturating_sub(pi) as f32 / dt;
                    let cpu = s.cpu;
                    s.history.push_back(cpu.clamp(0.0, 1.0));
                    if s.history.len() > HISTORY {
                        s.history.pop_front();
                    }
                }
                s.prev = Some((idle, total));
            }
            if let Ok(m) = std::fs::read_to_string("/proc/meminfo") {
                let get = |k: &str| {
                    m.lines()
                        .find(|l| l.starts_with(k))
                        .and_then(|l| l.split_whitespace().nth(1))
                        .and_then(|v| v.parse::<f64>().ok())
                };
                if let (Some(total), Some(avail)) = (get("MemTotal:"), get("MemAvailable:")) {
                    s.mem = (total - avail, total);
                }
                if let (Some(total), Some(free)) = (get("SwapTotal:"), get("SwapFree:")) {
                    s.swap = (total - free, total);
                }
            }
            if let Ok(l) = std::fs::read_to_string("/proc/loadavg") {
                s.load = l.split_whitespace().take(3).collect::<Vec<_>>().join("  ");
            }
            if let Ok(u) = std::fs::read_to_string("/proc/uptime")
                && let Some(secs) = u
                    .split_whitespace()
                    .next()
                    .and_then(|v| v.parse::<f64>().ok())
            {
                let m = (secs / 60.0) as u64;
                s.uptime = match (m / 1440, m / 60 % 24, m % 60) {
                    (0, 0, m) => format!("{m}m"),
                    (0, h, m) => format!("{h}h {m}m"),
                    (d, h, _) => format!("{d}d {h}h"),
                };
            }
            s.cores = std::thread::available_parallelism().map_or(1, |n| n.get());
        }
        f(&s)
    })
}

fn gib(kib: f64) -> String {
    let g = kib / 1024.0 / 1024.0;
    if g >= 10.0 {
        format!("{g:.0}G")
    } else if g >= 1.0 {
        format!("{g:.1}G")
    } else {
        format!("{:.0}M", kib / 1024.0)
    }
}

/// Green when low, peach in the middle, red when high.
fn level(v: f32) -> Rgb {
    let t = th();
    if v < 0.5 {
        lerp(t.green, t.yellow, v * 2.0)
    } else if v < 0.8 {
        lerp(t.yellow, t.peach, (v - 0.5) / 0.3)
    } else {
        lerp(t.peach, t.red, ((v - 0.8) / 0.2).min(1.0))
    }
}

/// "CPU  ━━━━━━━━──────   23%  4 cores": every meter's bar ends in the same
/// column, so they line up.
fn meter(buf: &mut Buffer, x: u16, y: u16, w: u16, label: &str, v: f32, note: &str) {
    let t = th();
    put(
        buf,
        x,
        y,
        label,
        Style::new().fg(c(t.subtext1)).add_modifier(Modifier::BOLD),
    );
    let v = v.clamp(0.0, 1.0);
    let pct = format!("{:>3.0}%", v * 100.0);
    // room for "100%" and a note like "12.3G / 15.7G" when the pane is wide
    let note_w = if w >= 44 { 15 } else { 0 };
    let bar_x = x + 6;
    let bar_w = w.saturating_sub(6 + 2 + 4 + note_w);
    let filled = (v * bar_w as f32).round() as u16;
    let col = level(v);
    for i in 0..bar_w {
        let (sym, fg) = if i < filled {
            ("━", col)
        } else {
            ("─", t.surface1)
        };
        put(buf, bar_x + i, y, sym, Style::new().fg(c(fg)));
    }
    put(
        buf,
        bar_x + bar_w + 2,
        y,
        &pct,
        Style::new().fg(c(col)).add_modifier(Modifier::BOLD),
    );
    if note_w > 0 {
        let note = ellipsize(note, note_w as usize - 2);
        put(
            buf,
            x + w - width(&note),
            y,
            &note,
            Style::new().fg(c(t.overlay1)),
        );
    }
}

/// CPU history as a filled area graph, newest on the right.
fn graph(buf: &mut Buffer, r: Rect, history: &VecDeque<f32>) {
    const STEPS: [&str; 9] = [" ", "▁", "▂", "▃", "▄", "▅", "▆", "▇", "█"];
    let t = th();
    let n = r.width as usize;
    let skip = history.len().saturating_sub(n);
    let pad = n.saturating_sub(history.len()) as u16;
    // a faint baseline where there is no history yet
    put(
        buf,
        r.x,
        r.bottom() - 1,
        &"─".repeat(pad as usize),
        Style::new().fg(c(t.surface0)),
    );
    for (i, &v) in history.iter().skip(skip).enumerate() {
        let x = r.x + pad + i as u16;
        let eighths = (v * r.height as f32 * 8.0).round() as u16;
        for row in 0..r.height {
            let y = r.bottom() - 1 - row;
            let e = eighths.saturating_sub(row * 8).min(8) as usize;
            // colour by the height of this row, so the graph shades upwards
            let col = level((row as f32 + 0.5) / r.height as f32);
            if e > 0 {
                put(
                    buf,
                    x,
                    y,
                    STEPS[e],
                    Style::new().fg(c(lerp(t.base, col, 0.85))),
                );
            }
        }
    }
}

// ---------------------------------------------------------------- views --

pub fn draw(buf: &mut Buffer, w: &Widget, r: Rect, focused: bool, hover: Option<Position>) {
    let t = th();
    let bg = if focused {
        t.base
    } else {
        lerp(t.base, t.mantle, 0.7)
    };
    for y in r.top()..r.bottom() {
        for x in r.left()..r.right() {
            if let Some(cell) = buf.cell_mut(Position::new(x, y)) {
                cell.set_symbol(" ").set_bg(c(bg)).set_fg(c(t.text));
            }
        }
    }
    frame(
        buf,
        r,
        &format!("{}  {}", w.kind.icon(), w.kind.name()),
        focused,
        hover,
        "◫",
    );
    let inner = inner_of(r);
    if inner.width < 8 || inner.height < 1 {
        return;
    }
    match w.kind {
        Kind::Clock => clock(buf, inner),
        Kind::System => system(buf, inner),
    }
}

/// The desktop's clock card, as a pane: thin digits, the date and a
/// system line, centred.
fn clock(buf: &mut Buffer, r: Rect) {
    let t = th();
    let now = Local::now();
    let date = ellipsize(&now.format("%A, %d %B").to_string(), r.width as usize);
    let info = ellipsize(&sysinfo(), r.width.saturating_sub(2) as usize);
    let centre = |s: &str| r.x + r.width.saturating_sub(width(s)) / 2;
    if r.width >= BIG_TIME_W + 2 && r.height >= 4 {
        // digits (3 rows), date, and the system line when there is room
        let h = if r.height >= 5 { 5 } else { 4 };
        let top = r.y + (r.height - h) / 2;
        big_time(
            buf,
            r.x + (r.width - BIG_TIME_W) / 2,
            top,
            now.hour(),
            now.minute(),
            now.second().is_multiple_of(2),
            t.lavender,
            t.surface2,
        );
        put(
            buf,
            centre(&date),
            top + 3,
            &date,
            Style::new().fg(c(t.subtext0)),
        );
        if h == 5 {
            put(
                buf,
                centre(&info),
                top + 4,
                &info,
                Style::new().fg(c(t.overlay1)),
            );
        }
    } else {
        let time = now.format("%H:%M").to_string();
        let mid = r.y + r.height.saturating_sub(1) / 2;
        put(
            buf,
            centre(&time),
            mid,
            &time,
            Style::new().fg(c(t.lavender)).add_modifier(Modifier::BOLD),
        );
        if r.height >= 3 {
            put(
                buf,
                centre(&date),
                mid + 1,
                &date,
                Style::new().fg(c(t.subtext0)),
            );
        }
    }
}

fn system(buf: &mut Buffer, r: Rect) {
    let t = th();
    with_stats(|s| {
        let x = r.x + 1;
        let w = r.width.saturating_sub(2);
        let mut y = r.y;
        let mut line = |buf: &mut Buffer, f: &dyn Fn(&mut Buffer, u16)| {
            if y < r.bottom() {
                f(buf, y);
                y += 1;
            }
        };
        let cores = format!("{} cores", s.cores);
        line(buf, &|b, y| meter(b, x, y, w, "CPU", s.cpu, &cores));
        let mem = if s.mem.1 > 0.0 {
            format!("{} / {}", gib(s.mem.0), gib(s.mem.1))
        } else {
            String::new()
        };
        line(buf, &|b, y| {
            meter(b, x, y, w, "MEM", (s.mem.0 / s.mem.1.max(1.0)) as f32, &mem)
        });
        if s.swap.1 > 0.0 {
            let swap = format!("{} / {}", gib(s.swap.0), gib(s.swap.1));
            line(buf, &|b, y| {
                meter(b, x, y, w, "SWP", (s.swap.0 / s.swap.1) as f32, &swap)
            });
        }
        let info = format!("load  {}     up  {}", s.load, s.uptime);
        line(buf, &|b, y| {
            put(
                b,
                x,
                y,
                &ellipsize(&info, w as usize),
                Style::new().fg(c(t.overlay1)),
            )
        });
        // whatever height is left: the CPU graph
        if y + 2 < r.bottom() {
            let g = Rect::new(x, y + 1, w, r.bottom() - y - 1);
            graph(buf, g, &s.history);
        }
    });
}
