//! tuidesk — a small desktop environment for the terminal.
//!
//! Glass windows running real programs in ptys, a dock, a fuzzy launcher,
//! snapping and tiling, a clock widget and Catppuccin themes.

mod apps;
mod draw;
mod fonts;
mod term;
mod theme;

use std::{
    collections::HashSet,
    io,
    sync::mpsc,
    time::{Duration, Instant},
};

use chrono::Local;
use ratatui::{
    buffer::Buffer,
    crossterm::{
        event::{
            self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste, EnableMouseCapture, Event,
            KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton, MouseEvent, MouseEventKind,
        },
        execute,
    },
    layout::{Position, Rect},
    style::{Modifier, Style},
    DefaultTerminal, Frame,
};

use apps::{load_apps, AppEntry};
use draw::*;
use term::{inner_of, key_bytes, Win};
use theme::{c, icon, lerp, th, Rgb, THEMES, WALLPAPERS};

const MIN_W: u16 = 20;
const MIN_H: u16 = 5;
const DOCK_H: u16 = 3;
const MENU_MS: f32 = 140.0;
const DOUBLE_CLICK: Duration = Duration::from_millis(400);

// ------------------------------------------------------------ launcher ----

#[derive(Clone)]
enum Action {
    Launch(usize),
    Focus(usize), // window id
    Theme(usize),
    Wallpaper(usize),
    Widget,
    RoundCaps,
    Tile,
    Help,
    Quit,
}

#[derive(Clone)]
struct Item {
    glyph: String,
    label: String,
    hint: String,
    keywords: String,
    accent: Rgb,
    action: Action,
}

struct Menu {
    query: String,
    sel: usize,
    scroll: usize,
    opened: Instant,
}

/// Subsequence match with bonuses for runs and word starts.
/// Returns the score and the matched character positions.
fn fuzzy(query: &str, text: &str) -> Option<(i32, Vec<usize>)> {
    let t: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    let (mut score, mut idx, mut ti, mut prev) = (0, Vec::new(), 0usize, None::<usize>);
    for qc in query.chars().flat_map(char::to_lowercase).filter(|c| !c.is_whitespace()) {
        let i = (ti..t.len()).find(|&i| t[i] == qc)?;
        ti = i + 1;
        score += 10;
        if prev.is_some_and(|p| p + 1 == i) {
            score += 8;
        }
        if i == 0 || !t[i - 1].is_alphanumeric() {
            score += 6;
        }
        score -= i as i32 / 4;
        idx.push(i);
        prev = Some(i);
    }
    Some((score, idx))
}

// ------------------------------------------------------------- desktop ----

enum Drag {
    Move(u16), // x offset of the grab point within the title bar
    Resize,
}

#[derive(Default)]
struct Hits {
    start: Rect,
    menu: Rect,
    menu_rows: Vec<(Rect, usize)>, // index into the filtered list
    tasks: Vec<(Rect, usize)>,     // window id
    icons: Vec<(Rect, usize)>,     // app index
}

struct Desk {
    apps: Vec<AppEntry>,
    wins: Vec<Win>, // z-order: last is on top
    menu: Option<Menu>,
    help: bool,
    drag: Option<Drag>,
    snap: Option<Rect>,
    captured: Option<usize>, // window id receiving a mouse press/drag/release
    last_click: Option<(Instant, usize)>,
    hover: Option<Position>,
    urgent: HashSet<usize>,
    area: Rect,
    tx: mpsc::Sender<()>,
    toast: Option<(String, Instant, Duration)>,
    next_id: usize,
    quit: bool,
    hits: Hits,
}

impl Desk {
    fn new(area: Rect, tx: mpsc::Sender<()>) -> Self {
        let mut d = Desk {
            apps: load_apps(),
            wins: Vec::new(),
            menu: None,
            help: false,
            drag: None,
            snap: None,
            captured: None,
            last_click: None,
            hover: None,
            urgent: HashSet::new(),
            area,
            tx,
            toast: None,
            next_id: 0,
            quit: false,
            hits: Hits::default(),
        };
        d.toast_for("Alt+Space  search    Alt+/  shortcuts", Duration::from_secs(6));
        d
    }

    fn desktop(&self) -> Rect {
        Rect { height: self.area.height.saturating_sub(DOCK_H), ..self.area }
    }

    fn focused(&self) -> Option<usize> {
        self.wins.iter().rposition(|w| !w.minimized)
    }

    fn raise(&mut self, i: usize) {
        let mut w = self.wins.remove(i);
        w.minimized = false;
        self.urgent.remove(&w.id);
        self.wins.push(w);
    }

    fn toast(&mut self, msg: impl Into<String>) {
        self.toast_for(msg, Duration::from_secs(3));
    }

    fn toast_for(&mut self, msg: impl Into<String>, d: Duration) {
        self.toast = Some((msg.into(), Instant::now(), d));
    }

    fn animating(&self) -> bool {
        self.wins.iter().any(|w| w.born.elapsed().as_secs_f32() * 1000.0 < OPEN_MS + 20.0)
            || self.menu.as_ref().is_some_and(|m| m.opened.elapsed().as_secs_f32() * 1000.0 < MENU_MS + 20.0)
    }

    // --------------------------------------------------------- windows --

