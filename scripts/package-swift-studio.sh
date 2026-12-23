#!/usr/bin/env bash
# Package NextNLEStudio.app from the Swift Fusion SwiftPM product and the
# native nle-daemon sidecar, then ad-hoc sign and verify the bundle.
#
# Usage:
#   scripts/package-swift-studio.sh [--output-dir <dir>] [--skip-rust]
#
# Options:
#   --output-dir <dir>  Destination directory for NextNLEStudio.app (default: dist/).
#                       Relative paths are resolved against the repository root.
#   --skip-rust         Do not invoke cargo; reuse an already-built nle-daemon
#                       binary (target/release/nle-daemon or $NLE_DAEMON_BIN).
#   -h, --help          Show this help.
set -euo pipefail

usage() {
  cat <<'EOF'
Package NextNLEStudio.app from the Swift Fusion SwiftPM product and the
native nle-daemon sidecar, then ad-hoc sign and verify the bundle.

Usage:
  scripts/package-swift-studio.sh [--output-dir <dir>] [--skip-rust]

Options:
  --output-dir <dir>  Destination directory for NextNLEStudio.app (default: dist/).
                      Relative paths are resolved against the repository root.
  --skip-rust         Do not invoke cargo; reuse an already-built nle-daemon
                      binary (target/release/nle-daemon or $NLE_DAEMON_BIN).
  -h, --help          Show this help.
EOF
}

fail() {
  echo "package-swift-studio: $*" >&2
  exit 1
}

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
ROOT_DIR="$(cd "$SCRIPT_DIR/.." && pwd)"

OUTPUT_DIR="dist"
SKIP_RUST=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --output-dir)
      [[ $# -ge 2 ]] || fail "--output-dir requires a value"
      OUTPUT_DIR="$2"
      shift 2
      ;;
    --output-dir=*)
      OUTPUT_DIR="${1#*=}"
      shift
      ;;
    --skip-rust)
      SKIP_RUST=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      usage >&2
      fail "unknown argument: $1"
      ;;
  esac
done

[[ -n "$OUTPUT_DIR" ]] || fail "--output-dir must not be empty"

case "$OUTPUT_DIR" in
  /*) ABS_OUTPUT_DIR="$OUTPUT_DIR" ;;
  *) ABS_OUTPUT_DIR="$ROOT_DIR/$OUTPUT_DIR" ;;
esac

STUDIO_DIR="$ROOT_DIR/apps/swift-studio"
INFO_PLIST_SRC="$STUDIO_DIR/Resources/Info.plist"
NOTICES_SRC="$ROOT_DIR/THIRD_PARTY_NOTICES.md"
DAEMON_BIN="${NLE_DAEMON_BIN:-$ROOT_DIR/target/release/nle-daemon}"

[[ -f "$INFO_PLIST_SRC" ]] || fail "missing $INFO_PLIST_SRC"
[[ -f "$NOTICES_SRC" ]] || fail "missing $NOTICES_SRC"
/usr/bin/plutil -lint "$INFO_PLIST_SRC" >/dev/null || fail "invalid Info.plist: $INFO_PLIST_SRC"

if [[ "$SKIP_RUST" -eq 1 ]]; then
  [[ -f "$DAEMON_BIN" && -x "$DAEMON_BIN" ]] \
    || fail "--skip-rust requested but prebuilt nle-daemon not found at $DAEMON_BIN"
  echo "==> Reusing prebuilt nle-daemon: $DAEMON_BIN"
else
  echo "==> Building nle-daemon (cargo build --release -p nle-bridge --bin nle-daemon)"
  (cd "$ROOT_DIR" && cargo build --release -p nle-bridge --bin nle-daemon)
  [[ -f "$DAEMON_BIN" && -x "$DAEMON_BIN" ]] \
    || fail "expected nle-daemon binary at $DAEMON_BIN after cargo build"
fi

echo "==> Building StudioApp (swift build -c release --product StudioApp)"
swift build --package-path "$STUDIO_DIR" -c release --product StudioApp
SWIFT_BIN_DIR="$(swift build --package-path "$STUDIO_DIR" -c release --show-bin-path)"
STUDIO_BIN="$SWIFT_BIN_DIR/StudioApp"
[[ -f "$STUDIO_BIN" && -x "$STUDIO_BIN" ]] \
  || fail "expected StudioApp binary at $STUDIO_BIN after swift build"

APP_BUNDLE="$ABS_OUTPUT_DIR/NextNLEStudio.app"
CONTENTS="$APP_BUNDLE/Contents"

echo "==> Assembling $APP_BUNDLE"
rm -rf "$APP_BUNDLE"
mkdir -p "$CONTENTS/MacOS" "$CONTENTS/Resources"

install -m 0755 "$STUDIO_BIN" "$CONTENTS/MacOS/NextNLEStudio"
install -m 0755 "$DAEMON_BIN" "$CONTENTS/Resources/nle-daemon"
install -m 0644 "$NOTICES_SRC" "$CONTENTS/Resources/THIRD_PARTY_NOTICES.md"
install -m 0644 "$INFO_PLIST_SRC" "$CONTENTS/Info.plist"
printf 'APPL????' > "$CONTENTS/PkgInfo"

echo "==> Verifying bundle contents"
required_paths=(
  "$CONTENTS/Info.plist"
  "$CONTENTS/MacOS/NextNLEStudio"
  "$CONTENTS/Resources/nle-daemon"
  "$CONTENTS/Resources/THIRD_PARTY_NOTICES.md"
)
for path in "${required_paths[@]}"; do
  [[ -e "$path" ]] || fail "missing bundled file: $path"
done
[[ -x "$CONTENTS/MacOS/NextNLEStudio" ]] || fail "StudioApp binary is not executable"
[[ -x "$CONTENTS/Resources/nle-daemon" ]] || fail "nle-daemon sidecar is not executable"
/usr/bin/plutil -lint "$CONTENTS/Info.plist" >/dev/null || fail "bundled Info.plist is invalid"
grep -q "OpenFilm" "$CONTENTS/Resources/THIRD_PARTY_NOTICES.md" \
  || fail "bundled THIRD_PARTY_NOTICES.md is missing OpenFilm attribution"

echo "==> Ad-hoc signing bundle"
/usr/bin/codesign --force --deep --sign - "$APP_BUNDLE"
/usr/bin/codesign --verify --deep --strict --verbose=2 "$APP_BUNDLE"

echo "==> Packaged $APP_BUNDLE"
echo "    executable: $CONTENTS/MacOS/NextNLEStudio"
echo "    daemon:     $CONTENTS/Resources/nle-daemon"
echo "    notices:    $CONTENTS/Resources/THIRD_PARTY_NOTICES.md"
