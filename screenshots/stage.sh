#!/usr/bin/env bash
# Stage demo scenes in tmux and render them to PNG. Run from the repo root
# after `cargo build --release`. Each scene gets a throwaway config folder.
set -e
S=screenshots; W=132; H=40
CONF=$(mktemp); printf 'set -g default-terminal tmux-256color\nset -as terminal-features ",*:RGB"\nset -g status off\nset -g escape-time 0\n' > "$CONF"
k(){ tmux -L shot send-keys -t t "$@"; sleep 0.2; }
rep(){ n=$1; shift; for _ in $(seq "$n"); do k "$@"; done; }
mouse(){ tmux -L shot send-keys -t t -l "$(printf '\e[<%s;%s;%s%s' "$1" "$2" "$3" "$4")"; sleep 0.15; }
shot(){ sleep "${2:-1}"; tmux -L shot capture-pane -ept t > "$S/$1.ansi"; node "$S/ansi2png.js" "$S/$1.ansi" "$S/$1.png" $W $H; rm "$S/$1.ansi"; echo "  $1"; }
start(){ # theme wallpaper
  tmux -L shot kill-server 2>/dev/null || true
  CFG=$(mktemp -d); mkdir -p "$CFG/tuidesk"
  printf 'theme = %s\nwallpaper = %s\nwidget = on\nround_caps = on\n' "$1" "$2" > "$CFG/tuidesk/settings.conf"
  tmux -L shot -f "$CONF" new-session -d -s t -x $W -y $H "env XDG_CONFIG_HOME=$CFG ./target/release/tuidesk"
  sleep 1
}
term_demo(){
  k "clear; printf '\\e]0;~/projects/tuidesk\\a'" Enter
  k "clear; printf '\\e[1;35m◆ tuidesk\\e[0m · catppuccin\\n\\n'; for c in 1 2 3 4 5 6; do printf \"\\e[4\${c}m      \\e[0m \"; done; printf '\\n\\n'; ls --color=always -C -w 52 /" Enter
}

echo "Mocha · Sunset"
start mocha sunset
shot 01-desktop 1.5
k M-t; sleep 0.6; rep 12 M-S-Left; rep 8 M-S-Up; rep 8 M-Right; term_demo
k M-s; k m; k o; k n; k Enter; sleep 1; rep 18 M-S-Left; rep 9 M-S-Up; rep 26 M-Right; rep 11 M-Down
shot 02-windows 2
k M-Space; k t; k h; k e; shot 03-launcher 0.8; k Escape; k Escape
# drag the monitor's title to the left edge: snap preview
mouse 0 70 14 M; mouse 32 40 10 M; mouse 32 1 10 M
shot 04-snap-preview 0.6
mouse 0 1 10 m
k M-n; k M-l; shot 05-snapped 1.2

echo "Latte · Aurora"
start latte aurora
k M-t; sleep 0.5; term_demo
k M-Space; k f; k i; k l; k Enter; sleep 0.8
k M-Space; k m; k o; k n; k Enter; sleep 0.8
k M-g; shot 06-latte-tiled 1.5

echo "Macchiato · Mist"
start macchiato mist
k M-Space; k e; k d; k Enter; sleep 0.8; k M-k; sleep 0.3; k M-k
k M-/; shot 07-shortcuts 0.8

tmux -L shot kill-server; rm -f "$CONF"