    fn spawn(&mut self, app: AppEntry) {
        self.menu = None;
        let d = self.desktop();
        let (w, h) = (88.min(d.width), 26.min(d.height));
        let off = (self.next_id % 8) as u16;
        let x = (6 + off * 3).min(d.width.saturating_sub(w));
        let y = (1 + off).min(d.height.saturating_sub(h));
        match Win::spawn(&app, Rect::new(x, y, w, h), self.next_id, self.tx.clone()) {
            Ok(win) => {
                self.next_id += 1;
                self.wins.push(win);
            }
            Err(e) => self.toast(format!("{}: {e}", app.name)),
        }
    }

    fn close_focused(&mut self) {
        if let Some(i) = self.focused() {
            self.wins.remove(i);
        }
    }

    /// Put the focused window at `r`, remembering where it floated before.
    fn place_focused(&mut self, r: Rect) {
        if let Some(i) = self.focused() {
            let w = &mut self.wins[i];
            if w.restore.is_none() {
                w.restore = Some(w.rect);
            }
            w.set_rect(r);
        }
    }

    fn unplace_focused(&mut self) -> bool {
        if let Some(i) = self.focused() {
            if let Some(old) = self.wins[i].restore.take() {
                self.wins[i].set_rect(old);
                return true;
            }
        }
        false
    }

    fn toggle_max(&mut self) {
        let d = self.desktop();
        let maxed = self.focused().is_some_and(|i| self.wins[i].rect == d);
        if maxed {
            self.unplace_focused();
        } else {
            self.place_focused(d);
        }
    }

    fn halves(&self) -> (Rect, Rect) {
        let d = self.desktop();
        let lw = d.width / 2;
        (Rect::new(d.x, d.y, lw, d.height), Rect::new(d.x + lw, d.y, d.width - lw, d.height))
    }

    /// Arrange all visible windows in a grid.
    fn tile(&mut self) {
        let d = self.desktop();
        let vis: Vec<usize> = (0..self.wins.len()).filter(|&i| !self.wins[i].minimized).collect();
        let n = vis.len() as u16;
        if n == 0 {
            return;
        }
        let cols = (n as f32).sqrt().ceil() as u16;
        let rows = n.div_ceil(cols);
        for (k, &i) in vis.iter().enumerate() {
            let (cx, cy) = (k as u16 % cols, k as u16 / cols);
            // the last row may have fewer windows: let them share its width
            let in_row = if cy == rows - 1 { n - cols * (rows - 1) } else { cols };
            let (x0, x1) = (d.width * cx / in_row, d.width * (cx + 1) / in_row);
            let (y0, y1) = (d.height * cy / rows, d.height * (cy + 1) / rows);
            let w = &mut self.wins[i];
            if w.restore.is_none() {
                w.restore = Some(w.rect);
            }
            w.set_rect(Rect::new(d.x + x0, d.y + y0, x1 - x0, y1 - y0));
        }
    }

    fn cycle(&mut self) {
        if let Some(i) = self.focused() {
            let w = self.wins.remove(i);
            self.wins.insert(0, w);
        }
        if self.focused().is_none() && !self.wins.is_empty() {
            self.raise(0);
        }
    }

    /// Drop windows whose program exited; note bells. Returns true if anything changed.
    fn poll_windows(&mut self) -> bool {
        let before = self.wins.len();
        self.wins.retain_mut(|w| !matches!(w.child.try_wait(), Ok(Some(_))));
        let mut changed = before != self.wins.len();
        let focus = self.focused().map(|i| self.wins[i].id);
        let mut rang = None;
        for w in &self.wins {
            if w.take_bell() && Some(w.id) != focus {
                self.urgent.insert(w.id);
                rang = Some(format!("{}  {} needs attention", w.icon(), w.name));
            }
        }
        if let Some(msg) = rang {
            self.toast(msg);
            changed = true;
        }
        changed
    }

    fn set_area(&mut self, area: Rect) {
        self.area = area;
        let d = self.desktop();
        for w in &mut self.wins {
            let mut r = w.rect;
            r.width = r.width.min(d.width).max(MIN_W.min(d.width));
            r.height = r.height.min(d.height).max(MIN_H.min(d.height));
            r.x = r.x.min(d.width.saturating_sub(r.width));
            r.y = r.y.min(d.height.saturating_sub(r.height));
            w.set_rect(r);
        }
    }

    // -------------------------------------------------------- launcher --

    fn open_menu(&mut self, query: &str) {
        self.menu = Some(Menu { query: query.into(), sel: 0, scroll: 0, opened: Instant::now() });
    }

