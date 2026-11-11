#!/bin/sh
# esparc installer: Rust on ESP32 with zero setup
#
#   curl -fsSL https://esparc.arc1.io/install.sh | sh
#
# Environment:
#   ESPARC_VERSION      install a specific version instead of the latest
#   ESPARC_INSTALL_DIR  where to put the binary (default: /usr/local/bin, then ~/.local/bin)
#   ESPARC_TARGET       override the detected target triple

set -eu

BASE_URL="${ESPARC_BASE_URL:-https://esparc.arc1.io}"
BIN_NAME="esparc"

say() { printf '\033[36m=>\033[0m %s\n' "$1" >&2; }
ok() { printf '\033[32mok\033[0m %s\n' "$1"; }
die() { printf '\033[31merror:\033[0m %s\n' "$1" >&2; exit 1; }

need() {
  command -v "$1" >/dev/null 2>&1 || die "'$1' is required but not installed"
}

need curl
need tar
need uname

# --- target -----------------------------------------------------------------

detect_target() {
  os="$(uname -s)"
  arch="$(uname -m)"

  case "$os" in
    Darwin) os_part="apple-darwin" ;;
    Linux) os_part="unknown-linux-gnu" ;;
    *) die "unsupported operating system: $os (esparc supports macOS and Linux)" ;;
  esac

  case "$arch" in
    x86_64 | amd64) arch_part="x86_64" ;;
    arm64 | aarch64) arch_part="aarch64" ;;
    *) die "unsupported architecture: $arch" ;;
  esac

  if [ "$os" = "Darwin" ] && [ "$arch_part" = "x86_64" ]; then
    die "no build for Intel macs. Build from source: cargo install --path crates/esparc"
  fi

  printf '%s-%s' "$arch_part" "$os_part"
}

TARGET="${ESPARC_TARGET:-$(detect_target)}"

# --- resolve the release ----------------------------------------------------

# The .txt endpoints answer in flat key=value lines, so there is no JSON to
# parse here.
field() {
  printf '%s\n' "$1" | sed -n "s/^$2=//p" | head -n 1
}

if [ -n "${ESPARC_VERSION:-}" ]; then
  api_url="$BASE_URL/v1/releases/${ESPARC_VERSION#v}.txt?target=$TARGET"
else
  api_url="$BASE_URL/v1/latest.txt?target=$TARGET"
fi

say "resolving esparc for $TARGET"
response="$(curl -sSL --max-time 20 "$api_url")" || die "could not reach $BASE_URL"

api_error="$(field "$response" error)"
[ -z "$api_error" ] || die "$api_error"

version="$(field "$response" version)"
url="$(field "$response" url)"
sha="$(field "$response" sha256)"

[ -n "$version" ] || die "no release found for $TARGET"
[ -n "$url" ] || die "release $version has no artifact for $TARGET"
[ -n "$sha" ] || die "release $version has no checksum for $TARGET"

# --- download and verify ----------------------------------------------------

tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT INT TERM

archive="$tmp/esparc.tar.gz"
say "downloading esparc $version"
curl -fsSL --retry 3 -o "$archive" "$url" || die "download failed: $url"

if command -v sha256sum >/dev/null 2>&1; then
  actual="$(sha256sum "$archive" | cut -d' ' -f1)"
elif command -v shasum >/dev/null 2>&1; then
  actual="$(shasum -a 256 "$archive" | cut -d' ' -f1)"
else
  die "no sha256sum or shasum available to verify the download"
fi

if [ "$actual" != "$sha" ]; then
  die "checksum mismatch
  expected $sha
  actual   $actual"
fi
say "checksum verified"

tar -xzf "$archive" -C "$tmp" || die "could not extract the archive"
[ -f "$tmp/$BIN_NAME" ] || die "archive did not contain a '$BIN_NAME' binary"
chmod 755 "$tmp/$BIN_NAME"

# --- install ----------------------------------------------------------------

pick_dir() {
  if [ -n "${ESPARC_INSTALL_DIR:-}" ]; then
    printf '%s' "$ESPARC_INSTALL_DIR"
  elif [ -w /usr/local/bin ]; then
    printf '/usr/local/bin'
  else
    printf '%s/.local/bin' "$HOME"
  fi
}

install_dir="$(pick_dir)"
mkdir -p "$install_dir" 2>/dev/null || die "cannot create $install_dir"
[ -w "$install_dir" ] || die "cannot write to $install_dir (set ESPARC_INSTALL_DIR to a directory you own)"

# Move into place by rename so a running esparc is never half-written.
mv "$tmp/$BIN_NAME" "$install_dir/$BIN_NAME.new"
mv "$install_dir/$BIN_NAME.new" "$install_dir/$BIN_NAME"

ok "esparc $version installed to $install_dir/$BIN_NAME"

case ":$PATH:" in
  *":$install_dir:"*) ;;
  *)
    printf '\033[33mwarn:\033[0m %s is not on your PATH. Add this to your shell config:\n' "$install_dir" >&2
    printf '  export PATH="%s:$PATH"\n' "$install_dir" >&2
    ;;
esac

printf 'Run `%s setup` to install the esp-rs tools, then `%s new blinky`.\n' "$BIN_NAME" "$BIN_NAME"
