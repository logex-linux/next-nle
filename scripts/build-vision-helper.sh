#!/bin/bash
set -euo pipefail
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
SRC="$ROOT/apps/desktop/src-tauri/resources/nle-vision-helper.swift"
OUT="$ROOT/apps/desktop/src-tauri/resources/nle-vision-helper"
mkdir -p "$(dirname "$OUT")"
if [ ! -f "$SRC" ]; then
  echo "missing $SRC" >&2
  exit 1
fi
swiftc -O -whole-module-optimization "$SRC" -o "$OUT"
chmod 755 "$OUT"
echo "$OUT"
