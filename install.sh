#!/usr/bin/env bash
# tuidesk installer.
#
#   curl -fsSL https://raw.githubusercontent.com/Zzareb/tuidesk/main/install.sh | bash
#   ./install.sh                from a clone: builds that checkout
#   ./install.sh --from-source  build with cargo instead of downloading
#
# It downloads the prebuilt binary from the latest GitHub release when one fits
# this machine (Linux or macOS, x86_64 or arm64) and checks its SHA-256.
# Otherwise it builds with cargo.
set -euo pipefail

REPO="${TUIDESK_GITHUB:-Zzareb/tuidesk}"
BIN_DIR="${TUIDESK_BIN_DIR:-$HOME/.local/bin}"
VERSION="${TUIDESK_VERSION:-}"
MIN_RUST="1.85"
FROM_SOURCE=0
TMPD="$(mktemp -d)"
trap 'rm -rf "$TMPD"' EXIT

say()  { printf '\033[1;34m==>\033[0m %s\n' "$*"; }
warn() { printf '\033[1;33mwarning:\033[0m %s\n' "$*" >&2; }
die()  { printf '\033[1;31merror:\033[0m %b\n' "$*" >&2; exit 1; }

usage() {
  cat <<USAGE
Usage: install.sh [--from-source]

Installs tuidesk: the prebuilt binary from the latest GitHub release when one
fits this machine, otherwise built from source with cargo.

  --from-source  build with cargo even if a prebuilt binary exists
  -h, --help     show this help

Environment:
  TUIDESK_BIN_DIR  where to put the binary ($BIN_DIR)
  TUIDESK_VERSION  a release to install instead of the latest, e.g. v1.0.3
USAGE
}

for arg in "$@"; do
  case "$arg" in
    --from-source) FROM_SOURCE=1 ;;
    -h|--help) usage; exit 0 ;;
    *) usage >&2; die "unknown option: $arg" ;;
  esac
done

# Run from a clone of tuidesk: build that checkout, it may hold unreleased changes.
script_dir=""
if [ -n "${BASH_SOURCE[0]:-}" ] && [ -f "${BASH_SOURCE[0]}" ]; then
  script_dir="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
fi
in_clone() { [ -n "$script_dir" ] && grep -qs '^name = "tuidesk"' "$script_dir/Cargo.toml"; }
in_clone && FROM_SOURCE=1

case "$VERSION" in
  ""|v*) ;;
  *) VERSION="v$VERSION" ;;
esac
if [ -n "$VERSION" ]; then
  RELEASES="https://github.com/$REPO/releases/download/$VERSION"
else
  RELEASES="https://github.com/$REPO/releases/latest/download"
fi

path_hint() {
  case ":$PATH:" in
    *":$1:"*) ;;
    *) warn "$1 is not on your PATH. Add this to your shell profile:
    export PATH=\"$1:\$PATH\"" ;;
  esac
}

# --- prebuilt binary --------------------------------------------------------
# The release target for this machine, or nothing.
release_target() {
  local os arch
  os="$(uname -s)"; arch="$(uname -m)"
  case "$arch" in
    x86_64|amd64) arch=x86_64 ;;
    arm64|aarch64) arch=aarch64 ;;
    *) return 1 ;;
  esac
  case "$os" in
    Linux) echo "$arch-unknown-linux-musl" ;;
    Darwin) echo "$arch-apple-darwin" ;;
    *) return 1 ;;
  esac
}

fetch() { # url dest
  if command -v curl >/dev/null; then curl -fsSL --proto '=https' --tlsv1.2 -o "$2" "$1"
  elif command -v wget >/dev/null; then wget -q -O "$2" "$1"
  else return 1; fi
}

sha256() {
  if command -v sha256sum >/dev/null; then sha256sum "$1" | awk '{print $1}'
  else shasum -a 256 "$1" | awk '{print $1}'; fi
}

