#!/bin/bash
# Renders every Live Activity presentation from the real widget view code on a
# Mac and fails if the character is missing, the timer wraps, the banner grows a
# second row, or a subtitle is empty. Also runs the widget asset size guard.
# usage: verify-live-activity.sh [out-dir]    (needs Xcode; no simulator)
set -uo pipefail
ROOT=$(cd "$(dirname "$0")/.." && pwd)
OUT=${1:-/tmp/arca-live-activity-render}
mkdir -p "$OUT"
/bin/bash "$ROOT/scripts/check-widget-assets.sh" "$ROOT" || exit 1
BIN=$(mktemp -d)/la-render
xcrun swiftc -parse-as-library -O -target "$(uname -m)-apple-macos14.0" \
  -o "$BIN" "$ROOT/ArcaVoiceWidgets/LiveActivityViews.swift" "$ROOT/scripts/render-live-activity.swift" 2>"$OUT/compile.log" \
  || { echo "error: render harness did not compile"; tail -20 "$OUT/compile.log"; exit 1; }
"$BIN" "$ROOT" "$OUT"
