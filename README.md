# tuidesk

[![CI](https://github.com/Zzareb/tuidesk/actions/workflows/ci.yml/badge.svg?branch=main&event=push)](https://github.com/Zzareb/tuidesk/actions/workflows/ci.yml)
[![Release](https://img.shields.io/github/v/release/Zzareb/tuidesk)](https://github.com/Zzareb/tuidesk/releases/latest)

A tiling workspace inside your terminal: split panes in ready-made layouts,
tabs, clock and system widgets, a Spotlight-style find bar over your apps and
files, and real terminal apps (htop, mc, vim, bash, ...) in every pane. There
is a floating desktop too, with wallpapers, a dock and frosted-glass windows
you drag and snap with the mouse.

On first run tuidesk asks which layout you want (Tall, Wide, Grid, Columns,
Rows, or the floating Desktop) and remembers it.

Styled with [Catppuccin](https://catppuccin.com) and shipped with
JetBrains Mono Nerd Font built in.

![Tiling mode](screenshots/08-tiling.png)

| | |
|---|---|
| ![Windows](screenshots/02-windows.png) | ![Launcher](screenshots/03-launcher.png) |
| ![Snapping](screenshots/04-snap-preview.png) | ![Snapped](screenshots/05-snapped.png) |
| ![Latte, tiled](screenshots/06-latte-tiled.png) | ![Shortcuts](screenshots/07-shortcuts.png) |
| ![Desktop](screenshots/01-desktop.png) | ![Layouts](screenshots/09-tiling-layouts.png) |
| ![Find bar](screenshots/10-find.png) | ![Edit and view](screenshots/11-edit-and-view.png) |

## Features

- **Real apps in windows.** Each window is a pseudo-terminal, so anything that
  runs in a terminal runs here, mouse included (SGR, UTF-8 and X10 mouse
  modes). Window titles follow the app (`OSC 0/2`), and a bell in a
  background window gives it an attention marker and a toast.
- **One key for everything.** `Ctrl+G` shows a bar of short keys (`v` split,
  `h` `j` `k` `l` move, `q` quit…); `?` lists them all. See [Keys](#keys).
- **Find bar** (`Ctrl+G` `s`, or just start typing on the desktop). One search
  over apps, open windows, files in your home folder (ranked by fzf) and
  settings, in sections, with a syntax-highlighted preview of the selected
  file. `Enter` edits it, `Alt+Enter` opens it read-only, `Ctrl+T` opens it
  (or an app) in a new tab. "Edit settings" and "Edit apps" open the config
  files.
- **Tiling mode**, the default (`Ctrl+G` `d` switches to the desktop and back).
  Terminals that split the screen: Tall, Wide, Grid, Columns and Rows layouts,
  manual splits, zoom and tabs. Drag a border, or press `Ctrl+G`
  `Shift+arrows`, to resize; `Ctrl+G` `=` evens sizes out. Your windows move across when you switch.
  A new pane or window opens in the folder the focused one is working in
  (even when an editor is running there), else where you started tuidesk.
- **Scrollback, select and copy.** Each terminal keeps 3,000 lines of
  history (set `scrollback` in settings.conf): scroll with the wheel or `Shift+PgUp` / `Shift+PgDn`, and typing
  jumps back to the bottom. Drag across text to copy it to your clipboard.
- **Widget panes.** A Clock (the desktop's big clock, date and system line)
  and a System pane (CPU and memory bars, a CPU history graph, load and
  uptime) tile next to your terminals.
- **Syntax highlighting** for Python, JSON, YAML, PHP, JavaScript, Rust, Go,
  shell, HTML, SQL, Markdown, INI/TOML and more, in Catppuccin colours. CSV
  and TSV show as aligned, coloured columns. `tuidesk view FILE` is a pager
  with search; `tuidesk view --print FILE` prints highlighted text.
- **micro and fzf built in.** The [micro](https://micro-editor.github.io)
  editor and [fzf](https://github.com/junegunn/fzf) are bundled and unpacked on
  first run, with a matching Catppuccin theme (see below).
- **Window management** (desktop mode). Drag to move, drag the corner to resize, double-click
  the title to maximize. Drag to the top edge to maximize, or to a side to snap
  to half the screen, with a preview. `Ctrl+G` `g` tiles every window.
- **Catppuccin, four flavours.** Mocha, Macchiato, Frappé and Latte, with the
  official ANSI palette, so apps match the desktop.
- **Three wallpapers.** Sunset, Aurora and Mist, drawn with half-block pixels.
- **Clock widget** with the date, load, memory and uptime.
- **Nerd Font mode.** Round pill ends and Nerd Font icons, for terminals that
  use a Nerd Font. The bundled font has everything it needs.

## Install

### Install script

On Linux or macOS (x86_64 or Arm):

```bash
curl -fsSL https://raw.githubusercontent.com/Zzareb/tuidesk/main/install.sh | bash
```

It downloads the binary for your machine from the latest release, checks its
SHA-256 (and its build attestation when `gh` is signed in), and installs it to
`~/.local/bin`. Run it again to update. Without a matching build it compiles
from source with cargo.

```bash
curl -fsSL https://raw.githubusercontent.com/Zzareb/tuidesk/main/install.sh | TUIDESK_VERSION=v1.0.3 bash   # a given release
curl -fsSL https://raw.githubusercontent.com/Zzareb/tuidesk/main/install.sh | TUIDESK_BIN_DIR=/usr/local/bin bash  # elsewhere
curl -fsSL https://raw.githubusercontent.com/Zzareb/tuidesk/main/install.sh | bash -s -- --from-source  # build with cargo
```

### Homebrew

On macOS or Linux:

```bash
brew tap zzareb/tuidesk https://github.com/Zzareb/tuidesk
```

```bash
brew install tuidesk
```

`brew upgrade tuidesk` picks up new releases.

### Download

To do it by hand: [releases](https://github.com/Zzareb/tuidesk/releases/latest)
have ready-made binaries with micro and fzf built in:

| System | File |
|---|---|
| Linux x86_64 (static, any distribution) | `tuidesk-vX.Y.Z-x86_64-unknown-linux-musl.tar.gz` |
| Linux Arm64 (static) | `tuidesk-vX.Y.Z-aarch64-unknown-linux-musl.tar.gz` |
| macOS Apple silicon | `tuidesk-vX.Y.Z-aarch64-apple-darwin.tar.gz` |
| macOS Intel | `tuidesk-vX.Y.Z-x86_64-apple-darwin.tar.gz` |

For example, on a Linux x86_64 machine or server:

```bash
curl -LO https://github.com/Zzareb/tuidesk/releases/latest/download/SHA256SUMS
```

```bash
tag=$(curl -sI https://github.com/Zzareb/tuidesk/releases/latest | sed -n 's#^location: .*/tag/\(v[^[:space:]]*\).*#\1#ip')
curl -LO "https://github.com/Zzareb/tuidesk/releases/download/$tag/tuidesk-$tag-x86_64-unknown-linux-musl.tar.gz"
```

```bash
sha256sum --ignore-missing -c SHA256SUMS
tar xzf tuidesk-*-x86_64-unknown-linux-musl.tar.gz
install -m 755 tuidesk-*/tuidesk ~/.local/bin/
```

The Linux builds are statically linked, so the same file works on any
distribution, old servers included. On macOS, clear the quarantine flag once
with `xattr -d com.apple.quarantine tuidesk` if Gatekeeper blocks the
unsigned binary.

### From source

Needs Rust 1.85 or newer, on Linux or macOS.

```bash
cargo install --path .
```

### First run

The first time you start `tuidesk`, it asks how your terminals should share
the screen:

![Layout picker](screenshots/00-first-run.png)

| Choice | Panes |
|---|---|
| **Tall** | One main pane on the left, the rest stacked on the right |
| **Wide** | One main pane on top, the rest side by side below |
| **Grid** | Equal panes in rows and columns |
| **Columns** | Every pane side by side |
| **Rows** | Every pane stacked |
| **Desktop** | No tiling: floating windows on a wallpaper, with a dock |

Pick with the arrows, `1`–`6` or the mouse, then press `Enter` (`Esc` keeps
Tall). The choice is saved to `settings.conf` as `mode` and `layout`, so
later runs go straight in. Change it any time:

- `Ctrl+G` `g` / `Ctrl+G` `G` cycle layouts, or search "layout" in the find
  bar. The last one you use becomes the default for new tabs.
- `Ctrl+G` `d` switches between tiling and the desktop for this session;
  the setting (or the "Desktop mode" item in the find bar) keeps it.
- `tuidesk --tiles` or `tuidesk --desktop` start in that mode and remember it.
- Delete `~/.config/tuidesk/settings.conf` to see the picker again.

### Font

tuidesk carries JetBrains Mono Nerd Font Mono inside its binary. The terminal
draws the text, not tuidesk, so the font has to be set in the terminal.
tuidesk can do that for you:

```bash
tuidesk --window
```

This installs the font if needed and opens tuidesk in a new window of kitty,
WezTerm, Alacritty, Ghostty, foot or xterm (`$TERMINAL` first, if it is one of
them) with the font set and Nerd Font mode on. `TUIDESK_FONT_SIZE` changes
the size (default 12).

`tuidesk --install-font` installs the font and adds a "tuidesk" entry to your
app menu that runs `tuidesk --window`. To use the font in a terminal you
already have open, set its font to **JetBrainsMono Nerd Font Mono** and turn
on **Nerd Font mode** from the launcher (or start with `TUIDESK_NERD_FONT=1`).

Without it, tuidesk falls back to plain glyphs that any good monospace font has.

### Over SSH

tuidesk is an ordinary terminal program, so it works over SSH, mouse included.
The apps and the clock widget's load and memory figures come from the remote
machine; the font comes from your local terminal. To get both, run this on
your own machine:

```bash
tuidesk --window ssh -t myserver TUIDESK_NERD_FONT=1 tuidesk
```

`--window` runs any command you give it in place of tuidesk. Nerd Font mode
also sticks once you turn it on from the launcher, since it is saved in the
remote `settings.conf`.

## Keys

One key opens everything: **`Ctrl+G`**. It puts tuidesk in command mode,
shows a bar of the keys, and plain letters then act on tuidesk instead of the
app:

```
Ctrl+G  v      split          Ctrl+G  s      find
Ctrl+G  l l h  move around    Ctrl+G  q      quit
```

- Moving, resizing, zooming and switching layouts or tabs keep the mode on, so
  you can press `l` `l` `h` in a row. Anything else (split, new, close, find)
  runs once and hands the keys back. `Esc` leaves at any time.
- `?` shows every key. `F1` opens the mode with that list already showing.
- Holding Ctrl makes no difference: `Ctrl+G` `Ctrl+S` is the same as
  `Ctrl+G` `S`.
- `Ctrl+G` twice sends `Ctrl+G` to the app (micro and nano use it for help).
  Pick another key with `prefix = ctrl+b` (or `ctrl+space`, `f2`, `none`) in
  settings.conf.
- **Alt+key** does the same as `Ctrl+G` then key, if your terminal sends Alt.
  The Alt keys shells and editors use go to the app instead: `Alt+B` `C` `D`
  `F` `L` `R` `T` `U` `Y` `.` (and `Alt+H` `J` `K` in tiling). For those, use
  `Alt+S` (find), `Alt+arrows` (focus), `Alt+Shift+T` (tab) and
  `Alt+Shift+D` (mode).

### Tiling mode

`Ctrl+G`, then:

| Key | Action |
|---|---|
| `Enter` | New terminal (follows the layout) |
| `v` / `-` | Split side by side / stacked |
| `h` `j` `k` `l` or arrows | Focus the pane that way |
| `H` `J` `K` `L` | Swap with that pane |
| `Shift+arrows` | Move the border |
| `z` / `=` | Zoom the pane / even out sizes |
| `n` `p` / `Tab` | Next / previous pane |
| `x` | Close the pane |
| `g` / `G` | Next / previous layout |
| `t` | New tab |
| `1`…`9`, `[` `]` | Go to a tab |
| `s` / `Space` | Find bar |
| `d` | Desktop mode |
| `q` | Quit |
| `?` | Every key |
| `Esc` | Back to the app |

Drag a border to resize, double-click a title to zoom, and use the title's
buttons to split, zoom or close.

### Desktop mode

`Ctrl+G`, then:

| Key | Action |
|---|---|
| `Enter` | New terminal |
| `n` / `Tab` | Next window |
| arrows / `Shift+arrows` | Move / resize the window |
| `z` | Maximize or restore |
| `H` / `L` | Snap to the left / right half |
| `m` / `j` | Minimize / restore |
| `x` | Close the window |
| `g` | Tile all windows |
| `s` / `Space` | Launcher |
| `d` | Tiling mode |
| `q` | Quit |
| `?` | Every key |
| `Esc` | Back to the app |

### Quitting

Any of these:

- `Ctrl+G` `q`.
- `:qa` `Enter` at a shell prompt, as in vim. `:q` closes just that pane (the
  last one quits).
- `Ctrl+Q` twice at a shell prompt. In full-screen apps such as micro or vim,
  `Ctrl+Q` goes to the app.
- `exit` in the last shell.

### In every mode

Every other key goes to the focused app.

| Keys / mouse | Action |
|---|---|
| Wheel, `Shift+PgUp` / `Shift+PgDn` | Scroll back through the output |
| Typing | Jump back to the bottom |
| Drag in a terminal | Select text; letting go copies it |
| `Shift` + click or drag | Act on tuidesk instead of the app (select in mouse apps, move windows) |

In full-screen apps (vim, less, htop) the wheel scrolls the app instead.

Copying uses OSC 52, which most terminals support (kitty, WezTerm, iTerm2,
Ghostty, Alacritty, foot, Windows Terminal; xterm with `allowWindowOps`). It
also works over SSH. Inside tmux, run `set -g set-clipboard on`.

If a key does nothing in your terminal, `TUIDESK_KEYLOG=/tmp/keys.log
tuidesk` writes every key tuidesk receives to that file, to see what the
terminal sends.

**On a Mac**, `Ctrl+G` works everywhere with no setup. Option types symbols
(Option+S is ß or Ò) unless you make it act as Alt: in Ghostty, add
`macos-option-as-alt = left` to its config; in Terminal, Settings → Profiles →
Keyboard → "Use Option as Meta key"; in iTerm2, Profiles → Keys → Left Option
key: Esc+.

### Find bar

| Keys | Action |
|---|---|
| `Enter` | Open: edit a file, launch an app, run a setting |
| `Alt+Enter` | View the file read-only |
| `Ctrl+T` | Open in a new tab (tiling mode) |
| `↑` `↓` | Select |
| `Esc` | Close |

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
mode = tiling          # tiling or desktop; --tiles / --desktop switch it
layout = tall          # tall, wide, grid, columns, rows: how new tabs start
theme = mocha          # mocha, macchiato, frappe, latte
wallpaper = sunset     # sunset, aurora, mist
widget = on
round_caps = off       # Nerd Font mode
scrollback = 3000      # lines of history per terminal; about 10 MB per
                       # 100-column pane when full
prefix = ctrl+g        # opens the shortcuts panel; ctrl+<key>, f1-f12 or none
```

### Bundled micro and fzf

The build downloads pinned releases of micro 2.0.15 and fzf 0.76.0 from their
GitHub releases, checks their SHA-256 sums, and embeds them in the binary
(about 20 MB in all). On first run they unpack to `~/.local/share/tuidesk/bin`
(`~/Library/Application Support/tuidesk/bin` on macOS) and are put first on the
`PATH` of every app tuidesk starts.

- `EDITOR` and `VISUAL` default to micro when you have not set them.
- micro gets a Catppuccin colour scheme that follows the flavour, unless you
  already have your own `~/.config/micro`.
- fzf gets matching colours through `FZF_DEFAULT_OPTS`, unless you set it.
- Offline builds: point `TUIDESK_TOOLS_DIR` at a folder holding the release
  archives, or set `TUIDESK_NO_BUNDLE=1` to build without them (tuidesk then
  uses micro and fzf from your `PATH` if they are there).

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

## Development and releases

CI (`.github/workflows/ci.yml`) runs `cargo fmt --check`, Clippy with
warnings as errors, and the tests on Linux x86_64, Linux Arm64 and macOS, for
every push to `main` and every pull request.

To publish a release, bump `version` in `Cargo.toml`, commit, then push a
matching tag:

```bash
git tag v0.2.0 && git push origin v0.2.0
```

`.github/workflows/release.yml` checks that the tag matches `Cargo.toml`,
builds the four binaries above, smoke-tests them, and publishes a GitHub
release with the archives, `SHA256SUMS` and generated release notes. A tag
with a hyphen, such as `v0.2.0-rc.1`, becomes a pre-release. Each archive
gets a signed build attestation. For a full release the workflow then rewrites
`Formula/tuidesk.rb` with `scripts/homebrew-formula.sh` and commits it to
`main`, so `brew upgrade` sees the new version; pull before your next push. You
can also re-run it for an existing tag from the Actions tab (an older tag
leaves the formula alone).

## Licence

MIT, see `LICENSE`. The bundled font is under the SIL Open Font License 1.1,
see `assets/fonts/OFL.txt`. The bundled micro and fzf are MIT licensed, see
`assets/licenses/`.
