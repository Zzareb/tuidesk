//! Catppuccin palettes, colour maths and persisted settings.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use ratatui::style::Color;

pub type Rgb = (u8, u8, u8);

const fn hex(v: u32) -> Rgb {
    ((v >> 16) as u8, (v >> 8) as u8, v as u8)
}

pub const fn c(x: Rgb) -> Color {
    Color::Rgb(x.0, x.1, x.2)
}

pub fn lerp(a: Rgb, b: Rgb, t: f32) -> Rgb {
    let t = t.clamp(0.0, 1.0);
    let m = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    (m(a.0, b.0), m(a.1, b.1), m(a.2, b.2))
}

pub fn tint(col: Color, to: Rgb, t: f32) -> Color {
    match col {
        Color::Rgb(r, g, b) => c(lerp((r, g, b), to, t)),
        other => other,
    }
}

#[allow(dead_code)] // the full palette, for custom tweaks
pub struct Theme {
    pub name: &'static str,
    pub light: bool,
    pub rosewater: Rgb,
    pub flamingo: Rgb,
    pub pink: Rgb,
    pub mauve: Rgb,
    pub red: Rgb,
    pub maroon: Rgb,
    pub peach: Rgb,
    pub yellow: Rgb,
    pub green: Rgb,
    pub teal: Rgb,
    pub sky: Rgb,
    pub sapphire: Rgb,
    pub blue: Rgb,
    pub lavender: Rgb,
    pub text: Rgb,
    pub subtext1: Rgb,
    pub subtext0: Rgb,
    pub overlay2: Rgb,
    pub overlay1: Rgb,
    pub overlay0: Rgb,
    pub surface2: Rgb,
    pub surface1: Rgb,
    pub surface0: Rgb,
    pub base: Rgb,
    pub mantle: Rgb,
    pub crust: Rgb,
}

impl Theme {
    /// ANSI 0–15 as in the official Catppuccin terminal ports.
    pub fn ansi(&self, i: u8) -> Rgb {
        let (black, white, bright_black, bright_white) = if self.light {
            (self.subtext1, self.surface2, self.subtext0, self.surface1)
        } else {
            (self.surface1, self.subtext1, self.surface2, self.subtext0)
        };
        let hues = [
            self.red,
            self.green,
            self.yellow,
            self.blue,
            self.pink,
            self.teal,
        ];
        match i {
            0 => black,
            7 => white,
            8 => bright_black,
            15 => bright_white,
            1..=6 => hues[i as usize - 1],
            _ => hues[(i - 9) as usize],
        }
    }

    /// Accent colours used to tell apps apart (icons, dock).
    pub fn accents(&self) -> [Rgb; 6] {
        [
            self.mauve, self.blue, self.green, self.peach, self.pink, self.teal,
        ]
    }
}

macro_rules! flavour {
    ($name:expr, $light:expr, [$($f:ident = $v:expr),* $(,)?]) => {
        Theme { name: $name, light: $light, $($f: hex($v)),* }
    };
}

