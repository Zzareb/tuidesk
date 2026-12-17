# tuidesk

A small desktop inside your terminal: wallpapers, a dock, a launcher with fuzzy
search, a clock widget, and real terminal apps (htop, mc, vim, bash, ...)
running in frosted-glass windows you can drag, snap and tile with the mouse.

Styled with [Catppuccin](https://catppuccin.com) and shipped with
JetBrains Mono Nerd Font built in.

![Desktop](screenshots/01-desktop.png)

| | |
|---|---|
| ![Windows](screenshots/02-windows.png) | ![Launcher](screenshots/03-launcher.png) |
| ![Snapping](screenshots/04-snap-preview.png) | ![Snapped](screenshots/05-snapped.png) |
| ![Latte, tiled](screenshots/06-latte-tiled.png) | ![Shortcuts](screenshots/07-shortcuts.png) |

## Features

- **Real apps in windows.** Each window is a pseudo-terminal, so anything that
  runs in a terminal runs here, mouse included (SGR, UTF-8 and X10 mouse
  modes). Window titles follow the app (`OSC 0/2`), and a bell in a
  background window gives it an attention marker and a toast.
- **Launcher** (`Alt+Space`, or just start typing on the desktop). Fuzzy search
  over apps, open windows, themes, wallpapers and settings.
- **Window management.** Drag to move, drag the corner to resize, double-click
  the title to maximize. Drag to the top edge to maximize, or to a side to snap
  to half the screen, with a preview. `Alt+G` tiles every window.
- **Catppuccin, four flavours.** Mocha, Macchiato, Frappé and Latte, with the
  official ANSI palette, so apps match the desktop.
- **Three wallpapers.** Sunset, Aurora and Mist, drawn with half-block pixels.
- **Clock widget** with the date, load, memory and uptime.
- **Nerd Font mode.** Round pill ends and Nerd Font icons, for terminals that
  use a Nerd Font. The bundled font has everything it needs.

## Install

Needs Rust 1.85 or newer, on Linux (macOS should work too).

```bash
cargo install --path .
```

### Font

tuidesk carries JetBrains Mono Nerd Font Mono inside its binary. To install it
for your user:

```bash
tuidesk --install-font
```

This copies the font to `~/.local/share/fonts/tuidesk` (on macOS,
`~/Library/Fonts/tuidesk`) and refreshes the font cache. Then set
**JetBrainsMono Nerd Font Mono** as your terminal's font, and turn on
**Nerd Font mode** from the launcher (or start with `TUIDESK_NERD_FONT=1`).

Without it, tuidesk falls back to plain glyphs that any good monospace font has.

## Keys

| Keys | Action |
|---|---|
| `Alt+Space` / `Alt+S` | Launcher |
| `Alt+/` | All shortcuts |
| `Alt+T` | New terminal |
| `Alt+N` / `Alt+Tab` | Next window |
| `Alt+W` | Close window |
| `Alt+M` | Minimize |
| `Alt+Enter` / `Alt+K` | Maximize or restore |
| `Alt+H` / `Alt+L` | Snap to the left or right half |
| `Alt+J` | Restore, then minimize |
| `Alt+G` | Tile all windows |
| `Alt+Arrows` | Move window |
| `Alt+Shift+Arrows` | Resize window |
| `Alt+Q` | Quit |

Every other key goes to the focused app. Hold `Shift` while clicking or
dragging to act on the desktop instead of the app.

## Configuration

Files live in `~/.config/tuidesk/` (or `$XDG_CONFIG_HOME/tuidesk/`).

`apps.conf` lists your apps, one per line, as `Name | icon | command`:

```
Terminal   | >_ | bash
Monitor    | ≈  | btop
Files      | ◫  | yazi
Editor     | ≡  | nvim
```

Without it, tuidesk picks the first installed of btop/htop/top, yazi/mc/ranger
and nvim/vim/nano, plus Python and `bc`.

`settings.conf` is written for you when you change something in the launcher:

```
theme = mocha          # mocha, macchiato, frappe, latte
wallpaper = sunset     # sunset, aurora, mist
widget = on
round_caps = off       # Nerd Font mode
```

## How it works

- [ratatui](https://ratatui.rs) draws the desktop; crossterm handles input.
- Each window runs its app in a pty from
  [portable-pty](https://crates.io/crates/portable-pty), and a reader thread
  feeds the output to a [vt100](https://crates.io/crates/vt100) parser.
- Each frame copies the parser's screen into the window, blending its colours
  with a blurred copy of what lies beneath to make the glass.
- Keys and mouse events are turned back into the escape sequences the app
  asked for.

## Screenshots

`screenshots/stage.sh` runs tuidesk in tmux, drives it with keys and mouse
events, and renders each capture to PNG with Playwright and the bundled font:

```bash
cargo build --release && ./screenshots/stage.sh
```

## Licence

MIT, see `LICENSE`. The bundled font is under the SIL Open Font License 1.1,
see `assets/fonts/OFL.txt`.
