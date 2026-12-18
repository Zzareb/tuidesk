//! tuidesk — a small desktop environment for the terminal.
//!
//! Glass windows running real programs in ptys, a dock, a fuzzy launcher,
//! snapping and tiling, a clock widget and Catppuccin themes, plus a tiling
//! mode with splits, layouts and tabs.

mod apps;
mod draw;
mod find;
mod fonts;
mod syntax;
mod sys;
mod term;
mod theme;
mod tiles;
mod tools;
mod view;
mod widgets;

use std::{
    collections::{HashMap, HashSet},
    io,
    sync::mpsc,
    time::{Duration, Instant},
};

use chrono::Local;
use ratatui::{
    DefaultTerminal, Frame,
    buffer::Buffer,
    crossterm::{
        event::{
            self, DisableBracketedPaste, DisableMouseCapture, EnableBracketedPaste,
            EnableMouseCapture, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers, MouseButton,
            MouseEvent, MouseEventKind,
        },
        execute,
    },
    layout::{Position, Rect},
    style::{Modifier, Style},
};

use apps::{AppEntry, load_apps};
use draw::*;
use term::{Win, inner_of, key_bytes};
use theme::{Rgb, THEMES, WALLPAPERS, c, icon, lerp, th};
use tiles::{Dir, LAYOUTS, Node, Tab};
use widgets::Widget;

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
    Mode,          // desktop <-> tiling
    Layout(usize), // tiling presets
    Split(bool),   // new terminal beside (true) or below
    NewTab,
    AddWidget(widgets::Kind),
    OpenFile(String),         // path relative to the finder's root
    EditConfig(&'static str), // settings.conf or apps.conf
}

/// How the find bar opens what you pick.
#[derive(Clone, Copy, PartialEq)]
enum How {
    Edit,   // Enter
    View,   // Alt+Enter: read-only viewer
    NewTab, // Ctrl+T
}

/// Sections of the find bar, in the order they are shown.
#[derive(Clone, Copy, PartialEq, PartialOrd)]
enum Group {
    Apps,
    Windows,
    Files,
    Settings,
}

impl Group {
    fn title(self) -> &'static str {
        match self {
            Group::Apps => "Apps",
            Group::Windows => "Windows",
            Group::Files => "Files",
            Group::Settings => "Actions & settings",
        }
    }
}

#[derive(Clone)]
struct Item {
    glyph: String,
    label: String,
    hint: String,
    keywords: String,
    accent: Rgb,
    action: Action,
    group: Group,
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
    for qc in query
        .chars()
        .flat_map(char::to_lowercase)
        .filter(|c| !c.is_whitespace())
    {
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

/// Text being selected in a window, in (row, col) of its visible view.
struct Sel {
    id: usize,
    a: (u16, u16),
    b: (u16, u16),
    dragging: bool,
}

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
    tab_pills: Vec<(Rect, usize)>, // tab index
    new_tab: Rect,
    layout: Rect,
    picks: Vec<(Rect, usize)>, // first-run layout choices
}

struct Desk {
    apps: Vec<AppEntry>,
    wins: Vec<Win>, // z-order: last is on top
    menu: Option<Menu>,
    help: bool,
    /// tuidesk mode (Ctrl+G): plain keys run commands until Esc.
    mode: bool,
    /// When Ctrl+Q was pressed at a shell: a second one soon after quits.
    quit_armed: Option<Instant>,
    picker: Option<usize>, // first run: the highlighted layout choice
    start_dir: Option<std::path::PathBuf>, // where tuidesk was started
    sel: Option<Sel>,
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
    finder: find::Finder,
    open_as: How,
    preview: Option<(String, String, Vec<syntax::Line>)>, // file, language, lines
    // tiling mode
    tiling: bool,
    widgets: Vec<Widget>, // clock and system panes
    tabs: Vec<Tab>,
    tab: usize,
    floats: HashMap<usize, Rect>, // where each window floats on the desktop
    split_next: Option<bool>,     // how the next new pane splits; None follows the layout
    panes: Vec<(usize, Rect)>,    // the current tab's layout
    dividers: Vec<tiles::Divider>,
    resizing: Option<(Vec<bool>, Rect, bool)>, // divider being dragged
}

impl Desk {
    fn new(area: Rect, tx: mpsc::Sender<()>) -> Self {
        let finder = find::Finder::new(tx.clone());
        let mut d = Desk {
            apps: load_apps(),
            wins: Vec::new(),
            menu: None,
            help: false,
            mode: false,
            quit_armed: None,
            picker: theme::first_run().then(theme::layout),
            start_dir: std::env::current_dir().ok(),
            sel: None,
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
            finder,
            open_as: How::Edit,
            preview: None,
            tiling: false,
            widgets: Vec::new(),
            tabs: vec![Tab::default()],
            tab: 0,
            floats: HashMap::new(),
            split_next: None,
            panes: Vec::new(),
            dividers: Vec::new(),
            resizing: None,
        };
        d.toast_for(
            format!("{}  tuidesk keys    then ?  all of them", cmd_label()),
            Duration::from_secs(6),
        );
        if theme::tiling() {
            d.switch_mode(true);
        }
        d
    }

    /// The space for windows: above the dock, or below the tiling bar.
    fn desktop(&self) -> Rect {
        if self.tiling {
            Rect {
                y: self.area.y + 1,
                height: self.area.height.saturating_sub(1),
                ..self.area
            }
        } else {
            Rect {
                height: self.area.height.saturating_sub(DOCK_H),
                ..self.area
            }
        }
    }

    fn focused(&self) -> Option<usize> {
        if self.tiling {
            let id = self.tabs[self.tab].focus?;
            return self.wins.iter().position(|w| w.id == id);
        }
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
        self.wins
            .iter()
            .any(|w| w.born.elapsed().as_secs_f32() * 1000.0 < OPEN_MS + 20.0)
            || self
                .menu
                .as_ref()
                .is_some_and(|m| m.opened.elapsed().as_secs_f32() * 1000.0 < MENU_MS + 20.0)
    }

    // --------------------------------------------------------- windows --

    /// Where window number `n` floats when it has no place yet: cascaded.
    fn float_rect(&self, n: usize) -> Rect {
        let d = Rect {
            height: self.area.height.saturating_sub(DOCK_H),
            ..self.area
        };
        let (w, h) = (88.min(d.width), 26.min(d.height));
        let off = (n % 8) as u16;
        let x = (6 + off * 3).min(d.width.saturating_sub(w));
        let y = (1 + off).min(d.height.saturating_sub(h));
        Rect::new(x, y, w, h)
    }

    fn spawn(&mut self, app: AppEntry) {
        self.menu = None;
        let rect = if self.tiling {
            self.panes
                .iter()
                .find(|(id, _)| Some(*id) == self.tabs[self.tab].focus)
                .map_or(self.desktop(), |p| p.1)
        } else {
            self.float_rect(self.next_id)
        };
        // new terminals open where the focused one is working, else where
        // tuidesk was started
        let cwd = self
            .focused()
            .and_then(|i| self.wins[i].cwd())
            .or_else(|| self.start_dir.clone());
        match Win::spawn(&app, rect, self.next_id, self.tx.clone(), cwd.as_deref()) {
            Ok(win) => {
                let id = win.id;
                self.next_id += 1;
                self.wins.push(win);
                if self.tiling {
                    let side = self.split_next.take();
                    self.add_pane(id, side);
                }
            }
            Err(e) => self.toast(format!("{}: {e}", app.name)),
        }
        self.split_next = None;
    }

    // ---------------------------------------------------------- tiling --

    /// Switch between the desktop and tiling mode, keeping every app running.
    fn switch_mode(&mut self, tiling: bool) {
        if tiling == self.tiling {
            return;
        }
        self.drag = None;
        self.snap = None;
        self.captured = None;
        self.resizing = None;
        if tiling {
            let top = self.focused().map(|i| self.wins[i].id);
            for w in &mut self.wins {
                self.floats.insert(w.id, w.restore.take().unwrap_or(w.rect));
                w.minimized = false;
            }
            self.tiling = true;
            let placed: HashSet<usize> = self.tabs.iter().flat_map(Tab::leaves).collect();
            let mut new: Vec<usize> = self
                .wins
                .iter()
                .map(|w| w.id)
                .filter(|id| !placed.contains(id))
                .collect();
            // the window that was on top becomes the main pane
            if let Some(pos) = top.and_then(|t| new.iter().position(|&id| id == t)) {
                let id = new.remove(pos);
                new.insert(0, id);
            }
            let tab = &mut self.tabs[self.tab];
            if tab.root.is_none() && !new.is_empty() {
                tab.root = tiles::preset(tab.layout.unwrap_or(0), &new);
                tab.focus = new.first().copied();
            } else {
                for id in new {
                    self.add_pane(id, None);
                }
            }
            if self.wins.is_empty() {
                self.spawn(AppEntry::terminal());
            }
            self.relayout();
        } else {
            let top = self.focused().map(|i| self.wins[i].id);
            self.tiling = false;
            for n in 0..self.wins.len() {
                let id = self.wins[n].id;
                let r = self
                    .floats
                    .remove(&id)
                    .unwrap_or_else(|| self.float_rect(id));
                self.wins[n].set_rect(r);
            }
            if let Some(i) = top.and_then(|t| self.wins.iter().position(|w| w.id == t)) {
                self.raise(i);
            }
            self.set_area(self.area);
        }
    }

    /// Put window `id` in the current tab, next to the focused pane:
    /// `side` splits it side by side or stacked, None follows the layout.
    fn add_pane(&mut self, id: usize, side: Option<bool>) {
        let focus_rect = self
            .panes
            .iter()
            .find(|(p, _)| Some(*p) == self.tabs[self.tab].focus)
            .map(|p| p.1);
        let tab = &mut self.tabs[self.tab];
        tab.zoom = false;
        if side.is_some() {
            tab.layout = None; // an explicit split shapes the tree by hand
        }
        if let (Some(kind), Some(_)) = (tab.layout, &tab.root) {
            // presets keep their shape: the new pane joins the stack
            let mut ids = tab.leaves();
            ids.push(id);
            tab.root = tiles::preset(kind, &ids);
        } else if let Some(root) = &mut tab.root {
            let at = tab
                .focus
                .filter(|f| root.contains(*f))
                .unwrap_or_else(|| root.leaves()[0]);
            // split along the longer side; a cell is about twice as tall as wide
            let side = side.unwrap_or_else(|| focus_rect.is_none_or(|r| r.width >= r.height * 2));
            root.split(at, id, side);
        } else {
            tab.root = Some(Node::Leaf(id));
        }
        tab.focus = Some(id);
        self.relayout();
    }

    fn close_pane(&mut self, id: usize) {
        self.wins.retain(|w| w.id != id);
        self.widgets.retain(|w| w.id != id);
        self.sync_tiles();
    }

    fn add_widget(&mut self, kind: widgets::Kind) {
        self.menu = None;
        let id = self.next_id;
        self.next_id += 1;
        self.widgets.push(Widget { id, kind });
        self.add_pane(id, None);
    }

    /// Icon and name of a pane: an app window or a widget.
    fn pane_name(&self, id: usize) -> Option<(String, String)> {
        if let Some(w) = self.wins.iter().find(|w| w.id == id) {
            return Some((w.icon().to_string(), w.name.clone()));
        }
        self.widgets
            .iter()
            .find(|w| w.id == id)
            .map(|w| (w.kind.icon().to_string(), w.kind.name().to_string()))
    }

    /// Drop closed windows from the tabs and empty tabs, then lay out again.
    fn sync_tiles(&mut self) {
        let live: HashSet<usize> = self
            .wins
            .iter()
            .map(|w| w.id)
            .chain(self.widgets.iter().map(|w| w.id))
            .collect();
        for tab in &mut self.tabs {
            tab.retain(&live);
        }
        if self.tabs.len() > 1 {
            let mut i = 0;
            while i < self.tabs.len() && self.tabs.len() > 1 {
                if self.tabs[i].root.is_none() {
                    self.tabs.remove(i);
                    if self.tab > i || self.tab == self.tabs.len() {
                        self.tab = self.tab.saturating_sub(1);
                    }
                } else {
                    i += 1;
                }
            }
        }
        self.relayout();
    }