    fn all_items(&self) -> Vec<Item> {
        let t = th();
        let acc = t.accents();
        let mut items: Vec<Item> = self
            .apps
            .iter()
            .enumerate()
            .map(|(i, a)| Item {
                glyph: a.icon().to_string(),
                label: a.name.clone(),
                hint: "app".into(),
                keywords: a.cmd.join(" "),
                accent: acc[i % acc.len()],
                action: Action::Launch(i),
            })
            .collect();
        for w in &self.wins {
            items.push(Item {
                glyph: w.icon().to_string(),
                label: format!("Switch to {}", w.name),
                hint: "window".into(),
                keywords: w.title(),
                accent: t.sky,
                action: Action::Focus(w.id),
            });
        }
        let mut add = |glyph: &str, label: String, hint: &str, keywords: &str, accent: Rgb, action: Action| {
            items.push(Item { glyph: glyph.into(), label, hint: hint.into(), keywords: keywords.into(), accent, action });
        };
        add(icon("⊞", "\u{f00a}"), "Tile windows".into(), "Alt+G", "grid arrange layout", t.green, Action::Tile);
        for (i, flavour) in THEMES.iter().enumerate() {
            if i != theme::theme_index() {
                add(icon("◕", "\u{e22b}"), format!("Theme: {}", flavour.name), "theme", "catppuccin colours colors flavour", flavour.mauve, Action::Theme(i));
            }
        }
        for (i, wp) in WALLPAPERS.iter().enumerate() {
            if i != theme::wallpaper() {
                add(icon("◩", "\u{f03e}"), format!("Wallpaper: {wp}"), "wallpaper", "background desktop", t.peach, Action::Wallpaper(i));
            }
        }
        let widget = if theme::widget() { "Hide clock widget" } else { "Show clock widget" };
        add(icon("◔", "\u{f017}"), widget.into(), "widget", "time date system", t.lavender, Action::Widget);
        let caps = if theme::round_caps() { "Plain font mode" } else { "Nerd Font mode (icons, round ends)" };
        add(icon("◉", "\u{f031}"), caps.into(), "font", "jetbrains mono nerd font icons pills", t.flamingo, Action::RoundCaps);
        add(icon("?", "\u{f11c}"), "Keyboard shortcuts".into(), "Alt+/", "help keys", t.blue, Action::Help);
        add(icon("⏻", "\u{f011}"), "Quit tuidesk".into(), "Alt+Q", "exit", t.red, Action::Quit);
        items
    }

    /// Items matching the query, best first, with highlighted positions.
    fn filtered(&self) -> Vec<(Item, Vec<usize>)> {
        let q = self.menu.as_ref().map(|m| m.query.as_str()).unwrap_or("");
        let mut scored: Vec<(i32, usize, Item, Vec<usize>)> = self
            .all_items()
            .into_iter()
            .enumerate()
            .filter_map(|(order, it)| {
                if let Some((s, idx)) = fuzzy(q, &it.label) {
                    Some((s, order, it, idx))
                } else {
                    fuzzy(q, &it.keywords).map(|(s, _)| (s - 15, order, it, Vec::new()))
                }
            })
            .collect();
        if !q.is_empty() {
            scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        }
        scored.into_iter().map(|(_, _, it, idx)| (it, idx)).collect()
    }

    fn run(&mut self, action: Action) {
        self.menu = None;
        match action {
            Action::Launch(i) => {
                if let Some(app) = self.apps.get(i).cloned() {
                    self.spawn(app);
                }
            }
            Action::Focus(id) => {
                if let Some(i) = self.wins.iter().position(|w| w.id == id) {
                    self.raise(i);
                }
            }
            Action::Theme(i) => {
                theme::set_theme(i);
                self.toast(format!("{}  Catppuccin {}", icon("◕", "\u{e22b}"), th().name));
            }
            Action::Wallpaper(i) => theme::set_wallpaper(i),
            Action::Widget => theme::toggle_widget(),
            Action::RoundCaps => {
                theme::toggle_round_caps();
                if theme::round_caps() {
                    self.toast_for("Needs a Nerd Font:  run  tuidesk --window", Duration::from_secs(5));
                }
            }
            Action::Tile => self.tile(),
            Action::Help => self.help = true,
            Action::Quit => self.quit = true,
        }
    }

    fn menu_move(&mut self, delta: i32) {
        let n = self.filtered().len();
        if let Some(m) = &mut self.menu {
            if n > 0 {
                m.sel = (m.sel as i32 + delta).rem_euclid(n as i32) as usize;
            }
        }
    }

    // ------------------------------------------------------------ input --

    fn on_key(&mut self, k: KeyEvent) {
        if !matches!(k.kind, KeyEventKind::Press | KeyEventKind::Repeat) {
            return;
        }
        let alt = k.modifiers.contains(KeyModifiers::ALT);
        let shift = k.modifiers.contains(KeyModifiers::SHIFT);
        let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);

        if self.help {
            self.help = false;
            return;
        }

        if self.menu.is_some() {
            match k.code {
                KeyCode::Esc => {
                    let m = self.menu.as_mut().unwrap();
                    if m.query.is_empty() {
                        self.menu = None;
                    } else {
                        m.query.clear();
                        m.sel = 0;
                    }
                }
                KeyCode::Char(' ') if alt => self.menu = None,
                KeyCode::Up => self.menu_move(-1),
                KeyCode::Down | KeyCode::Tab => self.menu_move(1),
                KeyCode::BackTab => self.menu_move(-1),
                KeyCode::Char('p') if ctrl => self.menu_move(-1),
                KeyCode::Char('n') if ctrl => self.menu_move(1),
                KeyCode::Enter => {
                    let sel = self.menu.as_ref().unwrap().sel;
                    if let Some((it, _)) = self.filtered().into_iter().nth(sel) {
                        self.run(it.action);
                    }
                }
                KeyCode::Backspace => {
                    let m = self.menu.as_mut().unwrap();
                    if ctrl || alt {
                        m.query.clear();
                    } else {
                        m.query.pop();
                    }
                    m.sel = 0;
                }
                KeyCode::Char('u') if ctrl => {
                    let m = self.menu.as_mut().unwrap();
                    m.query.clear();
                    m.sel = 0;
                }
                KeyCode::Char(ch) if !ctrl && !alt => {
                    let m = self.menu.as_mut().unwrap();
                    m.query.push(ch);
                    m.sel = 0;
                    m.scroll = 0;
                }
                _ => {}
            }
            return;
        }

