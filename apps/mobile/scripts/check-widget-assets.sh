#!/bin/bash
# Build-phase guard for the widget / Live Activity extension.
# ActivityKit shows a flat gray square instead of an image that is too large, and
# a name that isn't in this extension's catalog renders as nothing. Both shipped
# once, so the build fails here instead of on Min's Lock Screen.
#   - every PNG in ArcaVoiceWidgets/Assets.xcassets: <= 100 KB and <= 300 px a side
#   - every Image("Name") in ArcaVoiceWidgets/*.swift exists as Name.imageset here
#   - imagesets list only files that exist, and multicolor art is not template-tinted
# usage: check-widget-assets.sh [apps/mobile dir]   (defaults to this script's parent)
set -uo pipefail
ROOT=${1:-${SRCROOT:-$(cd "$(dirname "$0")/.." && pwd)}}
CAT="$ROOT/ArcaVoiceWidgets/Assets.xcassets"
MAX_BYTES=$((100 * 1024))
MAX_PX=300
bad=0
err() { echo "error: widget assets: $*"; bad=1; }

[ -d "$CAT" ] || { echo "error: widget assets: no catalog at $CAT"; exit 1; }

while IFS= read -r -d '' f; do
  bytes=$(stat -f%z "$f")
  [ "$bytes" -le "$MAX_BYTES" ] || err "$(basename "$f") is ${bytes} bytes (max ${MAX_BYTES}). Run scripts/make-widget-pet.sh"
  w=$(sips -g pixelWidth "$f" 2>/dev/null | awk '/pixelWidth/{print $2}')
  h=$(sips -g pixelHeight "$f" 2>/dev/null | awk '/pixelHeight/{print $2}')
  [ -n "$w" ] && [ -n "$h" ] || { err "$(basename "$f") is not a readable image"; continue; }
  { [ "$w" -le "$MAX_PX" ] && [ "$h" -le "$MAX_PX" ]; } || err "$(basename "$f") is ${w}x${h}px (max ${MAX_PX}px a side)"
done < <(find "$CAT" -type f \( -iname '*.png' -o -iname '*.jpg' -o -iname '*.jpeg' -o -iname '*.heic' \) -print0)

for set in "$CAT"/*.imageset; do
  [ -d "$set" ] || continue
  json="$set/Contents.json"
  for name in $(grep -o '"filename"[[:space:]]*:[[:space:]]*"[^"]*"' "$json" | sed 's/.*"\([^"]*\)"$/\1/'); do
    [ -f "$set/$name" ] || err "$(basename "$set") lists $name but the file is missing"
  done
  if grep -q '"template-rendering-intent"[[:space:]]*:[[:space:]]*"template"' "$json"; then
    err "$(basename "$set") is template-tinted; widget art must render as original"
  fi
done

for name in $(grep -ho 'Image("[^"]*")' "$ROOT"/ArcaVoiceWidgets/*.swift | sed 's/Image("\(.*\)")/\1/' | sort -u); do
  [ -d "$CAT/$name.imageset" ] || err "Image(\"$name\") is not in the widget extension's asset catalog"
done

[ $bad = 0 ] && echo "widget assets ok"
exit $bad