    fn relayout(&mut self) {
        let d = self.desktop();
        self.panes.clear();
        self.dividers.clear();
        let tab = &self.tabs[self.tab];
        match (&tab.root, tab.focus) {
            (Some(_), Some(f)) if tab.zoom => self.panes.push((f, d)),
            (Some(root), _) => root.layout(d, &mut self.panes, &mut self.dividers, &mut Vec::new()),
            _ => {}
        }
        for &(id, r) in &self.panes {
            if let Some(w) = self.wins.iter_mut().find(|w| w.id == id)
                && w.rect != r
            {
                w.set_rect(r);
            }
        }
    }

    fn focus_pane(&mut self, id: usize) {
        if let Some(ti) = self.tabs.iter().position(|t| t.leaves().contains(&id)) {
            self.tab = ti;
            let tab = &mut self.tabs[ti];
            if tab.zoom && tab.focus != Some(id) {
                tab.zoom = false;
            }
            tab.focus = Some(id);
            self.urgent.remove(&id);
            self.relayout();
        }
    }

    fn focus_dir(&mut self, dir: Dir) {
        let Some(f) = self.tabs[self.tab].focus else {
            return;
        };
        if let Some(id) = tiles::neighbour(&self.panes, f, dir) {
            self.focus_pane(id);
        }
    }

    fn swap_dir(&mut self, dir: Dir) {
        let Some(f) = self.tabs[self.tab].focus else {
            return;
        };
        if let Some(other) = tiles::neighbour(&self.panes, f, dir) {
            if let Some(root) = &mut self.tabs[self.tab].root {
                root.swap(f, other);
            }
            self.relayout();
        }
    }

    fn nudge(&mut self, dir: Dir) {
        let tab = &mut self.tabs[self.tab];
        let (Some(f), Some(root)) = (tab.focus, &mut tab.root) else {
            return;
        };
        let (side, delta) = match dir {
            Dir::Left => (true, -0.05),
            Dir::Right => (true, 0.05),
            Dir::Up => (false, -0.05),
            Dir::Down => (false, 0.05),
        };
        if root.nudge(f, side, delta) {
            tab.layout = None;
            self.relayout();
        }
    }

    fn set_layout(&mut self, kind: usize) {
        let tab = &mut self.tabs[self.tab];
        let mut ids = tab.leaves();
        // the focused pane becomes the main one
        if let Some(pos) = tab.focus.and_then(|f| ids.iter().position(|&id| id == f)) {
            let id = ids.remove(pos);
            ids.insert(0, id);
        }
        tab.layout = Some(kind % LAYOUTS.len());
        tab.zoom = false;
        tab.root = tiles::preset(kind, &ids);
        theme::set_layout(kind, true);
        self.relayout();
        self.toast(format!(
            "{}  {} layout",
            icon("◫", "\u{f009}"),
            LAYOUTS[kind % LAYOUTS.len()]
        ));
    }

    fn new_tab(&mut self) {
        self.new_tab_with(AppEntry::terminal());
    }

    /// Switch between tiling and the desktop. From the launcher the choice is
    /// remembered for next time; from the keyboard it lasts this session.
    fn toggle_mode(&mut self, remember: bool) {
        let on = !self.tiling;
        self.switch_mode(on);
        theme::set_tiling(on, remember);
        self.toast(if on {
            format!("Tiling mode    {}  keys", cmd_label())
        } else {
            format!("Desktop mode    {}  keys", cmd_label())
        });
    }

    /// The first-run choice: one of the layouts, or the floating desktop.
    fn pick(&mut self, i: usize) {
        self.picker = None;
        if i >= LAYOUTS.len() {
            self.switch_mode(false);
            theme::set_tiling(false, true);
            self.toast(format!("Desktop mode    {}  keys", cmd_label()));
        } else {
            self.switch_mode(true);
            theme::set_tiling(true, false);
            self.set_layout(i);
            self.toast_for(
                format!(
                    "{} layout    {cmd} ⏎  new pane    {cmd} ?  all keys",
                    LAYOUTS[i],
                    cmd = cmd_label()
                ),
                Duration::from_secs(6),
            );
        }
    }

    fn new_tab_with(&mut self, app: AppEntry) {
        self.tabs.push(Tab::default());
        self.tab = self.tabs.len() - 1;
        self.relayout();
        self.spawn(app);
    }

    fn go_tab(&mut self, i: usize) {
        if i < self.tabs.len() {
            self.tab = i;
            if let Some(f) = self.tabs[i].focus {
                self.urgent.remove(&f);
            }
            self.relayout();
        }
    }

    /// A key in tuidesk mode, tiling. Moving around keeps the mode on.
    fn tile_cmd(&mut self, k: &KeyEvent) -> Cmd {
        let shift = k.modifiers.contains(KeyModifiers::SHIFT);
        let dir = |code: KeyCode| match code {
            KeyCode::Left | KeyCode::Char('h' | 'H') => Some(Dir::Left),
            KeyCode::Down | KeyCode::Char('j' | 'J') => Some(Dir::Down),
            KeyCode::Up | KeyCode::Char('k' | 'K') => Some(Dir::Up),
            KeyCode::Right | KeyCode::Char('l' | 'L') => Some(Dir::Right),
            _ => None,
        };
        match k.code {
            KeyCode::Char(' ' | 's' | 'S' | 'f' | 'F') => self.open_menu(""),
            KeyCode::Char('?' | '/') => {
                self.help = true;
                self.toast = None;
                return Cmd::Stay;
            }
            KeyCode::Char('q' | 'Q') => self.quit = true,
            KeyCode::Char('d' | 'D') => self.toggle_mode(false),
            KeyCode::Enter => self.spawn(AppEntry::terminal()),
            KeyCode::Char('v' | 'V' | '\\' | '|') => self.run(Action::Split(true)),
            KeyCode::Char('-' | '_') => self.run(Action::Split(false)),
            KeyCode::Char('x' | 'X' | 'w' | 'W') => self.close_focused(),
            KeyCode::Char('t' | 'T') => self.new_tab(),
            KeyCode::Char('z' | 'Z') => {
                let tab = &mut self.tabs[self.tab];
                tab.zoom = !tab.zoom && tab.focus.is_some();
                self.relayout();
                return Cmd::Stay;
            }
            KeyCode::Char('=') => {
                if let Some(root) = &mut self.tabs[self.tab].root {
                    root.even();
                }
                self.relayout();
                return Cmd::Stay;
            }
            KeyCode::Char('n' | 'N') | KeyCode::Tab => {
                self.cycle_pane(1);
                return Cmd::Stay;
            }
            KeyCode::Char('p' | 'P') | KeyCode::BackTab => {
                self.cycle_pane(-1);
                return Cmd::Stay;
            }
            KeyCode::Char('g') => {
                self.set_layout(self.tabs[self.tab].layout.map_or(0, |l| l + 1));
                return Cmd::Stay;
            }
            KeyCode::Char('G') => {
                let n = LAYOUTS.len();
                self.set_layout(self.tabs[self.tab].layout.map_or(0, |l| l + n - 1));
                return Cmd::Stay;
            }
            KeyCode::Char('[') => {
                self.go_tab((self.tab + self.tabs.len() - 1) % self.tabs.len());
                return Cmd::Stay;
            }
            KeyCode::Char(']') => {
                self.go_tab((self.tab + 1) % self.tabs.len());
                return Cmd::Stay;
            }
            KeyCode::Char(ch @ '1'..='9') => {
                self.go_tab(ch as usize - '1' as usize);
                return Cmd::Stay;
            }
            // H J K L swap with the pane that way
            KeyCode::Char('H' | 'J' | 'K' | 'L') => {
                self.swap_dir(dir(k.code).unwrap());
                return Cmd::Stay;
            }
            // h j k l and arrows move the focus; Shift+arrows the border
            code => {
                let Some(d) = dir(code) else {
                    return Cmd::Unbound;
                };
                if shift && !matches!(code, KeyCode::Char(_)) {
                    self.nudge(d);
                } else {
                    self.focus_dir(d);
                }
                return Cmd::Stay;
            }
        }
        Cmd::Done
    }

    /// Focus the next (or previous) pane of the tab.
    fn cycle_pane(&mut self, step: isize) {
        let ids = self.tabs[self.tab].leaves();
        if let Some(pos) = self.tabs[self.tab]
            .focus
            .and_then(|f| ids.iter().position(|&id| id == f))
        {
            let n = ids.len() as isize;
            self.focus_pane(ids[((pos as isize + step).rem_euclid(n)) as usize]);
        }
    }

    fn close_focused(&mut self) {
        if self.tiling {
            if let Some(id) = self.tabs[self.tab].focus {
                self.close_pane(id);
            }
            return;
        }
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
        if let Some(i) = self.focused()
            && let Some(old) = self.wins[i].restore.take()
        {
            self.wins[i].set_rect(old);
            return true;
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
        (
            Rect::new(d.x, d.y, lw, d.height),
            Rect::new(d.x + lw, d.y, d.width - lw, d.height),
        )
    }

    /// Arrange all visible windows in a grid.
    fn tile(&mut self) {
        let d = self.desktop();
        let vis: Vec<usize> = (0..self.wins.len())
            .filter(|&i| !self.wins[i].minimized)
            .collect();
        let n = vis.len() as u16;
        if n == 0 {
            return;
        }
        let cols = (n as f32).sqrt().ceil() as u16;
        let rows = n.div_ceil(cols);
        for (k, &i) in vis.iter().enumerate() {
            let (cx, cy) = (k as u16 % cols, k as u16 / cols);
            // the last row may have fewer windows: let them share its width
            let in_row = if cy == rows - 1 {
                n - cols * (rows - 1)
            } else {
                cols
            };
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
        self.wins
            .retain_mut(|w| !matches!(w.child.try_wait(), Ok(Some(_))));
        let mut changed = before != self.wins.len();
        // `exit` in the last shell leaves tuidesk too, as in tmux
        if before > 0 && self.wins.is_empty() {
            self.quit = true;
        }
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
        if self.tiling {
            self.relayout();
            return;
        }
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
        self.menu = Some(Menu {
            query: query.into(),
            sel: 0,
            scroll: 0,
            opened: Instant::now(),
        });
        self.finder.refresh();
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
                keywords: app_keywords(a),
                accent: acc[i % acc.len()],
                action: Action::Launch(i),
                group: Group::Apps,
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
                group: Group::Windows,
            });
        }
        let cmd = cmd_label();
        let key = |k: &str| format!("{cmd} {k}");
        let mut add = |glyph: &str,
                       label: String,
                       hint: &str,
                       keywords: &str,
                       accent: Rgb,
                       action: Action| {
            items.push(Item {
                glyph: glyph.into(),
                label,
                hint: hint.into(),
                keywords: keywords.into(),
                accent,
                action,
                group: Group::Settings,
            });
        };
        if self.tiling {
            add(
                icon("◫", "\u{f0db}"),
                "Split side by side".into(),
                &key("v"),
                "pane vertical new terminal",
                t.green,
                Action::Split(true),
            );
            add(
                icon("◫", "\u{f0db}"),
                "Split stacked".into(),
                &key("-"),
                "pane horizontal new terminal",
                t.green,
                Action::Split(false),
            );
            add(
                icon("+", "\u{f067}"),
                "New tab".into(),
                &key("t"),
                "workspace",
                t.teal,
                Action::NewTab,
            );
            for kind in widgets::Kind::ALL {
                let words = "widget pane time date cpu memory ram load uptime system monitor";
                add(
                    kind.icon(),
                    format!("{} widget", kind.name()),
                    "widget",
                    words,
                    t.lavender,
                    Action::AddWidget(kind),
                );
            }
            let current = self.tabs[self.tab].layout;
            for (i, name) in LAYOUTS.iter().enumerate() {
                if Some(i) != current {
                    add(
                        icon("⊞", "\u{f009}"),
                        format!("Layout: {name}"),
                        "layout",
                        "arrange tile",
                        t.sapphire,
                        Action::Layout(i),
                    );
                }
            }
            add(
                icon("◩", "\u{f108}"),
                "Desktop mode".into(),
                &key("d"),
                "floating windows wallpaper",
                t.peach,
                Action::Mode,
            );
        } else {
            add(
                icon("⊞", "\u{f00a}"),
                "Tile windows".into(),
                &key("g"),
                "grid arrange layout",
                t.green,
                Action::Tile,
            );
            add(
                icon("◫", "\u{f0db}"),
                "Tiling mode".into(),
                &key("d"),
                "terminal split panes tabs layouts tmux",
                t.peach,
                Action::Mode,
            );
        }
        for (i, flavour) in THEMES.iter().enumerate() {
            if i != theme::theme_index() {
                add(
                    icon("◕", "\u{e22b}"),
                    format!("Theme: {}", flavour.name),
                    "theme",
                    "catppuccin colours colors flavour",
                    flavour.mauve,
                    Action::Theme(i),
                );
            }
        }
        for (i, wp) in WALLPAPERS.iter().enumerate() {
            if i != theme::wallpaper() && !self.tiling {
                add(
                    icon("◩", "\u{f03e}"),
                    format!("Wallpaper: {wp}"),
                    "wallpaper",
                    "background desktop",
                    t.peach,
                    Action::Wallpaper(i),
                );
            }
        }
        if !self.tiling {
            let widget = if theme::widget() {
                "Hide clock widget"
            } else {
                "Show clock widget"
            };
            add(
                icon("◔", "\u{f017}"),
                widget.into(),
                "widget",
                "time date system",
                t.lavender,
                Action::Widget,
            );
        }
        let caps = if theme::round_caps() {
            "Plain font mode"
        } else {
            "Nerd Font mode (icons, round ends)"
        };
        add(
            icon("◉", "\u{f031}"),
            caps.into(),
            "font",
            "jetbrains mono nerd font icons pills",
            t.flamingo,
            Action::RoundCaps,
        );
        add(
            icon("≡", "\u{f013}"),
            "Edit settings".into(),
            "settings.conf",
            "config preferences file",
            t.overlay2,
            Action::EditConfig("settings.conf"),
        );
        add(
            icon("≡", "\u{f013}"),
            "Edit apps".into(),
            "apps.conf",
            "config launcher programs file",
            t.overlay2,
            Action::EditConfig("apps.conf"),
        );
        add(
            icon("?", "\u{f11c}"),
            "Keyboard shortcuts".into(),
            &key("?"),
            "help keys",
            t.blue,
            Action::Help,
        );
        add(
            icon("⏻", "\u{f011}"),
            "Quit tuidesk".into(),
            &key("q"),
            "exit",
            t.red,
            Action::Quit,
        );
        items
    }