        if alt {
            let d = self.desktop();
            let (left, right) = self.halves();
            let mut handled = true;
            match k.code {
                KeyCode::Char(' ') | KeyCode::Char('s') => self.open_menu(""),
                KeyCode::Char('/') | KeyCode::Char('?') => self.help = true,
                KeyCode::Char('n') | KeyCode::Tab => self.cycle(),
                KeyCode::Char('w') => self.close_focused(),
                KeyCode::Char('m') => {
                    if let Some(i) = self.focused() {
                        self.wins[i].minimized = true;
                    }
                }
                KeyCode::Enter | KeyCode::Char('k') => self.toggle_max(),
                KeyCode::Char('h') => self.place_focused(left),
                KeyCode::Char('l') => self.place_focused(right),
                KeyCode::Char('j') => {
                    if !self.unplace_focused() {
                        if let Some(i) = self.focused() {
                            self.wins[i].minimized = true;
                        }
                    }
                }
                KeyCode::Char('g') => self.tile(),
                KeyCode::Char('t') => self.spawn(AppEntry::terminal()),
                KeyCode::Char('q') => self.quit = true,
                KeyCode::Left | KeyCode::Right | KeyCode::Up | KeyCode::Down => {
                    if let Some(i) = self.focused() {
                        let w = &mut self.wins[i];
                        let mut r = w.rect;
                        let (dx, dy): (i32, i32) = match k.code {
                            KeyCode::Left => (-2, 0),
                            KeyCode::Right => (2, 0),
                            KeyCode::Up => (0, -1),
                            _ => (0, 1),
                        };
                        if shift {
                            r.width = (r.width as i32 + dx).clamp(MIN_W as i32, (d.width - r.x) as i32) as u16;
                            r.height = (r.height as i32 + dy).clamp(MIN_H as i32, (d.height - r.y) as i32) as u16;
                        } else {
                            r.x = (r.x as i32 + dx).clamp(0, (d.width - r.width) as i32) as u16;
                            r.y = (r.y as i32 + dy).clamp(0, (d.height - r.height) as i32) as u16;
                        }
                        w.restore = None;
                        w.set_rect(r);
                    }
                }
                _ => handled = false,
            }
            if handled {
                return;
            }
        }

