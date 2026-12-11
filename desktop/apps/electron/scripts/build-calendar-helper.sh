#!/bin/sh
# The dev counterpart of copy-engine.mjs's calendar step: compile the calendar
# helper beside the debug daemon so dev writes use the same precompiled
# contract the packaged app ships. Usage:
#   scripts/build-calendar-helper.sh [output-dir]
set -eu
desktop="$(cd "$(dirname "$0")/../../.." && pwd)"
out="${1:-$desktop/target/debug}"
mkdir -p "$out"
exec /usr/bin/xcrun swiftc -O -parse-as-library -target arm64-apple-macos15.0 \
  "$desktop/apps/electron/scripts/calendar-helper.swift" \
  "$desktop/apps/electron/scripts/calendar-event.swift" \
  -o "$out/arca-calendar-helper"
