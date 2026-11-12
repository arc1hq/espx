#!/bin/sh
file=$(jq -r '.tool_input.file_path // empty')
case "$file" in
  *.rs) rustfmt --edition 2021 "$file" >/dev/null 2>&1 || true ;;
esac
exit 0