        match self.focused() {
            Some(i) => {
                let app_cursor = self.wins[i].parser.lock().unwrap().screen().application_cursor();
                let bytes = key_bytes(&k, app_cursor);
                self.wins[i].send(&bytes);
            }
            // empty desktop: typing starts a search
            None => match k.code {
                KeyCode::Char(ch) if !ctrl && !alt && ch != ' ' => self.open_menu(&ch.to_string()),
                KeyCode::Char('q') if ctrl => self.quit = true,
                _ => self.open_menu(""),
            },
        }
    }

    fn on_paste(&mut self, text: &str) {
        if let Some(m) = &mut self.menu {
            m.query.push_str(text.lines().next().unwrap_or(""));
            return;
        }
        if let Some(i) = self.focused() {
            let bracketed = self.wins[i].parser.lock().unwrap().screen().bracketed_paste();
            let w = &mut self.wins[i];
            if bracketed {
                w.send(b"\x1b[200~");
                w.send(text.as_bytes());
                w.send(b"\x1b[201~");
            } else {
                w.send(text.replace('\n', "\r").as_bytes());
            }
        }
    }

    fn on_mouse(&mut self, m: MouseEvent) {
        let p = Position::new(m.column, m.row);
        self.hover = Some(p);

        if self.help {
            if matches!(m.kind, MouseEventKind::Down(_)) {
                self.help = false;
            }
            return;
        }

        // A press that went to an app keeps the mouse until release.
        if let Some(id) = self.captured {
            if let Some(w) = self.wins.iter_mut().find(|w| w.id == id) {
                match m.kind {
                    MouseEventKind::Drag(_) => {
                        w.mouse(&m, true);
                        return;
                    }
                    MouseEventKind::Up(_) => {
                        w.mouse(&m, true);
                        self.captured = None;
                        return;
                    }
                    _ => {}
                }
            }
            self.captured = None;
        }

        if self.menu.is_some() {
            self.menu_mouse(&m, p);
            return;
        }

        // Topmost window under the pointer. Shift bypasses the app.
        let under = self.wins.iter().rposition(|w| !w.minimized && w.rect.contains(p));
        let to_app = under.filter(|&i| {
            !m.modifiers.contains(KeyModifiers::SHIFT) && inner_of(self.wins[i].rect).contains(p) && self.wins[i].wants_mouse()
        });

        match m.kind {
            MouseEventKind::Down(btn) => {
                if let Some(i) = to_app {
                    self.raise(i);
                    let w = self.wins.last_mut().unwrap();
                    if w.mouse(&m, false) {
                        self.captured = Some(w.id);
                    }
                } else if btn == MouseButton::Left {
                    self.click(p);
                }
            }
            MouseEventKind::Drag(MouseButton::Left) => self.drag_to(p),
            MouseEventKind::Up(_) => {
                if let (Some(Drag::Move(_)), Some(r)) = (&self.drag, self.snap.take()) {
                    self.place_focused(r);
                }
                self.drag = None;
            }
            MouseEventKind::Moved => {
                if let (Some(i), Some(f)) = (to_app, self.focused()) {
                    if i == f {
                        self.wins[i].mouse(&m, false);
                    }
                }
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                if let Some(i) = to_app {
                    self.wins[i].mouse(&m, false);
                } else if let Some(i) = under {
                    let w = &mut self.wins[i];
                    let (alt_screen, app_cursor) = {
                        let p = w.parser.lock().unwrap();
                        (p.screen().alternate_screen(), p.screen().application_cursor())
                    };
                    if alt_screen {
                        let up = matches!(m.kind, MouseEventKind::ScrollUp);
                        let seq: &[u8] = match (up, app_cursor) {
                            (true, true) => b"\x1bOA",
                            (true, false) => b"\x1b[A",
                            (false, true) => b"\x1bOB",
                            (false, false) => b"\x1b[B",
                        };
                        w.send(&seq.repeat(3));
                    }
                }
            }
            _ => {}
        }
    }

    fn menu_mouse(&mut self, m: &MouseEvent, p: Position) {
        let row = self.hits.menu_rows.iter().find(|(r, _)| r.contains(p)).map(|&(_, i)| i);
        match m.kind {
            MouseEventKind::Moved => {
                if let (Some(i), Some(menu)) = (row, &mut self.menu) {
                    menu.sel = i;
                }
            }
            MouseEventKind::Down(MouseButton::Left) => {
                if let Some(i) = row {
                    if let Some((it, _)) = self.filtered().into_iter().nth(i) {
                        self.run(it.action);
                    }
                } else if !self.hits.menu.contains(p) {
                    self.menu = None;
                }
            }
            MouseEventKind::ScrollUp => self.menu_move(-1),
            MouseEventKind::ScrollDown => self.menu_move(1),
            _ => {}
        }
    }

    fn click(&mut self, p: Position) {
        if self.hits.start.contains(p) {
            self.open_menu("");
            return;
        }

        if let Some(&(_, id)) = self.hits.tasks.iter().find(|(r, _)| r.contains(p)) {
            if let Some(i) = self.wins.iter().position(|w| w.id == id) {
                if Some(i) == self.focused() {
                    self.wins[i].minimized = true;
                } else {
                    self.raise(i);
                }
            }
            return;
        }

        if let Some(i) = self.wins.iter().rposition(|w| !w.minimized && w.rect.contains(p)) {
            self.raise(i);
            let w = self.wins.last().unwrap();
            let (r, id) = (w.rect, w.id);
            if p.y == r.y {
                match title_button(r, p) {
                    Some(0) => self.wins.last_mut().unwrap().minimized = true,
                    Some(1) => self.toggle_max(),
                    Some(_) => {
                        self.wins.pop();
                    }
                    None => {
                        let double = self.last_click.is_some_and(|(t, last)| last == id && t.elapsed() < DOUBLE_CLICK);
                        if double {
                            self.last_click = None;
                            self.toggle_max();
                        } else {
                            self.last_click = Some((Instant::now(), id));
                            self.drag = Some(Drag::Move(p.x - r.x));
                        }
                    }
                }
            } else if p.x + 1 == r.right() && p.y + 1 == r.bottom() {
                self.drag = Some(Drag::Resize);
            }
            return;
        }

        if let Some(&(_, ai)) = self.hits.icons.iter().find(|(r, _)| r.contains(p)) {
            if let Some(app) = self.apps.get(ai).cloned() {
                self.spawn(app);
            }
        }
    }

    fn drag_to(&mut self, p: Position) {
        let d = self.desktop();
        let (left, right) = self.halves();
        let (Some(drag), Some(w)) = (&self.drag, self.wins.last_mut()) else { return };
        let mut r = w.rect;
        match drag {
            Drag::Move(dx) => {
                if let Some(old) = w.restore.take() {
                    // dragging a placed window floats it again, under the cursor
                    r.width = old.width;
                    r.height = old.height;
                }
                let dx = (*dx).min(r.width.saturating_sub(1));
                r.x = p.x.saturating_sub(dx).min(d.width.saturating_sub(r.width));
                r.y = p.y.min(d.height.saturating_sub(r.height));
                // snap targets at the screen edges
                self.snap = if p.y <= d.y {
                    Some(d)
                } else if p.x <= d.x {
                    Some(left)
                } else if p.x + 1 >= d.right() {
                    Some(right)
                } else {
                    None
                };
            }
            Drag::Resize => {
                r.width = (p.x.saturating_sub(r.x) + 1).clamp(MIN_W, d.width - r.x);
                r.height = (p.y.saturating_sub(r.y) + 1).clamp(MIN_H, d.height - r.y);
                w.restore = None;
            }
        }
        w.set_rect(r);
    }

    // ----------------------------------------------------------- render --

    fn render(&mut self, f: &mut Frame) {
        self.area = f.area();
        let d = self.desktop();
        let t = th();
        let buf = f.buffer_mut();
        draw_wallpaper(buf, self.area);

        if theme::widget() && d.width > WIDGET_W + 30 && d.height > WIDGET_H + 4 {
            clock_widget(buf, Rect::new(d.right() - WIDGET_W - 3, d.y + 1, WIDGET_W, WIDGET_H), d);
        }

        // desktop icons
        self.hits.icons.clear();
        let acc = t.accents();
        let (mut x, mut y) = (2u16, 1u16);
        for (i, app) in self.apps.iter().enumerate() {
            if y + 3 > d.bottom() {
                y = 1;
                x += 13;
            }
            let r = Rect::new(x, y, 12, 2);
            if r.right() > d.right() {
                break;
            }
            let hovered = self.hover.is_some_and(|p| r.contains(p)) && self.menu.is_none();
            let chip = format!(" {} ", app.icon());
            let cw = width(&chip) + 2;
            let bg = if hovered { t.surface1 } else { t.surface0 };
            pill(buf, r.x + (12 - cw) / 2, r.y, &chip, acc[i % acc.len()], bg, true);
            let label = ellipsize(&app.name, 12);
            let st = Style::new().fg(c(if hovered { t.text } else { t.subtext1 }));
            put(buf, r.x + (12 - width(&label)) / 2, r.y + 1, &label, if hovered { st.add_modifier(Modifier::BOLD) } else { st });
            self.hits.icons.push((r, i));
            y += 4;
        }

        // where a dragged window would snap, under the windows
        if let (Some(Drag::Move(_)), Some(r)) = (&self.drag, self.snap) {
            snap_preview(buf, r);
        }
        let focus = self.focused();
        for (i, w) in self.wins.iter().enumerate() {
            if !w.minimized {
                let hover = if self.menu.is_none() { self.hover } else { None };
                draw_window(buf, w, Some(i) == focus, d, hover);
            }
        }

        self.draw_dock(buf);
        self.draw_toast(buf);
        if self.menu.is_some() {
            self.draw_menu(buf);
        } else if self.help {
            self.draw_help(buf);
        } else if let Some(i) = focus {
            let w = &self.wins[i];
            let p = w.parser.lock().unwrap();
            let s = p.screen();
            if !s.hide_cursor() {
                let (row, col) = s.cursor_position();
                let inner = inner_of(w.rect);
                if row < inner.height && col < inner.width {
                    f.set_cursor_position(Position::new(inner.x + col, inner.y + row));
                }
            }
        }
    }

    fn hovered(&self, r: Rect) -> bool {
        self.hover.is_some_and(|p| r.contains(p))
    }

    /// Floating glass dock: launcher button, running apps, clock.
    fn draw_dock(&mut self, buf: &mut Buffer) {
        let a = self.area;
        let t = th();
        if a.height < DOCK_H + 4 {
            return;
        }
        let now = Local::now();
        let date = now.format("%a %d %b").to_string();
        let time = now.format("%H:%M").to_string();
        let clock_w = width(&date) + 2 + width(&time);

        let focus_id = self.focused().map(|i| self.wins[i].id);
        let mut order: Vec<&Win> = self.wins.iter().collect();
        order.sort_by_key(|w| w.id);
        let tasks: Vec<(String, usize, bool)> =
            order.iter().map(|w| (format!(" {}  {} ", w.icon(), ellipsize(&w.name, 14)), w.id, w.minimized)).collect();
        let tasks_w: u16 = tasks.iter().map(|(l, ..)| width(l) + 3).sum();

        let want = 2 + 2 + 5 + 2 + tasks_w + 3 + clock_w + 2;
        let w = want.min(a.width);
        let r = Rect::new(a.x + (a.width - w) / 2, a.bottom() - DOCK_H, w, DOCK_H);
        card(buf, r, a, 0.6, t.surface1);

        let y = r.y + 1;
        let mut x = r.x + 2;
        let start = Rect::new(x, y, 5, 1);
        let (sfg, sbg) = if self.menu.is_some() {
            (t.crust, t.mauve)
        } else if self.hovered(start) {
            (t.mauve, t.surface1)
        } else {
            (t.mauve, t.surface0)
        };
        self.hits.start = pill(buf, x, y, " ◆ ", sfg, sbg, true);
        x += 7;

        let clock_x = r.right().saturating_sub(clock_w + 2);
        self.hits.tasks.clear();
        for (label, id, minimized) in tasks {
            let lw = width(&label) + 2;
            if x + lw + 2 > clock_x {
                break;
            }
            let rect = Rect::new(x, y, lw, 1);
            let hovered = self.hovered(rect);
            if Some(id) == focus_id {
                pill(buf, x, y, &label, t.crust, t.mauve, true);
            } else if self.urgent.contains(&id) {
                pill(buf, x, y, &label, t.crust, t.peach, true);
            } else if minimized && !hovered {
                put(buf, x + 1, y, &label, Style::new().fg(c(t.overlay0)).add_modifier(Modifier::ITALIC));
            } else {
                let bg = if hovered { t.surface1 } else { t.surface0 };
                pill(buf, x, y, &label, if hovered { t.text } else { t.subtext1 }, bg, false);
            }
            self.hits.tasks.push((rect, id));
            x += lw + 1;
        }

        put(buf, clock_x - 2, y, "│", Style::new().fg(c(t.surface1)));
        put(buf, clock_x, y, &date, Style::new().fg(c(t.subtext0)));
        put(buf, clock_x + width(&date) + 2, y, &time, Style::new().fg(c(t.text)).add_modifier(Modifier::BOLD));
    }

    fn draw_toast(&mut self, buf: &mut Buffer) {
        let Some((msg, at, dur)) = &self.toast else { return };
        if at.elapsed() > *dur {
            self.toast = None;
            return;
        }
        let t = th();
        let a = self.area;
        let text = format!("  {msg}  ");
        let tw = width(&text) + 2;
        if tw + 2 > a.width {
            return;
        }
        let x = a.x + (a.width - tw) / 2;
        let y = a.bottom().saturating_sub(DOCK_H + 2);
        pill(buf, x, y, &text, t.text, t.surface0, false);
    }

    fn draw_menu(&mut self, buf: &mut Buffer) {
        let t = th();
        let items = self.filtered();
        let a = self.area;
        let d = self.desktop();
        let w = 62.min(a.width.saturating_sub(4));
        let max_rows = (d.height.saturating_sub(8) as usize).clamp(3, 12);
        let rows = items.len().clamp(1, max_rows);
        let h = rows as u16 + 6;
        let menu = self.menu.as_mut().unwrap();
        menu.sel = menu.sel.min(items.len().saturating_sub(1));
        if menu.sel < menu.scroll {
            menu.scroll = menu.sel;
        } else if menu.sel >= menu.scroll + rows {
            menu.scroll = menu.sel + 1 - rows;
        }
        let k = ease_out(menu.opened.elapsed().as_secs_f32() * 1000.0 / MENU_MS);
        let y = (d.height / 6) + ((1.0 - k) * 2.0) as u16;
        let r = Rect::new(a.x + (a.width - w) / 2, y.min(d.bottom().saturating_sub(h)), w, h.min(d.height));
        self.hits.menu = r;
        let (query, sel, scroll) = (menu.query.clone(), menu.sel, menu.scroll);

        glow(buf, r, a, t.mauve, 0.06);
        let glass = card(buf, r, a, 0.7 + 0.2 * (1.0 - k), t.surface2);
        let gl = |x: u16, y: u16| glass[((y - r.y) * r.width + (x - r.x)) as usize];

        // search field
        put(buf, r.x + 3, r.y + 1, icon("❯", "\u{f002}"), Style::new().fg(c(t.mauve)).add_modifier(Modifier::BOLD));
        if query.is_empty() {
            put(buf, r.x + 7, r.y + 1, "Search apps, windows and settings…", Style::new().fg(c(t.overlay0)));
        } else {
            put(buf, r.x + 6, r.y + 1, &query, Style::new().fg(c(t.text)).add_modifier(Modifier::BOLD));
        }
        put(buf, r.x + 6 + width(&query), r.y + 1, "▏", Style::new().fg(c(t.rosewater)));
        put(buf, r.x + 1, r.y + 2, &"─".repeat(r.width as usize - 2), Style::new().fg(c(t.surface1)));

        // results
        self.hits.menu_rows.clear();
        if items.is_empty() {
            put(buf, r.x + 7, r.y + 3, "No matches", Style::new().fg(c(t.overlay1)).add_modifier(Modifier::ITALIC));
        }
        for (row, (it, matched)) in items.iter().enumerate().skip(scroll).take(rows) {
            let ry = r.y + 3 + (row - scroll) as u16;
            let line = Rect::new(r.x + 1, ry, r.width - 2, 1);
            self.hits.menu_rows.push((line, row));
            let selected = row == sel;
            if selected {
                for x in line.left()..line.right() {
                    if let Some(cell) = buf.cell_mut(Position::new(x, ry)) {
                        cell.set_bg(c(lerp(gl(x, ry), t.mauve, 0.2)));
                    }
                }
                put(buf, line.x, ry, "▌", Style::new().fg(c(t.mauve)));
            }
            put(buf, r.x + 3, ry, &format!("{:>2}", it.glyph), Style::new().fg(c(it.accent)).add_modifier(Modifier::BOLD));
            let label = ellipsize(&it.label, r.width as usize - 20);
            for (ci, ch) in label.chars().enumerate() {
                let st = if matched.contains(&ci) {
                    Style::new().fg(c(t.mauve)).add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
                } else if selected {
                    Style::new().fg(c(t.text)).add_modifier(Modifier::BOLD)
                } else {
                    Style::new().fg(c(t.subtext1))
                };
                put(buf, r.x + 7 + ci as u16, ry, &ch.to_string(), st);
            }
            let hint_st = Style::new().fg(c(if selected { t.subtext0 } else { t.overlay0 }));
            put(buf, r.right() - 3 - width(&it.hint), ry, &it.hint, hint_st);
        }

        // footer
        let more = items.len().saturating_sub(scroll + rows);
        let footer = if more > 0 {
            format!("↑↓ select   ⏎ open   esc close   +{more} more")
        } else {
            "↑↓ select   ⏎ open   esc close".into()
        };
        put(buf, r.x + 3, r.bottom() - 2, &footer, Style::new().fg(c(t.overlay0)));
    }

    fn draw_help(&mut self, buf: &mut Buffer) {
        let t = th();
        let a = self.area;
        let keys: &[(&str, &str)] = &[
            ("Alt+Space", "Search apps, windows, settings"),
            ("Alt+T", "New terminal"),
            ("Alt+N · Alt+Tab", "Next window"),
            ("Alt+W", "Close window"),
            ("Alt+M", "Minimise"),
            ("Alt+K · Alt+Enter", "Maximise / restore"),
            ("Alt+H · Alt+L", "Snap left / right half"),
            ("Alt+J", "Restore, or minimise"),
            ("Alt+G", "Tile all windows"),
            ("Alt+Arrows", "Move window"),
            ("Alt+Shift+Arrows", "Resize window"),
            ("Alt+Q", "Quit tuidesk"),
            ("", ""),
            ("Drag title to edge", "Snap (top maximises)"),
            ("Double-click title", "Maximise / restore"),
            ("Shift+mouse", "Bypass the app, manage the window"),
        ];
        let w = 58.min(a.width.saturating_sub(2));
        let h = (keys.len() as u16 + 4).min(a.height);
        let r = Rect::new(a.x + (a.width - w) / 2, a.y + (a.height.saturating_sub(h)) / 2, w, h);
        glow(buf, r, a, t.mauve, 0.06);
        card(buf, r, a, 0.82, t.surface2);
        put(buf, r.x + 3, r.y + 1, "Keyboard shortcuts", Style::new().fg(c(t.text)).add_modifier(Modifier::BOLD));
        put(buf, r.right() - 17, r.y + 1, "any key closes", Style::new().fg(c(t.overlay0)));
        for (i, (k, v)) in keys.iter().enumerate() {
            let y = r.y + 3 + i as u16;
            put(buf, r.x + 3, y, k, Style::new().fg(c(t.mauve)));
            put(buf, r.x + 24, y, v, Style::new().fg(c(t.subtext1)));
        }
    }
}

