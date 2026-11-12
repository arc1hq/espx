#!/bin/sh
input=$(cat)
file=$(printf '%s' "$input" | jq -r '.tool_input.file_path // empty')
command=$(printf '%s' "$input" | jq -r '.tool_input.command // empty')
start='(^|[;&|(])[[:space:]]*'
case "$file" in
  */schema/espx.json)
    echo "schema/espx.json is generated from the core types by cargo test (schema::document). Change the types, run cargo test, and commit the regenerated file." >&2
    exit 2 ;;
  */Cargo.lock)
    echo "Cargo.lock is written by cargo. Change Cargo.toml, or use cargo update -p <crate> --precise <version>." >&2
    exit 2 ;;
esac
if printf '%s\n' "$command" | grep -Eq "${start}git[[:space:]][^;&|]*--no-verify"; then
  echo "Do not bypass the git hooks. Run scripts/check and fix what it reports." >&2
  exit 2
fi
if printf '%s\n' "$command" | grep -E "${start}cargo[[:space:]]+update([[:space:]]|$)" | grep -vq -- '--precise'; then
  echo "Never update the whole lockfile. Use cargo update -p <crate> --precise <version>." >&2
  exit 2
fi
exit 0
