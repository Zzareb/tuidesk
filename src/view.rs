//! `tuidesk view FILE`: a read-only viewer with syntax colours, line
//! numbers, search and mouse scrolling. It runs as its own program, so it
//! works in a tuidesk pane or window and in any other terminal.
//! `tuidesk view --print FILE` writes the coloured text to stdout instead
//! (fzf uses it for previews).

use std::{
    io::{self, Write},
    path::Path,
    time::{Duration, SystemTime},
};

use ratatui::{
    Frame,
    crossterm::{
        event::{
            self, DisableMouseCapture, EnableMouseCapture, Event, KeyCode, KeyEventKind,
            KeyModifiers, MouseEventKind,
        },
        execute,
        terminal::SetTitle,
    },
    layout::{Position, Rect},
    style::{Modifier, Style},
};

use crate::{
    draw::{put, width},
    syntax::{self, Cat, Line},
    theme::{self, c, th},
};

const LIMIT: usize = 16 << 20; // read at most 16 MiB
const MAX_LINES: usize = 200_000;

struct Viewer {
    name: String,
    language: String,
    lines: Vec<Line>,
    top: usize,
    left: usize,
    search: Option<String>, // typing a search
    found: String,          // the last search
    note: String,
    height: usize,
}

impl Viewer {
    fn plain(&self, i: usize) -> String {
        self.lines[i].iter().map(|(_, s)| s.as_str()).collect()
    }

    fn scroll(&mut self, by: isize) {
        let max = self.lines.len().saturating_sub(self.height.max(1));
        self.top = (self.top as isize + by).clamp(0, max as isize) as usize;
    }

    /// Jump to the next (or previous) line containing the search.
    fn find(&mut self, forward: bool) {
        if self.found.is_empty() {
            return;
        }
        let q = self.found.to_lowercase();
        let n = self.lines.len();
        let hit = (1..=n)
            .map(|k| {
                if forward {
                    (self.top + k) % n
                } else {
                    (self.top + n - k % n) % n
                }
            })
            .find(|&i| self.plain(i).to_lowercase().contains(&q));
        match hit {
            Some(i) => {
                self.top = i;
                self.note.clear();
            }
            None => self.note = format!("“{}” not found", self.found),
        }
    }

    fn draw(&mut self, f: &mut Frame) {
        let t = th();
        let a = f.area();
        let buf = f.buffer_mut();
        self.height = a.height.saturating_sub(1) as usize;
        let gutter = self.lines.len().max(1).to_string().len() as u16 + 2;
        let q = self.found.to_lowercase();
        for row in 0..self.height {
            let i = self.top + row;
            let y = a.y + row as u16;
            if i >= self.lines.len() {
                put(
                    buf,
                    a.x + gutter - 2,
                    y,
                    "~",
                    Style::new().fg(c(t.surface1)),
                );
                continue;
            }
            let num = format!("{:>w$} ", i + 1, w = gutter as usize - 1);
            put(buf, a.x, y, &num, Style::new().fg(c(t.surface2)));
            // tokens, cut at the horizontal scroll and the right edge
            let mut col = 0usize;
            let mut x = a.x + gutter;
            'tokens: for (cat, text) in &self.lines[i] {
                let ((r, g, b), bold, italic) = cat.style();
                let mut st = Style::new().fg(c((r, g, b)));
                if bold {
                    st = st.add_modifier(Modifier::BOLD);
                }
                if italic {
                    st = st.add_modifier(Modifier::ITALIC);
                }
                for ch in text.chars() {
                    let piece = if ch == '\t' {
                        "    ".to_string()
                    } else {
                        ch.to_string()
                    };
                    let w = width(&piece) as usize;
                    if col >= self.left {
                        if x + w as u16 > a.right() {
                            break 'tokens;
                        }
                        put(buf, x, y, &piece, st);
                        x += w as u16;
                    }
                    col += w;
                }
            }
            // search hits get a soft background
            if !q.is_empty() {
                let text = self.plain(i).replace('\t', "    ").to_lowercase();
                for (at, _) in text.match_indices(&q) {
                    let start = text[..at].chars().count();
                    for k in start..start + q.chars().count() {
                        if k >= self.left {
                            let px = a.x + gutter + (k - self.left) as u16;
                            if let Some(cell) = buf.cell_mut(Position::new(px, y)) {
                                cell.set_bg(c(t.surface2));
                            }
                        }
                    }
                }
            }
        }