pub const THEMES: [Theme; 4] = [
    flavour!(
        "Mocha",
        false,
        [
            rosewater = 0xf5e0dc,
            flamingo = 0xf2cdcd,
            pink = 0xf5c2e7,
            mauve = 0xcba6f7,
            red = 0xf38ba8,
            maroon = 0xeba0ac,
            peach = 0xfab387,
            yellow = 0xf9e2af,
            green = 0xa6e3a1,
            teal = 0x94e2d5,
            sky = 0x89dceb,
            sapphire = 0x74c7ec,
            blue = 0x89b4fa,
            lavender = 0xb4befe,
            text = 0xcdd6f4,
            subtext1 = 0xbac2de,
            subtext0 = 0xa6adc8,
            overlay2 = 0x9399b2,
            overlay1 = 0x7f849c,
            overlay0 = 0x6c7086,
            surface2 = 0x585b70,
            surface1 = 0x45475a,
            surface0 = 0x313244,
            base = 0x1e1e2e,
            mantle = 0x181825,
            crust = 0x11111b,
        ]
    ),
    flavour!(
        "Macchiato",
        false,
        [
            rosewater = 0xf4dbd6,
            flamingo = 0xf0c6c6,
            pink = 0xf5bde6,
            mauve = 0xc6a0f6,
            red = 0xed8796,
            maroon = 0xee99a0,
            peach = 0xf5a97f,
            yellow = 0xeed49f,
            green = 0xa6da95,
            teal = 0x8bd5ca,
            sky = 0x91d7e3,
            sapphire = 0x7dc4e4,
            blue = 0x8aadf4,
            lavender = 0xb7bdf8,
            text = 0xcad3f5,
            subtext1 = 0xb8c0e0,
            subtext0 = 0xa5adcb,
            overlay2 = 0x939ab7,
            overlay1 = 0x8087a2,
            overlay0 = 0x6e738d,
            surface2 = 0x5b6078,
            surface1 = 0x494d64,
            surface0 = 0x363a4f,
            base = 0x24273a,
            mantle = 0x1e2030,
            crust = 0x181926,
        ]
    ),
    flavour!(
        "Frappé",
        false,
        [
            rosewater = 0xf2d5cf,
            flamingo = 0xeebebe,
            pink = 0xf4b8e4,
            mauve = 0xca9ee6,
            red = 0xe78284,
            maroon = 0xea999c,
            peach = 0xef9f76,
            yellow = 0xe5c890,
            green = 0xa6d189,
            teal = 0x81c8be,
            sky = 0x99d1db,
            sapphire = 0x85c1dc,
            blue = 0x8caaee,
            lavender = 0xbabbf1,
            text = 0xc6d0f5,
            subtext1 = 0xb5bfe2,
            subtext0 = 0xa5adce,
            overlay2 = 0x949cbb,
            overlay1 = 0x838ba7,
            overlay0 = 0x737994,
            surface2 = 0x626880,
            surface1 = 0x51576d,
            surface0 = 0x414559,
            base = 0x303446,
            mantle = 0x292c3c,
            crust = 0x232634,
        ]
    ),
    flavour!(
        "Latte",
        true,
        [
            rosewater = 0xdc8a78,
            flamingo = 0xdd7878,
            pink = 0xea76cb,
            mauve = 0x8839ef,
            red = 0xd20f39,
            maroon = 0xe64553,
            peach = 0xfe640b,
            yellow = 0xdf8e1d,
            green = 0x40a02b,
            teal = 0x179299,
            sky = 0x04a5e5,
            sapphire = 0x209fb5,
            blue = 0x1e66f5,
            lavender = 0x7287fd,
            text = 0x4c4f69,
            subtext1 = 0x5c5f77,
            subtext0 = 0x6c6f85,
            overlay2 = 0x7c7f93,
            overlay1 = 0x8c8fa1,
            overlay0 = 0x9ca0b0,
            surface2 = 0xacb0be,
            surface1 = 0xbcc0cc,
            surface0 = 0xccd0da,
            base = 0xeff1f5,
            mantle = 0xe6e9ef,
            crust = 0xdce0e8,
        ]
    ),
];

pub const WALLPAPERS: [&str; 3] = ["Sunset", "Aurora", "Mist"];

// ------------------------------------------------------------ settings ----

static THEME: AtomicUsize = AtomicUsize::new(0);
static WALLPAPER: AtomicUsize = AtomicUsize::new(0);
static WIDGET: AtomicBool = AtomicBool::new(true);
static ROUND: AtomicBool = AtomicBool::new(false);
static TILING: AtomicBool = AtomicBool::new(true);
static LAYOUT: AtomicUsize = AtomicUsize::new(0);
static FIRST_RUN: AtomicBool = AtomicBool::new(false);

pub fn th() -> &'static Theme {
    &THEMES[THEME.load(Ordering::Relaxed) % THEMES.len()]
}

pub fn theme_index() -> usize {
    THEME.load(Ordering::Relaxed)
}

pub fn set_theme(i: usize) {
    THEME.store(i % THEMES.len(), Ordering::Relaxed);
    save();
}

pub fn wallpaper() -> usize {
    WALLPAPER.load(Ordering::Relaxed) % WALLPAPERS.len()
}

pub fn set_wallpaper(i: usize) {
    WALLPAPER.store(i % WALLPAPERS.len(), Ordering::Relaxed);
    save();
}

pub fn widget() -> bool {
    WIDGET.load(Ordering::Relaxed)
}

pub fn toggle_widget() {
    WIDGET.fetch_xor(true, Ordering::Relaxed);
    save();
}

/// Nerd Font mode: icons and round pill ends. Needs a Nerd Font in the terminal.
pub fn icon<'a>(plain: &'a str, nerd: &'a str) -> &'a str {
    if round_caps() && !nerd.is_empty() {
        nerd
    } else {
        plain
    }
}

/// Round pill ends need a Nerd Font in the terminal.
pub fn round_caps() -> bool {
    ROUND.load(Ordering::Relaxed)
}

pub fn toggle_round_caps() {
    ROUND.fetch_xor(true, Ordering::Relaxed);
    save();
}