    /// Items matching the query with highlighted positions, in sections:
    /// apps, windows, files, then actions and settings.
    fn filtered(&self) -> Vec<(Item, Vec<usize>)> {
        let q = self.menu.as_ref().map(|m| m.query.trim()).unwrap_or("");
        let mut scored: Vec<(i32, usize, Item, Vec<usize>)> = self
            .all_items()
            .into_iter()
            .enumerate()
            .filter_map(|(order, it)| {
                if let Some((s, idx)) = fuzzy(q, &it.label) {
                    Some((s, order, it, idx))
                } else {
                    // keywords count only as words starting with the query:
                    // fuzzy letters across them match far too much
                    let ql = q.to_lowercase();
                    let hit = !ql.is_empty()
                        && it
                            .keywords
                            .to_lowercase()
                            .split(|c: char| !c.is_alphanumeric())
                            .any(|w| w.starts_with(&ql));
                    (hit || q.is_empty()).then(|| (-15, order, it, Vec::new()))
                }
            })
            .collect();
        if q.is_empty() {
            return scored
                .into_iter()
                .map(|(_, _, it, idx)| (it, idx))
                .collect();
        }
        scored.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
        // files, ranked by fzf
        let t = th();
        for (rank, rel) in self.finder.results().into_iter().enumerate() {
            let (dir, name) = rel
                .rsplit_once('/')
                .map_or(("~", rel.as_str()), |(d, n)| (d, n));
            let idx = fuzzy(q, name).map(|m| m.1).unwrap_or_default();
            let item = Item {
                glyph: file_icon(name).to_string(),
                label: name.to_string(),
                hint: if dir == "~" {
                    "~".into()
                } else {
                    format!("~/{dir}")
                },
                keywords: rel.clone(),
                accent: t.overlay2,
                action: Action::OpenFile(rel.clone()),
                group: Group::Files,
            };
            scored.push((0, 10_000 + rank, item, idx));
        }
        let cap = |g: Group| match g {
            Group::Apps | Group::Windows => 5,
            Group::Files => find::MAX_RESULTS,
            Group::Settings => 6,
        };
        let mut out: Vec<(Item, Vec<usize>)> = Vec::new();
        for g in [Group::Apps, Group::Windows, Group::Files, Group::Settings] {
            out.extend(
                scored
                    .iter()
                    .filter(|e| e.2.group == g)
                    .take(cap(g))
                    .map(|(_, _, it, idx)| (it.clone(), idx.clone())),
            );
        }
        out
    }

    /// Open a file in the editor or the viewer, here or in a new tab.
    fn open_file(&mut self, path: std::path::PathBuf, how: How) {
        let name = path
            .file_name()
            .map_or("file".into(), |n| n.to_string_lossy().into_owned());
        let file = path.to_string_lossy().into_owned();
        let cmd = if how == How::View {
            let exe = std::env::current_exe()
                .map_or("tuidesk".into(), |e| e.to_string_lossy().into_owned());
            vec![exe, "view".into(), file.clone()]
        } else {
            editor_command(&file)
        };
        let app = AppEntry {
            name,
            glyph: file_icon(&file).into(),
            nerd: icon("≡", "\u{f15c}").into(),
            cmd,
        };
        if how == How::NewTab && self.tiling {
            self.new_tab_with(app);
        } else {
            self.spawn(app);
        }
    }

    fn run(&mut self, action: Action) {
        self.menu = None;
        let how = std::mem::replace(&mut self.open_as, How::Edit);
        match action {
            Action::Launch(i) => {
                if let Some(app) = self.apps.get(i).cloned() {
                    if how == How::NewTab && self.tiling {
                        self.new_tab_with(app);
                    } else {
                        self.spawn(app);
                    }
                }
            }
            Action::OpenFile(rel) => {
                let path = self.finder.path(&rel);
                self.open_file(path, how);
            }
            Action::EditConfig(name) => {
                if let Some(dir) = apps::config_dir() {
                    let path = dir.join(name);
                    if name == "apps.conf" && !path.exists() {
                        let _ = std::fs::create_dir_all(&dir);
                        let _ = std::fs::write(&path, apps::template(&self.apps));
                    }
                    self.open_file(
                        path,
                        if how == How::View {
                            How::View
                        } else {
                            How::Edit
                        },
                    );
                }
            }
            Action::Focus(id) => {
                if self.tiling {
                    self.focus_pane(id);
                } else if let Some(i) = self.wins.iter().position(|w| w.id == id) {
                    self.raise(i);
                }
            }
            Action::Theme(i) => {
                theme::set_theme(i);
                let _ = tools::write_micro_theme();
                self.toast(format!(
                    "{}  Catppuccin {}",
                    icon("◕", "\u{e22b}"),
                    th().name
                ));
            }
            Action::Wallpaper(i) => theme::set_wallpaper(i),
            Action::Widget => theme::toggle_widget(),
            Action::RoundCaps => {
                theme::toggle_round_caps();
                if theme::round_caps() {
                    self.toast_for(
                        "Needs a Nerd Font:  run  tuidesk --window",
                        Duration::from_secs(5),
                    );
                }
            }
            Action::Tile => self.tile(),
            Action::Help => self.help = true,
            Action::Quit => self.quit = true,
            Action::Mode => self.toggle_mode(true),
            Action::Layout(i) => self.set_layout(i),
            Action::Split(side) => {
                self.split_next = Some(side);
                self.spawn(AppEntry::terminal());
            }
            Action::NewTab => self.new_tab(),
            Action::AddWidget(kind) => self.add_widget(kind),
        }
    }

