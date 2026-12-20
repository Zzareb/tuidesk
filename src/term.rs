//! Programs in pseudo-terminals: spawning, the vt100 screen, and turning
//! key presses and mouse events back into the bytes a terminal would send.

use std::{
    io::{Read, Write},
    num::NonZeroU16,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, mpsc},
    thread,
    time::Instant,
};

use portable_pty::{Child, CommandBuilder, MasterPty, PtySize, native_pty_system};
use ratatui::{
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseButton, MouseEvent, MouseEventKind},
    layout::{Position, Rect},
};

use crate::apps::AppEntry;

// --------------------------------------------- DEC line-drawing filter ----

/// vt100 ignores character-set switching, so ncurses/slang apps that draw
/// boxes with the DEC special graphics set (`ESC ( 0`, SO/SI) would show
/// `lqqqk`. This filter sits in front of the parser and maps those bytes
/// to Unicode, passing escape sequences through untouched.
#[derive(Default)]
pub struct DecGraphics {
    g0: bool,
    g1: bool,
    shifted: bool,
    state: DecState,
}

#[derive(Default, Clone, Copy)]
enum DecState {
    #[default]
    Ground,
    Esc,
    Designate(bool), // true = G1
    Csi,
    Osc,
    OscEsc,
}

const DEC_GLYPHS: [char; 32] = [
    ' ', '◆', '▒', '␉', '␌', '␍', '␊', '°', '±', '␤', '␋', '┘', '┐', '┌', '└', '┼', '⎺', '⎻', '─',
    '⎼', '⎽', '├', '┤', '┴', '┬', '│', '≤', '≥', 'π', '≠', '£', '·',
];

impl DecGraphics {
    fn filter(&mut self, input: &[u8]) -> Vec<u8> {
        let mut out = Vec::with_capacity(input.len() + 16);
        for &b in input {
            self.state = match self.state {
                DecState::Ground => match b {
                    0x1b => DecState::Esc,
                    0x0e => {
                        self.shifted = true;
                        DecState::Ground
                    }
                    0x0f => {
                        self.shifted = false;
                        DecState::Ground
                    }
                    0x5f..=0x7e if (if self.shifted { self.g1 } else { self.g0 }) => {
                        let mut tmp = [0u8; 4];
                        out.extend_from_slice(
                            DEC_GLYPHS[(b - 0x5f) as usize]
                                .encode_utf8(&mut tmp)
                                .as_bytes(),
                        );
                        DecState::Ground
                    }
                    _ => {
                        out.push(b);
                        DecState::Ground
                    }
                },
                DecState::Esc => match b {
                    b'(' => DecState::Designate(false),
                    b')' => DecState::Designate(true),
                    b'[' => {
                        out.extend_from_slice(b"\x1b[");
                        DecState::Csi
                    }
                    b']' | b'P' | b'_' => {
                        out.extend_from_slice(&[0x1b, b]);
                        DecState::Osc
                    }
                    _ => {
                        out.extend_from_slice(&[0x1b, b]);
                        DecState::Ground
                    }
                },
                DecState::Designate(g1) => {
                    if g1 {
                        self.g1 = b == b'0'
                    } else {
                        self.g0 = b == b'0'
                    }
                    DecState::Ground
                }
                DecState::Csi => {
                    out.push(b);
                    if (0x40..=0x7e).contains(&b) {
                        DecState::Ground
                    } else {
                        DecState::Csi
                    }
                }
                DecState::Osc => {
                    out.push(b);
                    match b {
                        0x07 => DecState::Ground,
                        0x1b => DecState::OscEsc,
                        _ => DecState::Osc,
                    }
                }
                DecState::OscEsc => {
                    out.push(b);
                    DecState::Ground
                }
            };
        }
        out
    }
}

// ------------------------------------------------------------- windows ----

/// What the app tells the terminal besides screen content.
#[derive(Default)]
pub struct Events {
    pub title: Option<String>,
    pub bell: bool,
}

impl vt100::Callbacks for Events {
    fn set_window_title(&mut self, _: &mut vt100::Screen, title: &[u8]) {
        let t = String::from_utf8_lossy(title).trim().to_string();
        self.title = (!t.is_empty()).then_some(t);
    }
    fn audible_bell(&mut self, _: &mut vt100::Screen) {
        self.bell = true;
    }
}

pub type Parser = vt100::Parser<Events>;