        // status line
        let y = a.bottom().saturating_sub(1);
        let bar = Rect::new(a.x, y, a.width, 1);
        for x in bar.left()..bar.right() {
            if let Some(cell) = buf.cell_mut(Position::new(x, y)) {
                cell.set_symbol(" ").set_bg(c(t.mantle));
            }
        }
        if let Some(s) = &self.search {
            put(
                buf,
                a.x + 1,
                y,
                "/",
                Style::new().fg(c(t.mauve)).add_modifier(Modifier::BOLD),
            );
            put(buf, a.x + 2, y, s, Style::new().fg(c(t.text)));
            f.set_cursor_position(Position::new(a.x + 2 + width(s), y));
            return;
        }
        let buf = f.buffer_mut();
        let left = format!(
            " {}  ·  {}  ·  {} lines",
            self.name,
            self.language,
            self.lines.len()
        );
        let pct = if self.lines.len() <= self.height {
            "All".to_string()
        } else {
            format!(
                "{}%",
                (self.top + self.height).min(self.lines.len()) * 100 / self.lines.len()
            )
        };
        let right = if self.note.is_empty() {
            format!("{pct}   / search   n next   q quit ")
        } else {
            format!("{}   {pct} ", self.note)
        };
        // in a narrow pane the key hints go first, then the file part shrinks
        let right = if width(&left) + width(&right) + 2 > a.width && self.note.is_empty() {
            format!("{pct} ")
        } else {
            right
        };
        let room = (a.width as usize).saturating_sub(width(&right) as usize + 2);
        put(
            buf,
            a.x,
            y,
            &crate::draw::ellipsize(&left, room),
            Style::new().fg(c(t.subtext0)),
        );
        put(
            buf,
            a.right().saturating_sub(width(&right)),
            y,
            &right,
            Style::new().fg(c(t.overlay1)),
        );
    }
}

fn settings_mtime() -> Option<SystemTime> {
    let dir = crate::apps::config_dir()?;
    std::fs::metadata(dir.join("settings.conf"))
        .and_then(|m| m.modified())
        .ok()
}

fn load(path: &Path, max_lines: usize) -> io::Result<(String, Vec<Line>)> {
    let name = path.to_string_lossy().into_owned();
    match syntax::read_text(path, LIMIT)? {
        Some(text) => Ok((
            syntax::language(&name, &text),
            syntax::highlight(&name, &text, max_lines),
        )),
        None => Ok((
            "Binary".into(),
            vec![vec![(Cat::Comment, "(binary file)".into())]],
        )),
    }
}