    fn menu_move(&mut self, delta: i32) {
        let n = self.filtered().len();
        if let Some(m) = &mut self.menu
            && n > 0
        {
            m.sel = (m.sel as i32 + delta).rem_euclid(n as i32) as usize;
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

        if self.sel.as_ref().is_some_and(|s| !s.dragging) {
            self.sel = None;
        }

        if let Some(sel) = self.picker {
            let n = LAYOUTS.len() + 1;
            match k.code {
                KeyCode::Left
                | KeyCode::Up
                | KeyCode::BackTab
                | KeyCode::Char('h')
                | KeyCode::Char('k') => self.picker = Some((sel + n - 1) % n),
                KeyCode::Right
                | KeyCode::Down
                | KeyCode::Tab
                | KeyCode::Char('l')
                | KeyCode::Char('j') => self.picker = Some((sel + 1) % n),
                KeyCode::Char(c @ '1'..='6') => self.pick(c as usize - '1' as usize),
                KeyCode::Enter | KeyCode::Char(' ') => self.pick(sel),
                KeyCode::Esc => self.pick(theme::layout()),
                _ => {}
            }
            return;
        }

        // tuidesk mode: plain keys are commands. Moving around keeps it on;
        // anything else runs and ends it. The command key again sends it
        // to the app.
        if self.mode || self.help {
            self.help = false;
            if is_command_key(&k) {
                self.mode = false;
                self.send_key(&k);
            } else if k.code == KeyCode::Esc {
                self.mode = false;
            } else {
                self.mode = self.command(&k) == Cmd::Stay;
            }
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
                    self.open_as = if alt { How::View } else { How::Edit };
                    let sel = self.menu.as_ref().unwrap().sel;
                    if let Some((it, _)) = self.filtered().into_iter().nth(sel) {
                        self.run(it.action);
                    }
                    self.open_as = How::Edit;
                }
                KeyCode::Char('t') if ctrl => {
                    self.open_as = How::NewTab;
                    let sel = self.menu.as_ref().unwrap().sel;
                    if let Some((it, _)) = self.filtered().into_iter().nth(sel) {
                        self.run(it.action);
                    }
                    self.open_as = How::Edit;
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

        if is_command_key(&k) {
            self.mode = true;
            // the bar says it all; a hint toast would only sit under it
            self.toast = None;
            // F1 opens the whole map at once
            self.help = k.code == KeyCode::F(1);
            return;
        }

        // Ctrl+Q twice quits, except in full-screen apps (micro, vim, htop),
        // which get Ctrl+Q as usual; a shell has no use for it.
        let ctrl_q = ctrl && !alt && matches!(k.code, KeyCode::Char('q' | 'Q'));
        // Keys that type nothing (a modifier on its own, media keys) neither
        // count nor cancel.
        let typed = !matches!(
            k.code,
            KeyCode::Modifier(_)
                | KeyCode::Media(_)
                | KeyCode::Null
                | KeyCode::CapsLock
                | KeyCode::NumLock
                | KeyCode::ScrollLock
        );
        if !typed {
            return;
        }
        let armed = self.quit_armed.take();
        if ctrl_q && !self.full_screen_app() {
            if armed.is_some_and(|t| t.elapsed() < Duration::from_secs(2)) {
                self.quit = true;
            } else {
                self.quit_armed = Some(Instant::now());
                self.toast_for("Ctrl+Q again to quit tuidesk", Duration::from_secs(2));
            }
            return;
        }
        if alt && self.alt_key(&k) {
            return;
        }

        if self.tiling && self.focused().is_none() && self.tabs[self.tab].focus.is_some() {
            return; // a widget pane has focus: nothing to type into
        }
        match self.focused() {
            Some(i) => {
                // Shift+PgUp/PgDn (or Alt) page through the history
                let page = self.wins[i].rows().saturating_sub(1).max(1) as isize;
                let scroll = match k.code {
                    KeyCode::PageUp if shift || alt => Some(page),
                    KeyCode::PageDown if shift || alt => Some(-page),
                    _ => None,
                };
                if let Some(lines) = scroll
                    && self.wins[i].scroll_by(lines)
                {
                    return;
                }
                if let Some(all) = self.vim_quit(i, &k) {
                    if !all {
                        self.close_focused();
                    }
                    // like vim: :q on the last window leaves too
                    if all || self.wins.is_empty() {
                        self.quit = true;
                    }
                    return;
                }
                self.send_key(&k);
            }
            // empty desktop: typing starts a search
            None => match k.code {
                KeyCode::Char(ch) if !ctrl && !alt && ch != ' ' => self.open_menu(&ch.to_string()),
                _ => self.open_menu(""),
            },
        }
    }

    /// vim's `:q` (close this pane) or `:qa` (quit tuidesk), typed at a shell
    /// prompt and ended with Enter: Some(all). Elsewhere (vim, ghci, any
    /// program the shell started) the keys go to the app as usual.
    fn vim_quit(&mut self, i: usize, k: &KeyEvent) -> Option<bool> {
        let w = &mut self.wins[i];
        // Keys typed into a program the shell started (revu, less, vim...)
        // are not part of the next prompt's line: start over each time.
        if !w.at_shell() {
            w.typed.clear();
            w.typed_plain = true;
            return None;
        }
        let plain = !k
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        match k.code {
            KeyCode::Enter if plain => {
                let line = std::mem::take(&mut w.typed);
                if !std::mem::replace(&mut w.typed_plain, true) {
                    return None;
                }
                let all = match line.trim() {
                    ":q" | ":q!" | ":quit" | ":wq" | ":x" => false,
                    ":qa" | ":qa!" | ":qall" | ":quitall" | ":wqa" | ":xa" => true,
                    _ => return None,
                };
                Some(all)
            }
            KeyCode::Char(c) if plain => {
                w.typed.push(c);
                if w.typed.len() > 12 {
                    w.typed_plain = false;
                }
                None
            }
            KeyCode::Backspace if plain => {
                w.typed.pop();
                None
            }
            // Ctrl+C and Ctrl+U start the line over
            KeyCode::Char('c' | 'u') if !plain => {
                w.typed.clear();
                w.typed_plain = true;
                None
            }
            _ => {
                w.typed_plain = false;
                None
            }
        }
    }

    /// Whether the focused app has the whole screen (an editor, a pager, htop).
    fn full_screen_app(&self) -> bool {
        self.focused().is_some_and(|i| {
            self.wins[i]
                .parser
                .lock()
                .unwrap()
                .screen()
                .alternate_screen()
        })
    }

    /// Send a key to the focused app, back at the bottom of its output.
    fn send_key(&mut self, k: &KeyEvent) {
        let Some(i) = self.focused() else { return };
        let w = &mut self.wins[i];
        w.scroll_to_bottom();
        let app_cursor = w.parser.lock().unwrap().screen().application_cursor();
        w.send(&key_bytes(k, app_cursor));
    }

    /// A key in tuidesk mode (pressed alone after Ctrl+G, or with Alt).
    /// Ctrl is ignored, so Ctrl+G Ctrl+S works like Ctrl+G S.
    fn command(&mut self, k: &KeyEvent) -> Cmd {
        let mut k = *k;
        k.modifiers
            .remove(KeyModifiers::CONTROL | KeyModifiers::ALT);
        if let KeyCode::Char(c) = k.code {
            if k.modifiers.contains(KeyModifiers::SHIFT) {
                k.code = KeyCode::Char(c.to_ascii_uppercase());
            } else if c.is_ascii_uppercase() {
                k.modifiers.insert(KeyModifiers::SHIFT);
            }
        }
        if self.tiling {
            self.tile_cmd(&k)
        } else {
            self.desk_cmd(&k)
        }
    }

    /// Alt+key: the same as in tuidesk mode, except the Alt+letters shells
    /// use (word moves and edits), which go to the app. Returns false for
    /// keys it leaves to the app.
    fn alt_key(&mut self, k: &KeyEvent) -> bool {
        let shift = k.modifiers.contains(KeyModifiers::SHIFT);
        if let KeyCode::Char(c) = k.code
            && !shift
            && !c.is_ascii_uppercase()
            && (READLINE_ALT.contains(c) || (self.tiling && "hjk".contains(c)))
        {
            return false;
        }
        self.command(k) != Cmd::Unbound
    }

    /// A key in tuidesk mode, desktop.
    fn desk_cmd(&mut self, k: &KeyEvent) -> Cmd {
        let shift = k.modifiers.contains(KeyModifiers::SHIFT);
        let d = self.desktop();
        let (left, right) = self.halves();
        match k.code {
            KeyCode::Char(' ' | 's' | 'S' | 'f' | 'F') => self.open_menu(""),
            KeyCode::Char('?' | '/') => {
                self.help = true;
                self.toast = None;
                return Cmd::Stay;
            }
            KeyCode::Char('q' | 'Q') => self.quit = true,
            KeyCode::Char('d' | 'D') => self.toggle_mode(false),
            KeyCode::Enter => self.spawn(AppEntry::terminal()),
            KeyCode::Char('x' | 'X' | 'w' | 'W') => self.close_focused(),
            KeyCode::Char('n' | 'N') | KeyCode::Tab => {
                self.cycle();
                return Cmd::Stay;
            }
            KeyCode::Char('z' | 'Z' | 'k' | 'K') => {
                self.toggle_max();
                return Cmd::Stay;
            }
            KeyCode::Char('H') => {
                self.place_focused(left);
                return Cmd::Stay;
            }
            KeyCode::Char('L') => {
                self.place_focused(right);
                return Cmd::Stay;
            }
            KeyCode::Char('g' | 'G') => {
                self.tile();
                return Cmd::Stay;
            }
            KeyCode::Char('m' | 'M') => {
                if let Some(i) = self.focused() {
                    self.wins[i].minimized = true;
                }
                return Cmd::Stay;
            }
            KeyCode::Char('j' | 'J') => {
                if !self.unplace_focused()
                    && let Some(i) = self.focused()
                {
                    self.wins[i].minimized = true;
                }
                return Cmd::Stay;
            }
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
                        r.width = (r.width as i32 + dx).clamp(MIN_W as i32, (d.width - r.x) as i32)
                            as u16;
                        r.height = (r.height as i32 + dy)
                            .clamp(MIN_H as i32, (d.height - r.y) as i32)
                            as u16;
                    } else {
                        r.x = (r.x as i32 + dx).clamp(0, (d.width - r.width) as i32) as u16;
                        r.y = (r.y as i32 + dy).clamp(0, (d.height - r.height) as i32) as u16;
                    }
                    w.restore = None;
                    w.set_rect(r);
                }
                return Cmd::Stay;
            }
            _ => return Cmd::Unbound,
        }
        Cmd::Done
    }

    fn on_paste(&mut self, text: &str) {
        if let Some(m) = &mut self.menu {
            m.query.push_str(text.lines().next().unwrap_or(""));
            return;
        }
        if let Some(i) = self.focused() {
            self.wins[i].typed_plain = false;
            let bracketed = self.wins[i]
                .parser
                .lock()
                .unwrap()
                .screen()
                .bracketed_paste();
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

        if self.picker.is_some() {
            if let Some(&(_, i)) = self.hits.picks.iter().find(|(r, _)| r.contains(p)) {
                match m.kind {
                    MouseEventKind::Down(_) => self.pick(i),
                    MouseEventKind::Moved => self.picker = Some(i),
                    _ => {}
                }
            }
            return;
        }

        if matches!(m.kind, MouseEventKind::Down(_)) {
            self.mode = false;
        }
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
        if self.sel.as_ref().is_some_and(|s| s.dragging) && self.select_mouse(&m, p) {
            return;
        }
        if matches!(m.kind, MouseEventKind::Down(_)) {
            self.sel = None;
        }
        if self.tiling {
            self.tile_mouse(m, p);
            return;
        }

        // Topmost window under the pointer. Shift bypasses the app.
        let under = self
            .wins
            .iter()
            .rposition(|w| !w.minimized && w.rect.contains(p));
        let to_app = under.filter(|&i| {
            !m.modifiers.contains(KeyModifiers::SHIFT)
                && inner_of(self.wins[i].rect).contains(p)
                && self.wins[i].wants_mouse()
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
                    // a press inside an app that doesn't use the mouse starts a selection
                    if self.drag.is_none()
                        && let Some(w) = self.wins.last()
                        && !w.minimized
                        && inner_of(w.rect).contains(p)
                    {
                        self.start_select(w.id, p);
                    }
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
                if let (Some(i), Some(f)) = (to_app, self.focused())
                    && i == f
                {
                    self.wins[i].mouse(&m, false);
                }
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                if let Some(i) = to_app {
                    self.wins[i].mouse(&m, false);
                } else if let Some(i) = under {
                    scroll_keys(&mut self.wins[i], &m);
                }
            }
            _ => {}
        }
    }

    fn tile_mouse(&mut self, m: MouseEvent, p: Position) {
        // dragging a border between panes
        if let Some((path, area, side)) = &self.resizing {
            match m.kind {
                MouseEventKind::Drag(_) => {
                    let ratio = if *side {
                        (p.x.saturating_sub(area.x)) as f32 / area.width.max(1) as f32
                    } else {
                        (p.y.saturating_sub(area.y)) as f32 / area.height.max(1) as f32
                    };
                    let tab = &mut self.tabs[self.tab];
                    if let Some(Node::Split { ratio: r, .. }) =
                        tab.root.as_mut().and_then(|n| n.at_path(path))
                    {
                        *r = ratio.clamp(0.1, 0.9);
                    }
                    tab.layout = None;
                    self.relayout();
                }
                MouseEventKind::Up(_) => self.resizing = None,
                _ => {}
            }
            return;
        }

        let pane = self.panes.iter().find(|(_, r)| r.contains(p)).copied();
        let to_app = pane.filter(|&(id, r)| {
            !m.modifiers.contains(KeyModifiers::SHIFT)
                && inner_of(r).contains(p)
                && self.wins.iter().any(|w| w.id == id && w.wants_mouse())
        });
        match m.kind {
            MouseEventKind::Down(btn) => {
                if btn == MouseButton::Left && p.y == self.area.y {
                    if self.hits.start.contains(p) {
                        self.open_menu("");
                    } else if let Some(&(_, i)) =
                        self.hits.tab_pills.iter().find(|(r, _)| r.contains(p))
                    {
                        self.go_tab(i);
                    } else if self.hits.new_tab.contains(p) {
                        self.new_tab();
                    } else if self.hits.layout.contains(p) {
                        self.set_layout(self.tabs[self.tab].layout.map_or(0, |l| l + 1));
                    }
                    return;
                }
                let Some((id, r)) = pane else { return };
                self.focus_pane(id);
                if btn == MouseButton::Left && p.y == r.y {
                    match title_button(r, p) {
                        Some(0) => self.run(Action::Split(r.width >= r.height * 2)),
                        Some(1) => {
                            let tab = &mut self.tabs[self.tab];
                            tab.zoom = !tab.zoom;
                            self.relayout();
                        }
                        Some(_) => self.close_pane(id),
                        None => {
                            let double = self
                                .last_click
                                .is_some_and(|(t, last)| last == id && t.elapsed() < DOUBLE_CLICK);
                            self.last_click = if double {
                                None
                            } else {
                                Some((Instant::now(), id))
                            };
                            if double {
                                let tab = &mut self.tabs[self.tab];
                                tab.zoom = !tab.zoom;
                                self.relayout();
                            } else if let Some(d) = self.dividers.iter().find(|d| d.hit.contains(p))
                            {
                                self.resizing = Some((d.path.clone(), d.area, d.side));
                            }
                        }
                    }
                    return;
                }
                if btn == MouseButton::Left && !inner_of(r).contains(p) {
                    if let Some(d) = self.dividers.iter().find(|d| d.hit.contains(p)) {
                        self.resizing = Some((d.path.clone(), d.area, d.side));
                    }
                    return;
                }
                if to_app.is_some()
                    && let Some(w) = self.wins.iter_mut().find(|w| w.id == id)
                    && w.mouse(&m, false)
                {
                    self.captured = Some(id);
                } else if btn == MouseButton::Left
                    && inner_of(r).contains(p)
                    && self.wins.iter().any(|w| w.id == id)
                {
                    self.start_select(id, p);
                }
            }
            MouseEventKind::Moved => {
                if let Some((id, _)) =
                    to_app.filter(|(id, _)| Some(*id) == self.tabs[self.tab].focus)
                    && let Some(w) = self.wins.iter_mut().find(|w| w.id == id)
                {
                    w.mouse(&m, false);
                }
            }
            MouseEventKind::ScrollUp | MouseEventKind::ScrollDown => {
                if let Some((id, _)) = pane
                    && let Some(w) = self.wins.iter_mut().find(|w| w.id == id)
                {
                    if to_app.is_some() {
                        w.mouse(&m, false);
                    } else {
                        scroll_keys(w, &m);
                    }
                }
            }
            _ => {}
        }
    }

    /// Begin selecting text in window `id` at `p`.
    fn start_select(&mut self, id: usize, p: Position) {
        if let Some(w) = self.wins.iter().find(|w| w.id == id) {
            let at = view_point(w, p);
            self.sel = Some(Sel {
                id,
                a: at,
                b: at,
                dragging: true,
            });
        }
    }

    /// Drag and release while selecting. Returns false if the event is not
    /// part of the selection.
    fn select_mouse(&mut self, m: &MouseEvent, p: Position) -> bool {
        let Some(sel) = &mut self.sel else {
            return false;
        };
        let Some(w) = self.wins.iter().find(|w| w.id == sel.id) else {
            self.sel = None;
            return false;
        };
        let inner = inner_of(w.rect);
        match m.kind {
            MouseEventKind::Drag(MouseButton::Left) => {
                // past the top or bottom edge: scroll the history along
                if p.y < inner.y && w.scroll_by(1) {
                    sel.a.0 = (sel.a.0 + 1).min(inner.height.saturating_sub(1));
                } else if p.y >= inner.bottom() && w.scrolled() > 0 && w.scroll_by(-1) {
                    sel.a.0 = sel.a.0.saturating_sub(1);
                }
                sel.b = view_point(w, p);
                true
            }
            MouseEventKind::Up(MouseButton::Left) => {
                sel.dragging = false;
                if sel.a == sel.b {
                    self.sel = None;
                    return true;
                }
                let text = w.text_between(sel.a, sel.b);
                let n = text.chars().count();
                copy_to_clipboard(&text);
                self.toast(format!(
                    "Copied {n} character{}",
                    if n == 1 { "" } else { "s" }
                ));
                true
            }
            _ => false,
        }
    }

    /// Highlight the selected text.
    fn draw_selection(&self, buf: &mut Buffer) {
        let Some(sel) = &self.sel else { return };
        let Some(w) = self.wins.iter().find(|w| w.id == sel.id) else {
            return;
        };
        if (self.tiling && !self.panes.iter().any(|(id, _)| *id == sel.id)) || w.minimized {
            return;
        }
        let t = th();
        let inner = inner_of(w.rect);
        let (start, end) = if sel.a <= sel.b {
            (sel.a, sel.b)
        } else {
            (sel.b, sel.a)
        };
        for row in start.0..=end.0.min(inner.height.saturating_sub(1)) {
            let from = if row == start.0 { start.1 } else { 0 };
            let to = if row == end.0 {
                end.1
            } else {
                inner.width.saturating_sub(1)
            };
            for col in from..=to.min(inner.width.saturating_sub(1)) {
                if let Some(cell) = buf.cell_mut(Position::new(inner.x + col, inner.y + row)) {
                    cell.set_bg(c(lerp(t.base, t.mauve, 0.45)))
                        .set_fg(c(t.text));
                }
            }
        }
    }

    fn menu_mouse(&mut self, m: &MouseEvent, p: Position) {
        let row = self
            .hits
            .menu_rows
            .iter()
            .find(|(r, _)| r.contains(p))
            .map(|&(_, i)| i);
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

        if let Some(i) = self
            .wins
            .iter()
            .rposition(|w| !w.minimized && w.rect.contains(p))
        {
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
                        let double = self
                            .last_click
                            .is_some_and(|(t, last)| last == id && t.elapsed() < DOUBLE_CLICK);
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

        if let Some(&(_, ai)) = self.hits.icons.iter().find(|(r, _)| r.contains(p))
            && let Some(app) = self.apps.get(ai).cloned()
        {
            self.spawn(app);
        }
    }

    fn drag_to(&mut self, p: Position) {
        let d = self.desktop();
        let (left, right) = self.halves();
        let (Some(drag), Some(w)) = (&self.drag, self.wins.last_mut()) else {
            return;
        };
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
        if f.area() != self.area {
            self.set_area(f.area());
        }
        if self.tiling {
            self.sync_tiles();
            let focus = self.focused();
            let buf = f.buffer_mut();
            self.draw_tiles(buf, focus);
            self.draw_overlays(f, focus);
            return;
        }
        let d = self.desktop();
        let t = th();
        let buf = f.buffer_mut();
        draw_wallpaper(buf, self.area);

        if theme::widget() && d.width > WIDGET_W + 30 && d.height > WIDGET_H + 4 {
            clock_widget(
                buf,
                Rect::new(d.right() - WIDGET_W - 3, d.y + 1, WIDGET_W, WIDGET_H),
                d,
            );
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
            pill(
                buf,
                r.x + (12 - cw) / 2,
                r.y,
                &chip,
                acc[i % acc.len()],
                bg,
                true,
            );
            let label = ellipsize(&app.name, 12);
            let st = Style::new().fg(c(if hovered { t.text } else { t.subtext1 }));
            put(
                buf,
                r.x + (12 - width(&label)) / 2,
                r.y + 1,
                &label,
                if hovered {
                    st.add_modifier(Modifier::BOLD)
                } else {
                    st
                },
            );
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
                let hover = if self.menu.is_none() {
                    self.hover
                } else {
                    None
                };
                draw_window(buf, w, Some(i) == focus, d, hover, false);
            }
        }

        self.draw_dock(buf);
        self.draw_overlays(f, focus);
    }

    /// Toast, launcher or help, and the focused app's cursor.
    fn draw_overlays(&mut self, f: &mut Frame, focus: Option<usize>) {
        let buf = f.buffer_mut();
        self.draw_selection(buf);
        self.draw_toast(buf);
        if self.mode && !self.help && self.menu.is_none() && self.picker.is_none() {
            self.draw_mode_bar(buf);
        }
        if self.picker.is_some() {
            self.draw_picker(buf);
        } else if self.menu.is_some() {
            self.draw_menu(buf);
        } else if self.help {
            self.draw_help(buf);
        } else if let Some(i) = focus {
            let w = &self.wins[i];
            let p = w.parser.lock().unwrap();
            let s = p.screen();
            if !s.hide_cursor() && s.scrollback() == 0 {
                let (row, col) = s.cursor_position();
                let inner = inner_of(w.rect);
                if row < inner.height && col < inner.width {
                    f.set_cursor_position(Position::new(inner.x + col, inner.y + row));
                }
            }
        }
    }

    fn draw_tiles(&mut self, buf: &mut Buffer, focus: Option<usize>) {
        let t = th();
        let a = self.area;
        let d = self.desktop();
        for y in a.top()..a.bottom() {
            for x in a.left()..a.right() {
                if let Some(cell) = buf.cell_mut(Position::new(x, y)) {
                    cell.set_symbol(" ").set_bg(c(t.crust));
                }
            }
        }
        self.draw_bar(buf);
        let hover = if self.menu.is_none() {
            self.hover
        } else {
            None
        };
        let focus_id = focus.map(|i| self.wins[i].id);
        let focus_id = focus_id.or(self.tabs[self.tab].focus);
        for &(id, r) in &self.panes {
            if let Some(w) = self.wins.iter().find(|w| w.id == id) {
                draw_window(buf, w, Some(id) == focus_id, d, hover, true);
            } else if let Some(w) = self.widgets.iter().find(|w| w.id == id) {
                widgets::draw(buf, w, r, Some(id) == focus_id, hover);
            }
        }
        if self.panes.is_empty() {
            let hint = format!("{0} ⏎  new terminal     {0} ?  all keys", cmd_label());
            let lines = [("No panes here", t.text), (hint.as_str(), t.overlay1)];
            for (i, (text, col)) in lines.iter().enumerate() {
                let x = d.x + d.width.saturating_sub(width(text)) / 2;
                put(
                    buf,
                    x,
                    d.y + d.height / 2 + i as u16 * 2,
                    text,
                    Style::new().fg(c(*col)),
                );
            }
        }
    }

    /// Tiling mode's top bar: launcher, tabs, layout and clock.
    fn draw_bar(&mut self, buf: &mut Buffer) {
        let t = th();
        let a = self.area;
        let y = a.y;
        for x in a.left()..a.right() {
            if let Some(cell) = buf.cell_mut(Position::new(x, y)) {
                cell.set_symbol(" ").set_bg(c(t.mantle));
            }
        }
        let open = self.menu.is_some();
        let start = Rect::new(a.x + 1, y, 5, 1);
        let (sfg, sbg) = if open {
            (t.crust, t.mauve)
        } else if self.hovered(start) {
            (t.mauve, t.surface1)
        } else {
            (t.mauve, t.surface0)
        };
        self.hits.start = pill(buf, a.x + 1, y, " ◆ ", sfg, sbg, true);

        // right side: layout and clock
        let now = Local::now();
        let time = now.format("%H:%M").to_string();
        let date = now.format("%a %d %b").to_string();
        let tab = &self.tabs[self.tab];
        let n = tab.leaves().len();
        let layout = if tab.zoom {
            "Zoom".to_string()
        } else {
            tab.layout.map_or("Custom", |l| LAYOUTS[l]).to_string()
        };
        let layout = format!(" {}  {layout} · {n} ", icon("⊞", "\u{f009}"));
        let right_w = width(&layout) + 2 + 3 + width(&date) + 2 + width(&time) + 1;
        let rx = a.right().saturating_sub(right_w);
        let lr = Rect::new(rx, y, width(&layout) + 2, 1);
        let lbg = if self.hovered(lr) {
            t.surface1
        } else {
            t.surface0
        };
        self.hits.layout = pill(buf, rx, y, &layout, t.sapphire, lbg, false);
        let mut x = rx + width(&layout) + 2 + 1;
        put(buf, x, y, "│", Style::new().fg(c(t.surface1)));
        x += 2;
        put(buf, x, y, &date, Style::new().fg(c(t.subtext0)));
        put(
            buf,
            x + width(&date) + 2,
            y,
            &time,
            Style::new().fg(c(t.text)).add_modifier(Modifier::BOLD),
        );

        // tabs
        self.hits.tab_pills.clear();
        let mut x = a.x + 8;
        for (i, tab) in self.tabs.iter().enumerate() {
            let shown = tab.focus.or_else(|| tab.leaves().first().copied());
            let label = match shown.and_then(|id| self.pane_name(id)) {
                Some((glyph, name)) => format!(" {}  {glyph} {} ", i + 1, ellipsize(&name, 12)),
                None => format!(" {} ", i + 1),
            };
            let lw = width(&label) + 2;
            if x + lw + 6 > rx {
                break;
            }
            let rect = Rect::new(x, y, lw, 1);
            let urgent = i != self.tab && tab.leaves().iter().any(|id| self.urgent.contains(id));
            let (fg, bg, bold) = if i == self.tab {
                (t.crust, t.mauve, true)
            } else if urgent {
                (t.crust, t.peach, true)
            } else if self.hovered(rect) {
                (t.text, t.surface1, false)
            } else {
                (t.subtext0, t.surface0, false)
            };
            pill(buf, x, y, &label, fg, bg, bold);
            self.hits.tab_pills.push((rect, i));
            x += lw + 1;
        }
        let plus = Rect::new(x, y, 5, 1);
        let pbg = if self.hovered(plus) {
            t.surface1
        } else {
            t.mantle
        };
        self.hits.new_tab = pill(buf, x, y, " + ", t.overlay1, pbg, false);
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
        let tasks: Vec<(String, usize, bool)> = order
            .iter()
            .map(|w| {
                (
                    format!(" {}  {} ", w.icon(), ellipsize(&w.name, 14)),
                    w.id,
                    w.minimized,
                )
            })
            .collect();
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
                put(
                    buf,
                    x + 1,
                    y,
                    &label,
                    Style::new()
                        .fg(c(t.overlay0))
                        .add_modifier(Modifier::ITALIC),
                );
            } else {
                let bg = if hovered { t.surface1 } else { t.surface0 };
                pill(
                    buf,
                    x,
                    y,
                    &label,
                    if hovered { t.text } else { t.subtext1 },
                    bg,
                    false,
                );
            }
            self.hits.tasks.push((rect, id));
            x += lw + 1;
        }

        put(buf, clock_x - 2, y, "│", Style::new().fg(c(t.surface1)));
        put(buf, clock_x, y, &date, Style::new().fg(c(t.subtext0)));
        put(
            buf,
            clock_x + width(&date) + 2,
            y,
            &time,
            Style::new().fg(c(t.text)).add_modifier(Modifier::BOLD),
        );
    }

    fn draw_toast(&mut self, buf: &mut Buffer) {
        let Some((msg, at, dur)) = &self.toast else {
            return;
        };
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
        let y = if self.tiling {
            a.bottom().saturating_sub(3)
        } else {
            a.bottom().saturating_sub(DOCK_H + 2)
        };
        let y = if self.mode { y.saturating_sub(2) } else { y };
        pill(buf, x, y, &text, t.text, t.surface0, false);
    }

    /// The tuidesk-mode bar: which plain keys do what, as many as fit.
    fn draw_mode_bar(&mut self, buf: &mut Buffer) {
        let t = th();
        let a = self.area;
        let keys: &[(&str, &str)] = if self.tiling {
            &[
                ("h j k l", "move"),
                ("v -", "split"),
                ("⏎", "new"),
                ("x", "close"),
                ("s", "find"),
                ("q", "quit"),
                ("H J K L", "swap"),
                ("z", "zoom"),
                ("⇧ arrows", "resize"),
                ("t", "tab"),
                ("g", "layout"),
                ("?", "all keys"),
                ("Esc", "done"),
            ]
        } else {
            &[
                ("⏎", "new"),
                ("n", "next"),
                ("x", "close"),
                ("s", "find"),
                ("q", "quit"),
                ("arrows", "move"),
                ("⇧ arrows", "size"),
                ("z", "max"),
                ("m", "min"),
                ("g", "tile"),
                ("d", "tiling"),
                ("?", "all keys"),
                ("Esc", "done"),
            ]
        };
        let chip = format!(" {} ", cmd_label());
        // keep "? all keys" and "Esc done" however narrow
        let (must, rest) = keys.split_at(keys.len() - 2);
        let item = |(k, v): &(&str, &str)| width(k) + width(v) + 4;
        let room = a.width.saturating_sub(width(&chip) + 8);
        let mut used: u16 = rest.iter().map(item).sum();
        let mut shown: Vec<&(&str, &str)> = Vec::new();
        for kv in must {
            if used + item(kv) > room {
                break;
            }
            used += item(kv);
            shown.push(kv);
        }
        shown.extend(rest.iter());
        let total = width(&chip) + 3 + used;
        let x = a.x + a.width.saturating_sub(total) / 2;
        let y = if self.tiling {
            a.bottom().saturating_sub(3)
        } else {
            a.bottom().saturating_sub(DOCK_H + 2)
        };
        let r = pill(buf, x, y, &chip, t.base, t.mauve, true);
        // the hints sit in their own pill, right against the chip
        let fill = " ".repeat(used.saturating_sub(1) as usize);
        let bar = pill(buf, r.right(), y, &fill, t.text, t.surface0, false);
        let bg = Style::new().bg(c(t.surface0));
        let mut cx = bar.x + 2;
        for (k, v) in shown {
            put(
                buf,
                cx,
                y,
                k,
                bg.fg(c(t.mauve)).add_modifier(Modifier::BOLD),
            );
            cx += width(k) + 1;
            put(buf, cx, y, v, bg.fg(c(t.subtext0)));
            cx += width(v) + 3;
        }
    }

    fn draw_menu(&mut self, buf: &mut Buffer) {
        let t = th();
        let query_now = self
            .menu
            .as_ref()
            .map(|m| m.query.clone())
            .unwrap_or_default();
        self.finder.search(&query_now);
        let items = self.filtered();
        let a = self.area;
        let d = self.desktop();
        let searching = !query_now.trim().is_empty();
        // wide, Spotlight-like, when there is room for a preview
        let wide = searching && a.width >= 100;
        let w = if wide {
            128.min(a.width.saturating_sub(6))
        } else {
            62.min(a.width.saturating_sub(4))
        };
        // one display row per item, plus a header row where a section starts
        let mut lines: Vec<Option<usize>> = Vec::new(); // None = header
        let mut heads: Vec<Group> = Vec::new();
        for (i, (it, _)) in items.iter().enumerate() {
            if searching && (i == 0 || items[i - 1].0.group != it.group) {
                lines.push(None);
                heads.push(it.group);
            }
            lines.push(Some(i));
        }
        let max_rows = (d.height.saturating_sub(8) as usize).clamp(3, if wide { 22 } else { 12 });
        // the wide panel keeps its height so the preview has room
        let rows = if wide {
            max_rows.min(18)
        } else {
            lines.len().clamp(1, max_rows)
        };
        let h = rows as u16 + 6;
        let menu = self.menu.as_mut().unwrap();
        menu.sel = menu.sel.min(items.len().saturating_sub(1));
        let sel_line = lines.iter().position(|l| *l == Some(menu.sel)).unwrap_or(0);
        // keep the section header of the selection in view too
        let top = if sel_line > 0 && lines[sel_line - 1].is_none() {
            sel_line - 1
        } else {
            sel_line
        };
        if top < menu.scroll {
            menu.scroll = top;
        } else if sel_line >= menu.scroll + rows {
            menu.scroll = sel_line + 1 - rows;
        }
        menu.scroll = menu.scroll.min(lines.len().saturating_sub(rows));
        let k = ease_out(menu.opened.elapsed().as_secs_f32() * 1000.0 / MENU_MS);
        let y = (d.height / 6).min(if wide { d.height / 8 } else { u16::MAX })
            + ((1.0 - k) * 2.0) as u16;
        let r = Rect::new(
            a.x + (a.width - w) / 2,
            y.min(d.bottom().saturating_sub(h)),
            w,
            h.min(d.height),
        );
        self.hits.menu = r;
        let (query, sel, scroll) = (menu.query.clone(), menu.sel, menu.scroll);

        glow(buf, r, a, t.mauve, 0.06);
        let glass = card(buf, r, a, 0.7 + 0.2 * (1.0 - k), t.surface2);
        let gl = |x: u16, y: u16| glass[((y - r.y) * r.width + (x - r.x)) as usize];

        // search field
        put(
            buf,
            r.x + 3,
            r.y + 1,
            icon("❯", "\u{f002}"),
            Style::new().fg(c(t.mauve)).add_modifier(Modifier::BOLD),
        );
        if query.is_empty() {
            put(
                buf,
                r.x + 7,
                r.y + 1,
                "Search apps, files, windows and settings…",
                Style::new().fg(c(t.overlay0)),
            );
        } else {
            put(
                buf,
                r.x + 6,
                r.y + 1,
                &query,
                Style::new().fg(c(t.text)).add_modifier(Modifier::BOLD),
            );
        }
        put(
            buf,
            r.x + 6 + width(&query),
            r.y + 1,
            "▏",
            Style::new().fg(c(t.rosewater)),
        );
        if searching {
            let note = if self.finder.indexing() {
                format!("indexing… {} files", self.finder.file_count())
            } else {
                format!("{} files", self.finder.file_count())
            };
            put(
                buf,
                r.right() - 3 - width(&note),
                r.y + 1,
                &note,
                Style::new().fg(c(t.overlay0)),
            );
        }
        put(
            buf,
            r.x + 1,
            r.y + 2,
            &"─".repeat(r.width as usize - 2),
            Style::new().fg(c(t.surface1)),
        );

        // list on the left, preview on the right
        let list_w = if wide {
            (r.width * 2 / 5).max(40)
        } else {
            r.width - 2
        };
        self.hits.menu_rows.clear();
        if items.is_empty() {
            let msg = if self.finder.indexing() {
                "Looking…"
            } else {
                "No matches"
            };
            put(
                buf,
                r.x + 7,
                r.y + 3,
                msg,
                Style::new()
                    .fg(c(t.overlay1))
                    .add_modifier(Modifier::ITALIC),
            );
        }
        let mut head = heads.iter();
        for (li, entry) in lines.iter().enumerate() {
            let Some(row) = entry else {
                let g = head.next().copied();
                if li >= scroll && li < scroll + rows {
                    let ry = r.y + 3 + (li - scroll) as u16;
                    if let Some(g) = g {
                        put(
                            buf,
                            r.x + 3,
                            ry,
                            g.title(),
                            Style::new().fg(c(t.overlay1)).add_modifier(Modifier::BOLD),
                        );
                    }
                }
                continue;
            };
            if li < scroll || li >= scroll + rows {
                continue;
            }
            let (it, matched) = &items[*row];
            let ry = r.y + 3 + (li - scroll) as u16;
            let line = Rect::new(r.x + 1, ry, list_w, 1);
            self.hits.menu_rows.push((line, *row));
            let selected = *row == sel;
            if selected {
                for x in line.left()..line.right() {
                    if let Some(cell) = buf.cell_mut(Position::new(x, ry)) {
                        cell.set_bg(c(lerp(gl(x, ry), t.mauve, 0.2)));
                    }
                }
                put(buf, line.x, ry, "▌", Style::new().fg(c(t.mauve)));
            }
            put(
                buf,
                r.x + 3,
                ry,
                &format!("{:>2}", it.glyph),
                Style::new().fg(c(it.accent)).add_modifier(Modifier::BOLD),
            );
            let hint = ellipsize(&it.hint, (list_w as usize / 2).saturating_sub(4));
            let room = (list_w as usize).saturating_sub(10 + width(&hint) as usize);
            let label = ellipsize(&it.label, room);
            for (ci, ch) in label.chars().enumerate() {
                let st = if matched.contains(&ci) {
                    Style::new()
                        .fg(c(t.mauve))
                        .add_modifier(Modifier::BOLD | Modifier::UNDERLINED)
                } else if selected {
                    Style::new().fg(c(t.text)).add_modifier(Modifier::BOLD)
                } else {
                    Style::new().fg(c(t.subtext1))
                };
                put(buf, r.x + 7 + ci as u16, ry, &ch.to_string(), st);
            }
            let hint_st = Style::new().fg(c(if selected { t.subtext0 } else { t.overlay0 }));
            put(
                buf,
                line.right().saturating_sub(2 + width(&hint)),
                ry,
                &hint,
                hint_st,
            );
        }
        if wide {
            let px = r.x + 1 + list_w + 1;
            for yy in r.y + 3..r.bottom() - 2 {
                put(buf, px, yy, "│", Style::new().fg(c(t.surface1)));
            }
            let pane = Rect::new(
                px + 2,
                r.y + 3,
                r.right().saturating_sub(px + 4),
                rows as u16,
            );
            if let Some((it, _)) = items.get(sel) {
                self.draw_preview(buf, pane, it);
            }
        }

        // footer
        let more = lines.len().saturating_sub(scroll + rows);
        let mut footer = if searching {
            "↑↓ select   ⏎ open   ⌥⏎ view   ^T new tab   esc close".to_string()
        } else {
            "↑↓ select   ⏎ open   esc close".to_string()
        };
        if more > 0 {
            footer.push_str(&format!("   +{more} more"));
        }
        put(
            buf,
            r.x + 3,
            r.bottom() - 2,
            &footer,
            Style::new().fg(c(t.overlay0)),
        );
    }

    /// The right-hand panel of the search: a highlighted peek at a file, or
    /// what the selected item does.
    fn draw_preview(&mut self, buf: &mut Buffer, r: Rect, it: &Item) {
        let t = th();
        if r.width < 10 || r.height < 2 {
            return;
        }
        let Action::OpenFile(rel) = &it.action else {
            put(
                buf,
                r.x,
                r.y,
                &format!(
                    "{}  {}",
                    it.glyph,
                    ellipsize(&it.label, r.width as usize - 4)
                ),
                Style::new().fg(c(it.accent)).add_modifier(Modifier::BOLD),
            );
            let what = match it.group {
                Group::Apps => "Open this app. ^T opens it in a new tab.",
                Group::Windows => "Switch to this window.",
                Group::Settings => "Run this action or change this setting.",
                Group::Files => "",
            };
            put(
                buf,
                r.x,
                r.y + 2,
                &ellipsize(what, r.width as usize),
                Style::new().fg(c(t.subtext0)),
            );
            if let Action::Launch(i) = it.action {
                let cmd = self
                    .apps
                    .get(i)
                    .map(|a| a.cmd.join(" "))
                    .filter(|c| !c.is_empty())
                    .unwrap_or_else(|| "your shell".into());
                put(
                    buf,
                    r.x,
                    r.y + 3,
                    &ellipsize(&format!("$ {cmd}"), r.width as usize),
                    Style::new().fg(c(t.overlay1)),
                );
            }
            return;
        };
        if self.preview.as_ref().map(|p| &p.0) != Some(rel) {
            let path = self.finder.path(rel);
            let (lang, lines) = match syntax::read_text(&path, 64 * 1024) {
                Ok(Some(text)) => {
                    let name = path
                        .file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_default();
                    (
                        syntax::language(&name, &text),
                        syntax::highlight(&name, &text, 120),
                    )
                }
                Ok(None) => ("binary".into(), Vec::new()),
                Err(e) => (e.to_string(), Vec::new()),
            };
            self.preview = Some((rel.clone(), lang, lines));
        }
        let (_, lang, lines) = self.preview.as_ref().unwrap();
        let title = format!("{}  {}", it.label, lang);
        put(
            buf,
            r.x,
            r.y,
            &ellipsize(&title, r.width as usize),
            Style::new().fg(c(t.subtext0)).add_modifier(Modifier::BOLD),
        );
        if lines.is_empty() {
            put(
                buf,
                r.x,
                r.y + 2,
                "No preview",
                Style::new()
                    .fg(c(t.overlay1))
                    .add_modifier(Modifier::ITALIC),
            );
        }
        for (i, line) in lines
            .iter()
            .take(r.height.saturating_sub(2) as usize)
            .enumerate()
        {
            let y = r.y + 2 + i as u16;
            let mut x = r.x;
            for (cat, text) in line {
                let (col, bold, italic) = cat.style();
                let mut st = Style::new().fg(c(col));
                if bold {
                    st = st.add_modifier(Modifier::BOLD);
                }
                if italic {
                    st = st.add_modifier(Modifier::ITALIC);
                }
                let room = r.right().saturating_sub(x) as usize;
                if room == 0 {
                    break;
                }
                let text = text.replace('\t', "    ");
                let piece: String = text.chars().take(room).collect();
                put(buf, x, y, &piece, st);
                x += width(&piece);
            }
        }
    }

    /// First run: pick how panes are arranged, shown as small diagrams.
    fn draw_picker(&mut self, buf: &mut Buffer) {
        let t = th();
        let a = self.area;
        let sel = self.picker.unwrap_or(0);
        let n = LAYOUTS.len() + 1;
        let (tw, th_) = (16u16, 9u16); // one choice: 7-row diagram, gap, label
        let per_row = if a.width >= n as u16 * (tw + 1) + 8 {
            n
        } else {
            3
        };
        let rows = n.div_ceil(per_row) as u16;
        let w = (per_row as u16 * (tw + 1) + 5).min(a.width);
        let h = (rows * th_ + 6).min(a.height);
        let r = Rect::new(
            a.x + (a.width - w) / 2,
            a.y + a.height.saturating_sub(h) / 2,
            w,
            h,
        );
        glow(buf, r, a, t.mauve, 0.08);
        card(buf, r, a, 0.92, t.surface2);
        put(
            buf,
            r.x + 3,
            r.y + 1,
            "Welcome to tuidesk",
            Style::new().fg(c(t.text)).add_modifier(Modifier::BOLD),
        );
        put(
            buf,
            r.x + 3,
            r.y + 2,
            "How should your terminals share the screen?",
            Style::new().fg(c(t.subtext0)),
        );
        self.hits.picks.clear();
        for i in 0..n {
            let (col, row) = ((i % per_row) as u16, (i / per_row) as u16);
            let cell = Rect::new(r.x + 3 + col * (tw + 1), r.y + 4 + row * th_, tw, th_ - 1);
            if cell.bottom() > r.bottom() {
                continue;
            }
            self.hits.picks.push((cell, i));
            let on = i == sel;
            let edge = if on { t.mauve } else { t.surface1 };
            let diagram = Rect::new(cell.x, cell.y, tw, 7);
            if i < LAYOUTS.len() {
                // three panes laid out by the real preset, the first one is main
                let mut panes = Vec::new();
                if let Some(node) = tiles::preset(i, &[0, 1, 2, 3][..if i == 2 { 4 } else { 3 }]) {
                    node.layout(diagram, &mut panes, &mut Vec::new(), &mut Vec::new());
                }
                for (id, pr) in panes {
                    let fill = if id == 0 && on {
                        Some(lerp(t.base, t.mauve, 0.22))
                    } else {
                        None
                    };
                    mini_box(buf, pr, edge, fill);
                }
            } else {
                // the desktop: overlapping windows over a wallpaper
                mini_box(buf, Rect::new(diagram.x, diagram.y + 1, 10, 4), edge, None);
                mini_box(
                    buf,
                    Rect::new(diagram.x + 5, diagram.y + 3, 11, 4),
                    edge,
                    on.then(|| lerp(t.base, t.mauve, 0.22)),
                );
            }
            let name = if i < LAYOUTS.len() {
                LAYOUTS[i]
            } else {
                "Desktop"
            };
            let label = format!("{} {}", i + 1, name);
            let st = if on {
                Style::new().fg(c(t.mauve)).add_modifier(Modifier::BOLD)
            } else {
                Style::new().fg(c(t.subtext1))
            };
            put(
                buf,
                cell.x + (tw.saturating_sub(width(&label))) / 2,
                cell.y + 7,
                &label,
                st,
            );
        }
        put(
            buf,
            r.x + 3,
            r.bottom() - 2,
            &format!(
                "←→ choose   ⏎ start   1-6 quick pick   change it later with {0} g or {0} d",
                cmd_label()
            ),
            Style::new().fg(c(t.overlay0)),
        );
    }

    fn draw_help(&mut self, buf: &mut Buffer) {
        let t = th();
        let a = self.area;
        let tiling_keys: &[(&str, &str)] = &[
            ("⏎", "New terminal (follows the layout)"),
            ("v · -", "Split side by side · stacked"),
            ("h j k l · arrows", "Focus the pane that way"),
            ("H J K L", "Swap with that pane"),
            ("Shift+arrows", "Move the border"),
            ("z · =", "Zoom the pane · even out sizes"),
            ("n · p · Tab", "Next · previous pane"),
            ("x", "Close the pane"),
            ("g · G", "Next · previous layout"),
            ("t · 1…9 · [ ]", "New tab · go to a tab"),
            ("s · Space", "Find apps, files, layouts, settings"),
            ("d", "Desktop mode"),
            ("q", "Quit tuidesk"),
            ("", ""),
            (":q · :qa", "At a shell prompt: close the pane · quit"),
            ("Wheel · Shift+PgUp", "Scroll back through output"),
            (
                "Drag · Shift+drag",
                "Select and copy (Shift: in mouse apps)",
            ),
            ("Drag a border", "Resize panes"),
        ];
        let desktop_keys: &[(&str, &str)] = &[
            ("⏎", "New terminal"),
            ("n · Tab", "Next window"),
            ("arrows · Shift+arrows", "Move · resize the window"),
            ("z", "Maximise / restore"),
            ("H · L", "Snap to the left · right half"),
            ("m · j", "Minimise · restore"),
            ("x", "Close the window"),
            ("g", "Tile all windows"),
            ("s · Space", "Find apps, files, windows, settings"),
            ("d", "Tiling mode: splits, layouts, tabs"),
            ("q", "Quit tuidesk"),
            ("", ""),
            (":q · :qa", "At a shell prompt: close the window · quit"),
            ("Wheel · Shift+PgUp", "Scroll back through output"),
            (
                "Drag · Shift+drag",
                "Select and copy (Shift: in mouse apps)",
            ),
            ("Drag title to edge", "Snap (top maximises)"),
        ];
        let keys = if self.tiling {
            tiling_keys
        } else {
            desktop_keys
        };
        let kw = keys
            .iter()
            .map(|(k, _)| k.chars().count())
            .max()
            .unwrap_or(0) as u16;
        let vw = keys
            .iter()
            .map(|(_, v)| v.chars().count())
            .max()
            .unwrap_or(0) as u16;
        let w = (kw + vw + 9).max(40).min(a.width.saturating_sub(2));
        let cmd = cmd_label();
        let lines = [
            format!("{cmd}, then these keys. Moves keep going until Esc."),
            "Alt+key does the same, except Alt+B C D F L R T U Y (the shell's):".to_string(),
            "for those use Alt+S, Alt+arrows, Alt+Shift+T, Alt+Shift+D.".to_string(),
        ];
        let lw = lines.iter().map(|l| l.chars().count()).max().unwrap_or(0) as u16;
        let w = w.max(lw + 6).min(a.width.saturating_sub(2));
        let h = (keys.len() as u16 + 8).min(a.height);
        let r = Rect::new(
            a.x + (a.width - w) / 2,
            a.y + (a.height.saturating_sub(h)) / 2,
            w,
            h,
        );
        glow(buf, r, a, t.mauve, 0.06);
        card(buf, r, a, 0.82, t.surface2);
        put(
            buf,
            r.x + 3,
            r.y + 1,
            "tuidesk keys",
            Style::new().fg(c(t.text)).add_modifier(Modifier::BOLD),
        );
        put(
            buf,
            r.right() - 14,
            r.y + 1,
            "Esc closes",
            Style::new().fg(c(t.overlay0)),
        );
        for (i, l) in lines.iter().enumerate() {
            put(
                buf,
                r.x + 3,
                r.y + 3 + i as u16,
                l,
                Style::new().fg(c(t.overlay1)),
            );
        }
        for (i, (k, v)) in keys.iter().enumerate() {
            let y = r.y + 7 + i as u16;
            put(buf, r.x + 3, y, k, Style::new().fg(c(t.mauve)));
            put(buf, r.x + 5 + kw, y, v, Style::new().fg(c(t.subtext1)));
        }
    }
}

