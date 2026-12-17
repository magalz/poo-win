#!/usr/bin/env bash
# usage: stamp-version.sh VERSION
# Writes VERSION into Cargo.toml's [package] version for a release build. CI only;
# the stamped file is never committed (the tag records the version instead).
set -euo pipefail
cd "$(dirname "$0")/.."
v="${1:?usage: stamp-version.sh VERSION}"
case "$v" in *[!0-9.]*|"") echo "bad version $v" >&2; exit 1 ;; esac
count="$(grep -c '^version = "' Cargo.toml || true)"
if [ "$count" != 1 ]; then
  echo "expected exactly one 'version = \"...\"' line in Cargo.toml, found $count" >&2
  exit 1
fi
tmp="$(mktemp "${TMPDIR:-/tmp}/poo-cargo-version.XXXXXX")"
trap 'rm -f "$tmp"' EXIT
awk -v v="$v" '
  !done && /^version = "/ { print "version = \"" v "\""; done = 1; next }
  { print }
  END { if (!done) exit 1 }
' Cargo.toml > "$tmp"
if ! grep -qx "version = \"$v\"" "$tmp"; then
  echo "stamp-version: Cargo.toml was not updated to $v" >&2
  exit 1
fi
cat "$tmp" > Cargo.toml
grep -m1 '^version = ' Cargo.toml
