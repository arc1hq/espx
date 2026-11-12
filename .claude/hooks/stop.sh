#!/bin/sh
input=$(cat)
if [ "$(printf '%s' "$input" | jq -r '.stop_hook_active // false')" = "true" ]; then
  exit 0
fi
root=$(git rev-parse --show-toplevel 2>/dev/null) || exit 0
cd "$root" || exit 0
base=$(git merge-base HEAD main 2>/dev/null || git rev-parse HEAD)
changed=$( { git diff --name-only "$base"; git ls-files --others --exclude-standard; } | grep -E '\.rs$|Cargo\.(toml|lock)$|clippy\.toml$|rust-toolchain\.toml$|README\.md$|CLAUDE\.md$|^schema/' )
[ -n "$changed" ] || exit 0
stamp="$(git rev-parse --git-path espx-check-passed)"
state=$( { git rev-parse HEAD; git status --porcelain; git diff; } | shasum | cut -d' ' -f1 )
[ -f "$stamp" ] && [ "$(cat "$stamp")" = "$state" ] && exit 0
log=$(mktemp)
if scripts/check >"$log" 2>&1; then
  printf '%s' "$state" > "$stamp"
  rm -f "$log"
  exit 0
fi
{
  echo "scripts/check failed. Fix these before finishing; never assume a failure is pre-existing (main is always clean):"
  tail -n 120 "$log"
} >&2
rm -f "$log"
exit 2