install_prebuilt() {
  local target name want have dir
  target="$(release_target)" || { warn "no prebuilt binary for $(uname -s) $(uname -m)"; return 1; }
  # SHA256SUMS lists every archive, so it also gives this target's file name.
  if ! fetch "$RELEASES/SHA256SUMS" "$TMPD/SHA256SUMS"; then
    [ -z "$VERSION" ] || die "could not find release $VERSION: https://github.com/$REPO/releases"
    warn "could not download $RELEASES/SHA256SUMS"
    return 1
  fi
  read -r want name < <(grep -E "  \*?tuidesk-v[^ ]*-$target\.tar\.gz$" "$TMPD/SHA256SUMS" | head -n1) || true
  name="${name#\*}"
  [ -n "${name:-}" ] || { warn "the release has no build for $target"; return 1; }
  say "Downloading $name"
  fetch "$RELEASES/$name" "$TMPD/$name" || { warn "could not download $RELEASES/$name"; return 1; }
  have="$(sha256 "$TMPD/$name")"
  [ "$want" = "$have" ] || die "checksum mismatch for $name (expected $want, got $have)"
  say "Checksum verified"
  # The checksum comes from the same place as the archive; the attestation proves
  # GitHub Actions built it from this repository. Checked when gh is signed in.
  if command -v gh >/dev/null && gh auth status >/dev/null 2>&1; then
    if gh attestation verify "$TMPD/$name" --repo "$REPO" >/dev/null 2>&1; then
      say "Build attestation verified"
    else
      # Releases before 1.0.4 were published without one.
      local v="${name#tuidesk-v}"; v="${v%%-*}"
      if [ "$(printf '%s\n%s\n' 1.0.4 "$v" | sort -V | head -n1)" = 1.0.4 ]; then
        die "$name has no valid build attestation from $REPO; not installing it"
      fi
      warn "$name predates build attestations; relying on its checksum"
    fi
  fi
  tar -xzf "$TMPD/$name" -C "$TMPD"
  dir="$TMPD/${name%.tar.gz}"
  [ -x "$dir/tuidesk" ] || die "$name does not contain tuidesk"
  mkdir -p "$BIN_DIR"
  install -m 755 "$dir/tuidesk" "$BIN_DIR/tuidesk"
  say "Installed $("$BIN_DIR/tuidesk" --version) to $BIN_DIR/tuidesk"
  path_hint "$BIN_DIR"
}

# --- build from source ------------------------------------------------------
install_from_source() {
  if ! command -v cargo >/dev/null; then
    if [ -x "$HOME/.cargo/bin/cargo" ]; then
      export PATH="$HOME/.cargo/bin:$PATH"
    else
      die "Rust (cargo) is required to build tuidesk. Install it with:\n\n  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh\n\nthen open a new terminal and run this script again."
    fi
  fi
  local have
  have="$(rustc --version 2>/dev/null | awk '{print $2}')"
  if [ -n "$have" ] && [ "$(printf '%s\n%s\n' "$MIN_RUST" "$have" | sort -V | head -n1)" != "$MIN_RUST" ]; then
    die "tuidesk needs Rust $MIN_RUST or newer; you have $have. Update it with:\n\n  rustup update stable"
  fi
  say "Building tuidesk (the first build takes a few minutes)"
  if in_clone; then
    say "Using the source in $script_dir"
    cargo install --path "$script_dir" --locked --force
  else
    command -v git >/dev/null || die "git is required to build from source."
    cargo install --git "https://github.com/$REPO" ${VERSION:+--tag "$VERSION"} --locked --force tuidesk
  fi
  local cargo_bin="${CARGO_HOME:-$HOME/.cargo}/bin"
  say "Installed $("$cargo_bin/tuidesk" --version) to $cargo_bin/tuidesk"
  path_hint "$cargo_bin"
}

if [ "$FROM_SOURCE" = 1 ] || ! install_prebuilt; then
  [ "$FROM_SOURCE" = 1 ] || say "Falling back to a build from source"
  install_from_source
fi

say "Done. Run \`tuidesk\` to start; the first run asks which layout you want."