pub struct Win {
    pub id: usize,
    pub name: String,
    pub glyph: String,
    pub nerd: String,
    pub rect: Rect,
    /// Some while maximised, snapped or tiled: the free-floating rect to go back to.
    pub restore: Option<Rect>,
    pub minimized: bool,
    pub born: Instant,
    pub parser: Arc<Mutex<Parser>>,
    writer: Box<dyn Write + Send>,
    master: Box<dyn MasterPty + Send>,
    pub child: Box<dyn Child + Send + Sync>,
    /// What was typed since the last Enter, while it is plain typing (no
    /// arrows, tab or history): to catch vim's `:q` at a shell prompt.
    pub typed: String,
    pub typed_plain: bool,
}

pub fn nz(v: u16) -> NonZeroU16 {
    NonZeroU16::new(v.max(1)).unwrap()
}

pub fn inner_of(r: Rect) -> Rect {
    Rect::new(
        r.x + 1,
        r.y + 1,
        r.width.saturating_sub(2),
        r.height.saturating_sub(2),
    )
}

impl Win {
    pub fn spawn(
        app: &AppEntry,
        rect: Rect,
        id: usize,
        tx: mpsc::Sender<()>,
        cwd: Option<&Path>,
    ) -> Result<Self, Box<dyn std::error::Error>> {
        let inner = inner_of(rect);
        let pair = native_pty_system().openpty(PtySize {
            rows: inner.height.max(1),
            cols: inner.width.max(1),
            pixel_width: 0,
            pixel_height: 0,
        })?;

        let mut cmd = match app.cmd.split_first() {
            Some((prog, args)) => {
                let mut c = CommandBuilder::new(prog);
                c.args(args);
                c
            }
            None => CommandBuilder::new_default_prog(),
        };
        cmd.env("TERM", "xterm-256color");
        cmd.env("COLORTERM", "truecolor");
        cmd.env("TUIDESK", "1");
        for (k, v) in crate::tools::env() {
            cmd.env(k, v);
        }
        match cwd {
            Some(dir) => cmd.cwd(dir),
            None => {
                if let Some(home) = std::env::var_os("HOME") {
                    cmd.cwd(home);
                }
            }
        }
        let child = pair.slave.spawn_command(cmd)?;
        drop(pair.slave);

        let parser = Arc::new(Mutex::new(vt100::Parser::new_with_callbacks(
            nz(inner.height),
            nz(inner.width),
            crate::theme::scrollback(),
            Events::default(),
        )));
        let mut reader = pair.master.try_clone_reader()?;
        let writer = pair.master.take_writer()?;

        let p = parser.clone();
        thread::spawn(move || {
            let mut buf = [0u8; 16 * 1024];
            let mut dec = DecGraphics::default();
            loop {
                match reader.read(&mut buf) {
                    Ok(0) | Err(_) => break,
                    Ok(n) => {
                        let bytes = dec.filter(&buf[..n]);
                        let mut parser = p.lock().unwrap();
                        // while scrolled back, keep the same lines in view as
                        // new output pushes rows into the history
                        let (offset, before) = (
                            parser.screen().scrollback(),
                            parser.screen().scrollback_len(),
                        );
                        parser.process(&bytes);
                        if offset > 0 {
                            let grown = parser.screen().scrollback_len().saturating_sub(before);
                            parser.screen_mut().set_scrollback(offset + grown);
                        }
                        drop(parser);
                        let _ = tx.send(());
                    }
                }
            }
            let _ = tx.send(());
        });

        Ok(Win {
            id,
            name: app.name.clone(),
            glyph: app.glyph.clone(),
            nerd: app.nerd.clone(),
            rect,
            restore: None,
            minimized: false,
            born: Instant::now(),
            parser,
            writer,
            master: pair.master,
            child,
            typed: String::new(),
            typed_plain: true,
        })
    }

    /// The folder this window's app is working in: the foreground process's
    /// (say, an editor started after a `cd`), else the shell's.
    pub fn cwd(&self) -> Option<PathBuf> {
        let foreground = self.foreground().and_then(|p| u32::try_from(p).ok());
        [foreground, self.child.process_id()]
            .into_iter()
            .flatten()
            .find_map(process_cwd)
    }

    /// The terminal's foreground process group: the shell at its prompt, or
    /// the program it is running.
    fn foreground(&self) -> Option<libc::pid_t> {
        foreground_group(&*self.master, self.child.process_id())
    }