/// What a key in tuidesk mode did: moves keep the mode on, other commands
/// end it, and a key that means nothing ends it too.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Cmd {
    Stay,
    Done,
    Unbound,
}

/// Alt+letters that shells use (readline and zsh: word moves, case, yank,
/// last argument): Alt+these always go to the app.
const READLINE_ALT: &str = "bcdflrtuy.";

/// A key spec from settings.conf ("ctrl+g", "ctrl+space", "f2", "none") as
/// the key it names and its label. Anything it cannot read means Ctrl+G.
fn parse_key(spec: &str) -> Option<(KeyCode, KeyModifiers, String)> {
    let spec = spec.trim().to_lowercase();
    if matches!(spec.as_str(), "none" | "off" | "") {
        return None;
    }
    if let Some(n) = spec.strip_prefix('f').and_then(|n| n.parse::<u8>().ok())
        && (1..=12).contains(&n)
    {
        return Some((KeyCode::F(n), KeyModifiers::NONE, format!("F{n}")));
    }
    let ctrl = |code, label: String| Some((code, KeyModifiers::CONTROL, label));
    match spec
        .strip_prefix("ctrl+")
        .or_else(|| spec.strip_prefix("c-"))
    {
        Some("space") => ctrl(KeyCode::Char(' '), "Ctrl+Space".into()),
        Some(k) if k.chars().count() == 1 => {
            let ch = k.chars().next().unwrap();
            ctrl(
                KeyCode::Char(ch),
                format!("Ctrl+{}", ch.to_ascii_uppercase()),
            )
        }
        _ => ctrl(KeyCode::Char('g'), "Ctrl+G".into()),
    }
}