/// Start in tiling mode instead of on the desktop.
pub fn tiling() -> bool {
    TILING.load(Ordering::Relaxed)
}

/// Remember the mode for next time; `save` writes it to settings.conf.
pub fn set_tiling(on: bool, save_it: bool) {
    TILING.store(on, Ordering::Relaxed);
    if save_it {
        save();
    }
}

static PREFIX: std::sync::RwLock<String> = std::sync::RwLock::new(String::new());

/// The command key as written in settings.conf (`prefix`): "ctrl+g" unless set.
pub fn prefix() -> String {
    let p = PREFIX.read().unwrap();
    if p.is_empty() {
        "ctrl+g".into()
    } else {
        p.clone()
    }
}

static SCROLLBACK: AtomicUsize = AtomicUsize::new(3000);

/// Lines of history each terminal keeps (`scrollback` in settings.conf).
/// Each line costs a few kilobytes at full width, per pane.
pub fn scrollback() -> usize {
    SCROLLBACK.load(Ordering::Relaxed)
}

/// The layout new tabs start with (an index into `tiles::LAYOUTS`).
pub fn layout() -> usize {
    LAYOUT.load(Ordering::Relaxed)
}

/// Remember the preferred layout; `save` writes it to settings.conf.
pub fn set_layout(i: usize, save_it: bool) {
    LAYOUT.store(i % crate::tiles::LAYOUTS.len(), Ordering::Relaxed);
    if save_it {
        save();
    }
}

/// No settings.conf yet: tuidesk asks for a layout once.
pub fn first_run() -> bool {
    FIRST_RUN.load(Ordering::Relaxed)
}

/// A mode was given on the command line: no need to ask.
pub fn skip_first_run() {
    FIRST_RUN.store(false, Ordering::Relaxed);
}

/// Read `~/.config/tuidesk/settings.conf` (`key = value` lines).
pub fn load() {
    if std::env::var("TUIDESK_NERD_FONT").is_ok_and(|v| v != "0" && !v.is_empty()) {
        ROUND.store(true, Ordering::Relaxed);
    }
    let Some(text) = crate::apps::config_dir()
        .and_then(|d| std::fs::read_to_string(d.join("settings.conf")).ok())
    else {
        FIRST_RUN.store(crate::apps::config_dir().is_some(), Ordering::Relaxed);
        return;
    };
    for line in text.lines() {
        let Some((k, v)) = line.split_once('=') else {
            continue;
        };
        let v = v.trim().to_lowercase();
        match k.trim() {
            "theme" => {
                if let Some(i) = THEMES.iter().position(|t| {
                    t.name.to_lowercase() == v || (v == "frappe" && t.name == "Frappé")
                }) {
                    THEME.store(i, Ordering::Relaxed);
                }
            }
            "wallpaper" => {
                if let Some(i) = WALLPAPERS.iter().position(|w| w.to_lowercase() == v) {
                    WALLPAPER.store(i, Ordering::Relaxed);
                }
            }
            "widget" => WIDGET.store(v != "off" && v != "false", Ordering::Relaxed),
            "round_caps" => ROUND.store(v == "on" || v == "true", Ordering::Relaxed),
            "prefix" => *PREFIX.write().unwrap() = v.to_string(),
            "scrollback" => {
                if let Ok(n) = v.parse::<usize>() {
                    SCROLLBACK.store(n.min(100_000), Ordering::Relaxed);
                }
            }
            "mode" => TILING.store(v != "desktop", Ordering::Relaxed),
            "layout" => {
                if let Some(i) = crate::tiles::LAYOUTS
                    .iter()
                    .position(|l| l.to_lowercase() == v)
                {
                    LAYOUT.store(i, Ordering::Relaxed);
                }
            }
            _ => {}
        }
    }
}

fn save() {
    let Some(dir) = crate::apps::config_dir() else {
        return;
    };
    let _ = std::fs::create_dir_all(&dir);
    let body = format!(
        "# tuidesk settings\nmode = {}\nlayout = {}\ntheme = {}\nwallpaper = {}\nwidget = {}\nround_caps = {}\nscrollback = {}\nprefix = {}\n",
        if tiling() { "tiling" } else { "desktop" },
        crate::tiles::LAYOUTS[layout()].to_lowercase(),
        th().name.to_lowercase().replace('é', "e"),
        WALLPAPERS[wallpaper()].to_lowercase(),
        if widget() { "on" } else { "off" },
        if round_caps() { "on" } else { "off" },
        scrollback(),
        prefix(),
    );
    let _ = std::fs::write(dir.join("settings.conf"), body);
}