    /// Whether the shell itself is in the foreground (at its prompt), not a
    /// program it started.
    pub fn at_shell(&self) -> bool {
        match (self.foreground(), self.child.process_id()) {
            (Some(fg), Some(shell)) => u32::try_from(fg).is_ok_and(|fg| fg == shell),
            _ => false,
        }
    }

    pub fn set_rect(&mut self, rect: Rect) {
        let resized = rect.width != self.rect.width || rect.height != self.rect.height;
        self.rect = rect;
        if resized {
            let i = inner_of(rect);
            let _ = self.master.resize(PtySize {
                rows: i.height.max(1),
                cols: i.width.max(1),
                pixel_width: 0,
                pixel_height: 0,
            });
            self.parser
                .lock()
                .unwrap()
                .set_size(nz(i.height), nz(i.width));
        }
    }

    /// Forward a mouse event to the app if it asked for mouse reporting.
    /// `clamp` keeps coordinates inside the window (for captured drags).
    /// Returns true if the app consumed it.
    pub fn mouse(&mut self, m: &MouseEvent, clamp: bool) -> bool {
        let inner = inner_of(self.rect);
        let p = Position::new(m.column, m.row);
        if !clamp && !inner.contains(p) {
            return false;
        }
        let col = p.x.clamp(inner.x, inner.right().saturating_sub(1)) - inner.x;
        let row = p.y.clamp(inner.y, inner.bottom().saturating_sub(1)) - inner.y;
        let (mode, enc) = {
            let parser = self.parser.lock().unwrap();
            (
                parser.screen().mouse_protocol_mode(),
                parser.screen().mouse_protocol_encoding(),
            )
        };
        match mouse_bytes(mode, enc, m.kind, m.modifiers, col, row) {
            Some(bytes) => {
                self.send(&bytes);
                true
            }
            None => false,
        }
    }

    /// How many lines back from the live screen the view is.
    pub fn scrolled(&self) -> usize {
        self.parser.lock().unwrap().screen().scrollback()
    }

    /// Scroll the view by `lines` (positive: back into history). Full-screen
    /// apps have no history; returns false so the caller can do otherwise.
    pub fn scroll_by(&self, lines: isize) -> bool {
        let mut parser = self.parser.lock().unwrap();
        let screen = parser.screen_mut();
        if screen.alternate_screen() {
            return false;
        }
        let to = (screen.scrollback() as isize + lines).max(0) as usize;
        screen.set_scrollback(to);
        true
    }

    /// Back to the live screen (on typing).
    pub fn scroll_to_bottom(&self) {
        let mut parser = self.parser.lock().unwrap();
        if parser.screen().scrollback() > 0 {
            parser.screen_mut().set_scrollback(0);
        }
    }

    /// Lines visible in the window.
    pub fn rows(&self) -> u16 {
        inner_of(self.rect).height
    }

    /// The text between two (row, col) points of the view, both included.
    pub fn text_between(&self, a: (u16, u16), b: (u16, u16)) -> String {
        let (start, end) = if a <= b { (a, b) } else { (b, a) };
        let parser = self.parser.lock().unwrap();
        let text = parser
            .screen()
            .contents_between(start.0, start.1, end.0, end.1 + 1);
        // trailing blanks on each line are padding, not text
        text.lines()
            .map(str::trim_end)
            .collect::<Vec<_>>()
            .join("\n")
    }

    pub fn wants_mouse(&self) -> bool {
        self.parser.lock().unwrap().screen().mouse_protocol_mode() != vt100::MouseProtocolMode::None
    }

    pub fn icon(&self) -> &str {
        crate::theme::icon(&self.glyph, &self.nerd)
    }

    /// "Name · title the app set", or just the name.
    pub fn title(&self) -> String {
        match &self.parser.lock().unwrap().callbacks().title {
            Some(t) if t != &self.name => format!("{} · {t}", self.name),
            _ => self.name.clone(),
        }
    }

    pub fn take_bell(&self) -> bool {
        std::mem::take(&mut self.parser.lock().unwrap().callbacks_mut().bell)
    }

    pub fn send(&mut self, bytes: &[u8]) {
        let _ = self.writer.write_all(bytes);
        let _ = self.writer.flush();
    }
}