// ---------------------------------------------------------------- main ----

fn run(term: &mut DefaultTerminal) -> io::Result<()> {
    let (tx, rx) = mpsc::channel();
    let size = term.size()?;
    let mut desk = Desk::new(Rect::new(0, 0, size.width, size.height), tx);
    let mut last_tick = String::new();
    let mut dirty = true;

    while !desk.quit {
        dirty |= desk.poll_windows();
        dirty |= rx.try_iter().count() > 0;
        dirty |= desk.animating();
        let tick = Local::now().format("%S").to_string();
        if tick != last_tick {
            last_tick = tick;
            dirty = true;
        }
        if dirty {
            term.draw(|f| desk.render(f))?;
            dirty = false;
        }

        if event::poll(Duration::from_millis(16))? {
            loop {
                match event::read()? {
                    Event::Key(k) => desk.on_key(k),
                    Event::Mouse(m) => desk.on_mouse(m),
                    Event::Paste(s) => desk.on_paste(&s),
                    Event::Resize(w, h) => desk.set_area(Rect::new(0, 0, w, h)),
                    _ => {}
                }
                dirty = true;
                if !event::poll(Duration::ZERO)? {
                    break;
                }
            }
        }
    }
    Ok(())
}

fn main() -> io::Result<()> {
    match std::env::args().nth(1).as_deref() {
        Some("--install-font") => return fonts::install(),
        Some("--window") => {
            let rest: Vec<String> = std::env::args().skip(2).skip_while(|a| a == "--").collect();
            return fonts::open_window(&rest);
        }
        Some("-h" | "--help") => {
            println!(
                "tuidesk — a desktop in your terminal\n\n  tuidesk                 start the desktop\n  tuidesk --window [CMD]  open in a new terminal window with the bundled font\n                          (CMD instead of tuidesk, e.g.  ssh -t host tuidesk)\n  tuidesk --install-font  install the bundled JetBrains Mono Nerd Font and a menu entry\n"
            );
            return Ok(());
        }
        _ => {}
    }
    theme::load();
    let mut term = ratatui::init();
    execute!(io::stdout(), EnableMouseCapture, EnableBracketedPaste)?;
    let res = run(&mut term);
    execute!(io::stdout(), DisableMouseCapture, DisableBracketedPaste)?;
    ratatui::restore();
    res
}

#[cfg(test)]
mod tests {
    use super::fuzzy;

    #[test]
    fn fuzzy_prefers_word_starts_and_runs() {
        let (a, _) = fuzzy("ter", "Terminal").unwrap();
        let b = fuzzy("ter", "Switch to Monitor").map(|m| m.0).unwrap_or(i32::MIN);
        assert!(a > b);
        assert_eq!(fuzzy("tml", "Terminal").unwrap().1, vec![0, 3, 7]); // T·e·r·m·i·n·a·l
        assert!(fuzzy("xyz", "Terminal").is_none());
        assert_eq!(fuzzy("", "anything").unwrap().0, 0);
    }
}