/// The command key (`prefix` in settings.conf, Ctrl+G by default).
fn command_key() -> Option<(KeyCode, KeyModifiers, String)> {
    parse_key(&theme::prefix())
}

/// The command key, or F1: both open the shortcuts panel.
fn is_command_key(k: &KeyEvent) -> bool {
    let plain = !k
        .modifiers
        .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT | KeyModifiers::SHIFT);
    if k.code == KeyCode::F(1) && plain {
        return true;
    }
    command_key().is_some_and(|(code, mods, _)| {
        let other = KeyModifiers::ALT | KeyModifiers::CONTROL;
        // terminals report Ctrl+letter in either case
        let same = match (k.code, code) {
            (KeyCode::Char(a), KeyCode::Char(b)) => a.eq_ignore_ascii_case(&b),
            (a, b) => a == b,
        };
        same && (k.modifiers & other) == mods
    })
}

/// How hints name the command key: "Ctrl+G" (or "F1" with none set).
fn cmd_label() -> String {
    command_key().map_or_else(|| "F1".into(), |(_, _, label)| label)
}

/// What an app can also be found by: its program name (not a long command line,
/// whose letters would fuzzy-match almost any query).
fn app_keywords(a: &AppEntry) -> String {
    if a.name == "Find file" {
        return "fzf search files".into();
    }
    a.cmd
        .first()
        .map(|p| p.rsplit('/').next().unwrap_or(p).to_string())
        .unwrap_or_else(|| "shell terminal".into())
}