/// `tuidesk view [--print [--lines N]] FILE`
pub fn main(args: &[String]) -> io::Result<()> {
    theme::load();
    let mut print = false;
    let mut max = MAX_LINES;
    let mut file = None;
    let mut it = args.iter();
    while let Some(a) = it.next() {
        match a.as_str() {
            "--print" | "-p" => print = true,
            "--lines" | "-n" => max = it.next().and_then(|n| n.parse().ok()).unwrap_or(max),
            other => file = Some(other.to_string()),
        }
    }
    let Some(file) = file else {
        eprintln!("usage: tuidesk view [--print [--lines N]] FILE");
        std::process::exit(2);
    };
    let path = Path::new(&file);
    if path.is_dir() {
        // fzf previews of folders: a plain listing
        if print {
            let mut names: Vec<String> = std::fs::read_dir(path)?
                .filter_map(|e| e.ok())
                .map(|e| {
                    e.file_name().to_string_lossy().into_owned()
                        + if e.path().is_dir() { "/" } else { "" }
                })
                .collect();
            names.sort();
            println!("{}", names.join("\n"));
            return Ok(());
        }
        eprintln!("{file} is a folder");
        std::process::exit(1);
    }
    let (language, lines) = load(path, max)?;
    if print {
        let mut out = io::stdout().lock();
        let _ = out.write_all(syntax::to_ansi(&lines).as_bytes());
        return Ok(());
    }

    let name = path
        .file_name()
        .map_or(file.clone(), |n| n.to_string_lossy().into_owned());
    let mut v = Viewer {
        name,
        language,
        lines,
        top: 0,
        left: 0,
        search: None,
        found: String::new(),
        note: String::new(),
        height: 1,
    };
    let mut term = ratatui::init();
    execute!(io::stdout(), EnableMouseCapture, SetTitle(&v.name))?;
    let mut seen = settings_mtime();
    let res = (|| -> io::Result<()> {
        loop {
            term.draw(|f| v.draw(f))?;
            if !event::poll(Duration::from_millis(500))? {
                // follow theme changes made in tuidesk
                let now = settings_mtime();
                if now != seen {
                    seen = now;
                    theme::load();
                }
                continue;
            }
            match event::read()? {
                Event::Key(k) if k.kind != KeyEventKind::Release => {
                    let page = v.height.max(2) as isize - 1;
                    if let Some(s) = &mut v.search {
                        match k.code {
                            KeyCode::Esc => v.search = None,
                            KeyCode::Enter => {
                                v.found = v.search.take().unwrap_or_default();
                                v.find(true);
                            }
                            KeyCode::Backspace => {
                                s.pop();
                            }
                            KeyCode::Char(ch) => s.push(ch),
                            _ => {}
                        }
                        continue;
                    }
                    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
                    match k.code {
                        KeyCode::Char('q') | KeyCode::Esc => return Ok(()),
                        KeyCode::Char('c') if ctrl => return Ok(()),
                        KeyCode::Char('j') | KeyCode::Down | KeyCode::Enter => v.scroll(1),
                        KeyCode::Char('k') | KeyCode::Up => v.scroll(-1),
                        KeyCode::Char(' ') | KeyCode::PageDown => v.scroll(page),
                        KeyCode::Char('f') if ctrl => v.scroll(page),
                        KeyCode::Char('b') | KeyCode::PageUp => v.scroll(-page),
                        KeyCode::Char('d') => v.scroll(page / 2),
                        KeyCode::Char('u') => v.scroll(-page / 2),
                        KeyCode::Char('g') | KeyCode::Home => v.top = 0,
                        KeyCode::Char('G') | KeyCode::End => v.scroll(isize::MAX / 2),
                        KeyCode::Char('h') | KeyCode::Left => v.left = v.left.saturating_sub(4),
                        KeyCode::Char('l') | KeyCode::Right => v.left += 4,
                        KeyCode::Char('0') => v.left = 0,
                        KeyCode::Char('/') => {
                            v.search = Some(String::new());
                            v.note.clear();
                        }
                        KeyCode::Char('n') => v.find(true),
                        KeyCode::Char('N') => v.find(false),
                        _ => {}
                    }
                }
                Event::Mouse(m) => match m.kind {
                    MouseEventKind::ScrollDown => v.scroll(3),
                    MouseEventKind::ScrollUp => v.scroll(-3),
                    MouseEventKind::ScrollRight => v.left += 4,
                    MouseEventKind::ScrollLeft => v.left = v.left.saturating_sub(4),
                    _ => {}
                },
                _ => {}
            }
        }
    })();
    execute!(io::stdout(), DisableMouseCapture)?;
    ratatui::restore();
    res
}