impl Drop for Win {
    /// Close the window the way a terminal does: hang up its programs, so
    /// shells save their history and exit. Nothing here may block, or
    /// quitting tuidesk could hang.
    fn drop(&mut self) {
        if let Ok(Some(_)) = self.child.try_wait() {
            return;
        }
        let shell = self.child.process_id().map(|p| p as libc::pid_t);
        let foreground = self.foreground();
        for group in [foreground, shell].into_iter().flatten().filter(|&p| p > 0) {
            // SAFETY: plain signal sends to processes this window started
            unsafe {
                libc::kill(-group, libc::SIGHUP);
                libc::kill(group, libc::SIGHUP);
            }
        }
        // portable-pty writes an EOF to the pty when its writer is dropped;
        // never wait on that.
        if let Some(fd) = self.master.as_raw_fd() {
            // SAFETY: fcntl on a file descriptor this window owns
            unsafe {
                let flags = libc::fcntl(fd, libc::F_GETFL);
                if flags >= 0 {
                    libc::fcntl(fd, libc::F_SETFL, flags | libc::O_NONBLOCK);
                }
            }
        }
        // give the programs a moment to go; then make sure
        for _ in 0..20 {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        let _ = self.child.kill();
        let _ = self.child.try_wait();
    }
}

/// Encode a key press the way xterm would.
pub fn key_bytes(k: &KeyEvent, app_cursor: bool) -> Vec<u8> {
    let ctrl = k.modifiers.contains(KeyModifiers::CONTROL);
    let alt = k.modifiers.contains(KeyModifiers::ALT);
    let shift = k.modifiers.contains(KeyModifiers::SHIFT);
    let modcode = 1 + shift as u8 + 2 * alt as u8 + 4 * ctrl as u8;

    let cursor = |ch: char| -> Vec<u8> {
        if modcode > 1 {
            format!("\x1b[1;{modcode}{ch}").into_bytes()
        } else if app_cursor {
            format!("\x1bO{ch}").into_bytes()
        } else {
            format!("\x1b[{ch}").into_bytes()
        }
    };
    let tilde = |n: u8| -> Vec<u8> {
        if modcode > 1 {
            format!("\x1b[{n};{modcode}~").into_bytes()
        } else {
            format!("\x1b[{n}~").into_bytes()
        }
    };

    let mut out = match k.code {
        KeyCode::Char(c) if ctrl => {
            let b = match c.to_ascii_lowercase() {
                l @ 'a'..='z' => l as u8 - b'a' + 1,
                ' ' | '@' | '2' => 0,
                '[' | '3' => 27,
                '\\' | '4' => 28,
                ']' | '5' => 29,
                '^' | '6' => 30,
                '_' | '7' | '-' => 31,
                _ => return Vec::new(),
            };
            vec![b]
        }
        KeyCode::Char(c) => c.to_string().into_bytes(),
        KeyCode::Enter => vec![b'\r'],
        KeyCode::Tab => vec![b'\t'],
        KeyCode::BackTab => b"\x1b[Z".to_vec(),
        KeyCode::Backspace => vec![0x7f],
        KeyCode::Esc => vec![0x1b],
        KeyCode::Up => cursor('A'),
        KeyCode::Down => cursor('B'),
        KeyCode::Right => cursor('C'),
        KeyCode::Left => cursor('D'),
        KeyCode::Home => cursor('H'),
        KeyCode::End => cursor('F'),
        KeyCode::Insert => tilde(2),
        KeyCode::Delete => tilde(3),
        KeyCode::PageUp => tilde(5),
        KeyCode::PageDown => tilde(6),
        KeyCode::F(n @ 1..=4) => format!("\x1bO{}", b"PQRS"[n as usize - 1] as char).into_bytes(),
        KeyCode::F(n @ 5..=12) => tilde([15, 17, 18, 19, 20, 21, 23, 24][n as usize - 5]),
        _ => Vec::new(),
    };
    if alt
        && matches!(
            k.code,
            KeyCode::Char(_) | KeyCode::Backspace | KeyCode::Enter
        )
        && !out.is_empty()
    {
        out.insert(0, 0x1b);
    }
    out
}

/// Encode a mouse event as xterm would, honouring the app's requested mode.
/// `col`/`row` are 0-based inside the window.
pub fn mouse_bytes(
    mode: vt100::MouseProtocolMode,
    enc: vt100::MouseProtocolEncoding,
    kind: MouseEventKind,
    mods: KeyModifiers,
    col: u16,
    row: u16,
) -> Option<Vec<u8>> {
    use vt100::MouseProtocolMode as M;
    let btn_code = |b: MouseButton| match b {
        MouseButton::Left => 0u16,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
    };
    // (button code, is_release)
    let (mut code, release) = match kind {
        MouseEventKind::Down(b) => (btn_code(b), false),
        MouseEventKind::Up(b) if mode != M::Press => (btn_code(b), true),
        MouseEventKind::Drag(b) if matches!(mode, M::ButtonMotion | M::AnyMotion) => {
            (btn_code(b) + 32, false)
        }
        MouseEventKind::Moved if mode == M::AnyMotion => (3 + 32, false),
        MouseEventKind::ScrollUp => (64, false),
        MouseEventKind::ScrollDown => (65, false),
        MouseEventKind::ScrollLeft => (66, false),
        MouseEventKind::ScrollRight => (67, false),
        _ => return None,
    };
    if mode == M::None {
        return None;
    }
    if mods.contains(KeyModifiers::SHIFT) {
        code += 4;
    }
    if mods.contains(KeyModifiers::ALT) {
        code += 8;
    }
    if mods.contains(KeyModifiers::CONTROL) {
        code += 16;
    }
    let (x, y) = (col + 1, row + 1);
    Some(match enc {
        vt100::MouseProtocolEncoding::Sgr => {
            format!("\x1b[<{code};{x};{y}{}", if release { 'm' } else { 'M' }).into_bytes()
        }
        legacy => {
            // old protocols can't say which button was released
            let code = if release { 3 + (code & !3) } else { code };
            let mut out = b"\x1b[M".to_vec();
            for v in [code, x, y] {
                let v = (v + 32) as u32;
                if legacy == vt100::MouseProtocolEncoding::Utf8 {
                    let c = char::from_u32(v.min(2047)).unwrap_or(' ');
                    out.extend_from_slice(c.to_string().as_bytes());
                } else {
                    out.push(v.min(255) as u8);
                }
            }
            out
        }
    })
}

/// Linux answers tcgetpgrp on the pty's master side.
#[cfg(not(target_os = "macos"))]
fn foreground_group(master: &dyn MasterPty, _shell: Option<u32>) -> Option<libc::pid_t> {
    master.process_group_leader()
}

/// macOS answers tcgetpgrp only on the caller's own controlling terminal,
/// which a pane's pty is not, so ask the kernel which group holds the
/// shell's terminal.
#[cfg(target_os = "macos")]
fn foreground_group(master: &dyn MasterPty, shell: Option<u32>) -> Option<libc::pid_t> {
    let from_shell = shell.and_then(|pid| {
        let mut info: libc::proc_bsdinfo = unsafe { std::mem::zeroed() };
        let size = std::mem::size_of::<libc::proc_bsdinfo>() as libc::c_int;
        // SAFETY: the buffer is a zeroed proc_bsdinfo of exactly `size` bytes
        let got = unsafe {
            libc::proc_pidinfo(
                pid as libc::c_int,
                libc::PROC_PIDTBSDINFO,
                0,
                (&mut info as *mut libc::proc_bsdinfo).cast(),
                size,
            )
        };
        (got == size)
            .then_some(info.e_tpgid as libc::pid_t)
            .filter(|&g| g > 0)
    });
    from_shell.or_else(|| master.process_group_leader())
}

#[cfg(target_os = "linux")]
fn process_cwd(pid: u32) -> Option<PathBuf> {
    std::fs::read_link(format!("/proc/{pid}/cwd"))
        .ok()
        .filter(|p| p.is_dir())
}

#[cfg(target_os = "macos")]
fn process_cwd(pid: u32) -> Option<PathBuf> {
    use std::os::unix::ffi::OsStrExt;
    let mut info: libc::proc_vnodepathinfo = unsafe { std::mem::zeroed() };
    let size = std::mem::size_of::<libc::proc_vnodepathinfo>() as libc::c_int;
    // SAFETY: the buffer is a zeroed proc_vnodepathinfo of exactly `size` bytes
    let got = unsafe {
        libc::proc_pidinfo(
            pid as libc::c_int,
            libc::PROC_PIDVNODEPATHINFO,
            0,
            (&mut info as *mut libc::proc_vnodepathinfo).cast(),
            size,
        )
    };
    if got != size {
        return None;
    }
    // SAFETY: the kernel writes a NUL-terminated path into vip_path
    let raw =
        unsafe { std::ffi::CStr::from_ptr(info.pvi_cdir.vip_path.as_ptr().cast::<libc::c_char>()) };
    let path = PathBuf::from(std::ffi::OsStr::from_bytes(raw.to_bytes()));
    path.is_dir().then_some(path)
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn process_cwd(_pid: u32) -> Option<PathBuf> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn windows_start_in_the_given_folder_and_report_it() {
        let dir = std::env::temp_dir().canonicalize().unwrap();
        let app = AppEntry {
            name: "sh".into(),
            glyph: ">".into(),
            nerd: ">".into(),
            cmd: vec!["sleep".into(), "5".into()],
        };
        let (tx, _rx) = mpsc::channel();
        let mut w = Win::spawn(&app, Rect::new(0, 0, 40, 10), 1, tx, Some(&dir)).unwrap();
        let mut seen = None;
        for _ in 0..50 {
            seen = w.cwd();
            if seen.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(20));
        }
        let _ = w.child.kill();
        assert_eq!(seen.map(|p| p.canonicalize().unwrap()), Some(dir));
    }