/// The (row, col) of `p` in a window's view, clamped to its inside.
fn view_point(w: &Win, p: Position) -> (u16, u16) {
    let inner = inner_of(w.rect);
    let row = p.y.clamp(inner.y, inner.bottom().saturating_sub(1)) - inner.y;
    let col = p.x.clamp(inner.x, inner.right().saturating_sub(1)) - inner.x;
    (row, col)
}

/// Put text on the clipboard of the terminal tuidesk runs in (OSC 52). Works
/// over SSH, and in tmux with `set-clipboard on`.
fn copy_to_clipboard(text: &str) {
    use std::io::Write;
    let mut out = io::stdout().lock();
    let _ = write!(out, "\x1b]52;c;{}\x07", base64(text.as_bytes()));
    let _ = out.flush();
}

fn base64(bytes: &[u8]) -> String {
    const ABC: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | (b as u32) << (16 - 8 * i));
        for i in 0..4 {
            if i <= chunk.len() {
                out.push(ABC[(n >> (18 - 6 * i) & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A small rounded box for the layout diagrams, optionally filled.
fn mini_box(buf: &mut Buffer, r: Rect, edge: Rgb, fill: Option<Rgb>) {
    if r.width < 2 || r.height < 2 {
        return;
    }
    let st = Style::new().fg(c(edge));
    for y in r.top()..r.bottom() {
        for x in r.left()..r.right() {
            let (top, bottom, left, right) = (
                y == r.top(),
                y == r.bottom() - 1,
                x == r.left(),
                x == r.right() - 1,
            );
            let ch = match (top, bottom, left, right) {
                (true, _, true, _) => "╭",
                (true, _, _, true) => "╮",
                (_, true, true, _) => "╰",
                (_, true, _, true) => "╯",
                (true, _, _, _) | (_, true, _, _) => "─",
                (_, _, true, _) | (_, _, _, true) => "│",
                _ => " ",
            };
            if let Some(cell) = buf.cell_mut(Position::new(x, y)) {
                cell.set_symbol(ch).set_style(st);
                if let Some(f) = fill.filter(|_| ch == " ") {
                    cell.set_bg(c(f));
                }
            }
        }
    }
}

/// An icon for a file, by its extension.
fn file_icon(name: &str) -> &'static str {
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    let (plain, nerd) = match ext.as_str() {
        "py" => ("λ", "\u{e73c}"),
        "rs" => ("≡", "\u{e7a8}"),
        "js" | "mjs" | "cjs" | "ts" | "tsx" | "jsx" => ("≡", "\u{e74e}"),
        "php" => ("≡", "\u{e73d}"),
        "json" | "yaml" | "yml" | "toml" | "ini" | "conf" => ("≡", "\u{e615}"),
        "csv" | "tsv" => ("⊞", "\u{f0ce}"),
        "md" | "txt" => ("≡", "\u{f48a}"),
        "sh" | "bash" | "zsh" => (">_", "\u{f489}"),
        "html" | "css" => ("≡", "\u{e736}"),
        _ => ("≡", "\u{f15c}"),
    };
    icon(plain, nerd)
}

/// The editor command for a file: bundled micro, else $EDITOR, else vi.
fn editor_command(file: &str) -> Vec<String> {
    let mut cmd: Vec<String> = match tools::find("micro") {
        Some(micro) => vec![micro.to_string_lossy().into_owned()],
        None => std::env::var("VISUAL")
            .or_else(|_| std::env::var("EDITOR"))
            .unwrap_or_else(|_| "vi".into())
            .split_whitespace()
            .map(String::from)
            .collect(),
    };
    // run it from the file's folder, so the editor shows a short name and
    // its file browser starts there
    let path = std::path::Path::new(file);
    match (path.parent(), path.file_name()) {
        (Some(dir), Some(name)) if !dir.as_os_str().is_empty() => {
            let mut sh = vec![
                "sh".into(),
                "-c".into(),
                "cd \"$1\" && shift && exec \"$@\"".into(),
                "sh".into(),
            ];
            sh.push(dir.to_string_lossy().into_owned());
            cmd.push(name.to_string_lossy().into_owned());
            sh.extend(cmd);
            sh
        }
        _ => {
            cmd.push(file.into());
            cmd
        }
    }
}

/// Scrolling over an app that has no mouse mode: arrow keys in full-screen
/// apps (pagers, editors), nothing at a shell prompt.
fn scroll_keys(w: &mut Win, m: &MouseEvent) {
    let (alt_screen, app_cursor) = {
        let p = w.parser.lock().unwrap();
        (
            p.screen().alternate_screen(),
            p.screen().application_cursor(),
        )
    };
    if !alt_screen {
        // the shell and other line-based output: scroll the history
        w.scroll_by(if matches!(m.kind, MouseEventKind::ScrollUp) {
            3
        } else {
            -3
        });
    } else {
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

// ---------------------------------------------------------------- main ----

fn run(term: &mut DefaultTerminal, note: Option<String>) -> io::Result<()> {
    let (tx, rx) = mpsc::channel();
    let size = term.size()?;
    let mut desk = Desk::new(Rect::new(0, 0, size.width, size.height), tx);
    if let Some(note) = note {
        desk.toast_for(note, Duration::from_secs(8));
    }
    let mut last_tick = String::new();
    let mut dirty = true;
    // TUIDESK_KEYLOG=FILE records every key event, to find out what a
    // terminal really sends.
    let mut keylog = std::env::var_os("TUIDESK_KEYLOG").and_then(|p| {
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(p)
            .ok()
    });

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
                let ev = event::read()?;
                if let (Some(log), Event::Key(k)) = (&mut keylog, &ev) {
                    use std::io::Write as _;
                    let _ = writeln!(log, "{k:?}");
                }
                match ev {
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
    // Hang up every window before the screen is restored.
    drop(desk);
    Ok(())
}

fn main() -> io::Result<()> {
    let mut mode = None;
    match std::env::args().nth(1).as_deref() {
        Some("--tiles" | "--tiling") => mode = Some(true),
        Some("--desktop") => mode = Some(false),
        Some("--install-font") => return fonts::install(),
        Some("view") => return view::main(&std::env::args().skip(2).collect::<Vec<_>>()),
        Some("--window") => {
            let rest: Vec<String> = std::env::args().skip(2).skip_while(|a| a == "--").collect();
            return fonts::open_window(&rest);
        }
        Some("-V" | "--version") => {
            println!("tuidesk {}", env!("CARGO_PKG_VERSION"));
            return Ok(());
        }
        Some("-h" | "--help") => {
            println!(
                "tuidesk — a desktop in your terminal\n\n  tuidesk                 start in the mode you used last (tiling at first)\n  tuidesk --tiles         start in tiling mode (splits, layouts, tabs)\n  tuidesk --desktop       start on the floating desktop\n  tuidesk --window [CMD]  open in a new terminal window with the bundled font\n                          (CMD instead of tuidesk, e.g.  ssh -t host tuidesk)\n  tuidesk view FILE       read a file with syntax colours (--print: to stdout)\n  tuidesk --install-font  install the bundled JetBrains Mono Nerd Font and a menu entry\n  tuidesk --version       print the version\n"
            );
            return Ok(());
        }
        _ => {}
    }
    theme::load();
    let tools_error = tools::setup().err();
    if let Some(on) = mode {
        theme::skip_first_run();
        theme::set_tiling(on, true);
    }
    let mut term = ratatui::init();
    execute!(io::stdout(), EnableMouseCapture, EnableBracketedPaste)?;
    let res = run(
        &mut term,
        tools_error.map(|e| format!("Could not set up micro and fzf: {e}")),
    );
    execute!(io::stdout(), DisableMouseCapture, DisableBracketedPaste)?;
    ratatui::restore();
    // Leave now: the windows were hung up already, and the threads reading
    // their output need not be waited for.
    if let Err(e) = res {
        eprintln!("tuidesk: {e}");
        std::process::exit(1);
    }
    std::process::exit(0)
}

#[cfg(test)]
mod tests {
    use super::fuzzy;

    #[test]
    fn command_key_specs() {
        use super::{KeyCode as C, KeyModifiers as M};
        let k = super::parse_key;
        assert_eq!(
            k("ctrl+g"),
            Some((C::Char('g'), M::CONTROL, "Ctrl+G".into()))
        );
        assert_eq!(
            k("Ctrl+B"),
            Some((C::Char('b'), M::CONTROL, "Ctrl+B".into()))
        );
        assert_eq!(
            k("ctrl+space"),
            Some((C::Char(' '), M::CONTROL, "Ctrl+Space".into()))
        );
        assert_eq!(
            k("ctrl+]"),
            Some((C::Char(']'), M::CONTROL, "Ctrl+]".into()))
        );
        assert_eq!(k("f2"), Some((C::F(2), M::NONE, "F2".into())));
        assert_eq!(k("none"), None);
        assert_eq!(
            k("nonsense"),
            Some((C::Char('g'), M::CONTROL, "Ctrl+G".into()))
        );
    }

    #[test]
    fn base64_matches_the_standard() {
        for (raw, enc) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
            ("héllo ✓", "aMOpbGxvIOKckw=="),
        ] {
            assert_eq!(super::base64(raw.as_bytes()), enc);
        }
    }

    #[test]
    fn fuzzy_prefers_word_starts_and_runs() {
        let (a, _) = fuzzy("ter", "Terminal").unwrap();
        let b = fuzzy("ter", "Switch to Monitor")
            .map(|m| m.0)
            .unwrap_or(i32::MIN);
        assert!(a > b);
        assert_eq!(fuzzy("tml", "Terminal").unwrap().1, vec![0, 3, 7]); // T·e·r·m·i·n·a·l
        assert!(fuzzy("xyz", "Terminal").is_none());
        assert_eq!(fuzzy("", "anything").unwrap().0, 0);
    }
}
