#!/bin/sh
# Repackage upstream esp-rs release binaries as <tool>-<version>-<triple>.tar.gz.
#
#   mirror.sh <outdir> espflash=4.5.0 cargo-espflash=4.5.0 esp-generate=1.3.0 espup=0.17.1
#
# Each archive contains exactly one file, the binary, so the CLI can extract
# every tool the same way it extracts its own update.

set -eu

out="$1"
shift
[ -n "$out" ] || { echo "usage: mirror.sh <outdir> <tool>=<version>..." >&2; exit 1; }
mkdir -p "$out"

TARGETS="aarch64-apple-darwin aarch64-unknown-linux-gnu x86_64-unknown-linux-gnu"

asset_url() {
  tool="$1"; version="$2"; triple="$3"
  case "$tool" in
    espflash | cargo-espflash)
      echo "https://github.com/esp-rs/espflash/releases/download/v$version/$tool-$triple.zip" ;;
    esp-generate)
      echo "https://github.com/esp-rs/esp-generate/releases/download/v$version/esp-generate-$triple" ;;
    espup)
      echo "https://github.com/esp-rs/espup/releases/download/v$version/espup-$triple" ;;
    *)
      echo "unknown tool: $tool" >&2; exit 1 ;;
  esac
}

work="$(mktemp -d)"
trap 'rm -rf "$work"' EXIT INT TERM

for spec in "$@"; do
  tool="${spec%%=*}"
  version="${spec#*=}"
  [ "$tool" != "$version" ] || { echo "expected <tool>=<version>, got '$spec'" >&2; exit 1; }

  for triple in $TARGETS; do
    url="$(asset_url "$tool" "$version" "$triple")"
    stage="$work/$tool-$triple"
    rm -rf "$stage" && mkdir -p "$stage"

    echo "=> $tool $version $triple"
    case "$url" in
      *.zip)
        curl -fsSL --retry 3 -o "$stage/asset.zip" "$url"
        unzip -q -o "$stage/asset.zip" -d "$stage"
        rm "$stage/asset.zip" ;;
      *)
        curl -fsSL --retry 3 -o "$stage/$tool" "$url" ;;
    esac

    [ -f "$stage/$tool" ] || { echo "$url did not yield a '$tool' binary" >&2; exit 1; }
    chmod 755 "$stage/$tool"
    tar -czf "$out/$tool-$version-$triple.tar.gz" -C "$stage" "$tool"
  done
done

ls -l "$out"