    /// `:q` and `:qa` only count at the shell's prompt, so this has to
    /// tell the shell from a program it runs, on Linux and on macOS.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    fn knows_when_the_shell_is_at_its_prompt() {
        let app = AppEntry {
            name: "sh".into(),
            glyph: ">".into(),
            nerd: ">".into(),
            cmd: vec!["sh".into(), "-i".into()],
        };
        let (tx, _rx) = mpsc::channel();
        let mut w = Win::spawn(&app, Rect::new(0, 0, 60, 10), 1, tx, None).unwrap();
        let wait = |w: &Win, want: bool| {
            (0..150).any(|_| {
                std::thread::sleep(std::time::Duration::from_millis(20));
                w.at_shell() == want
            })
        };
        assert!(wait(&w, true), "shell at its prompt");
        w.send(b"sleep 3\n");
        assert!(wait(&w, false), "sleep in the foreground");
        assert!(wait(&w, true), "back at the prompt");
        let _ = w.child.kill();
    }

    #[test]
    fn dec_graphics_maps_line_drawing() {
        let mut f = DecGraphics::default();
        // ESC(0 on, "lqk", ESC(B off, then plain "lqk"
        let out = f.filter(b"\x1b(0lqk\x1b(Blqk");
        assert_eq!(String::from_utf8(out).unwrap(), "┌─┐lqk");
    }

    #[test]
    fn dec_graphics_shift_out_and_split_reads() {
        let mut f = DecGraphics::default();
        let mut out = f.filter(b"\x1b)");
        out.extend(f.filter(b"0\x0ex\x0fx"));
        assert_eq!(String::from_utf8(out).unwrap(), "│x");
    }

    #[test]
    fn dec_graphics_leaves_escape_sequences_alone() {
        let mut f = DecGraphics::default();
        let out = f.filter(b"\x1b(0\x1b[1;31mq\x1b]0;title\x07q");
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "\x1b[1;31m─\x1b]0;title\x07─"
        );
    }

    #[test]
    fn mouse_sgr_and_modes() {
        use vt100::{MouseProtocolEncoding as E, MouseProtocolMode as M};
        let down = MouseEventKind::Down(MouseButton::Left);
        let up = MouseEventKind::Up(MouseButton::Left);
        assert_eq!(
            mouse_bytes(M::PressRelease, E::Sgr, down, KeyModifiers::NONE, 4, 2).unwrap(),
            b"\x1b[<0;5;3M"
        );
        assert_eq!(
            mouse_bytes(M::PressRelease, E::Sgr, up, KeyModifiers::NONE, 4, 2).unwrap(),
            b"\x1b[<0;5;3m"
        );
        assert!(mouse_bytes(M::Press, E::Sgr, up, KeyModifiers::NONE, 4, 2).is_none());
        assert!(mouse_bytes(M::None, E::Sgr, down, KeyModifiers::NONE, 4, 2).is_none());
        assert_eq!(
            mouse_bytes(M::PressRelease, E::Default, up, KeyModifiers::NONE, 0, 0).unwrap(),
            b"\x1b[M#!!"
        );
    }
}
