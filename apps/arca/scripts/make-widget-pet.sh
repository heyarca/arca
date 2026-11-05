#!/bin/bash
# Regenerates the Live Activity / widget companion from the selected full-size art.
# ActivityKit refuses to draw images larger than the presentation and shows a gray
# placeholder instead, so the widget catalog only carries 48pt @1x/@2x/@3x rasters.
set -euo pipefail
cd "$(dirname "$0")/.."
SRC=${1:-docs/icon-fix/WidgetPet-source.png}
DST=ArcaVoiceWidgets/Assets.xcassets/WidgetPet.imageset
for s in 1 2 3; do
  px=$((48 * s))
  sips -s format png -Z "$px" "$SRC" --out "$DST/WidgetPet@${s}x.png" >/dev/null
done
rm -f "$DST/WidgetPet.png"
cat > "$DST/Contents.json" <<'JSON'
{
  "images" : [
    { "filename" : "WidgetPet@1x.png", "idiom" : "universal", "scale" : "1x" },
    { "filename" : "WidgetPet@2x.png", "idiom" : "universal", "scale" : "2x" },
    { "filename" : "WidgetPet@3x.png", "idiom" : "universal", "scale" : "3x" }
  ],
  "info" : { "author" : "xcode", "version" : 1 },
  "properties" : { "template-rendering-intent" : "original" }
}
JSON
ls -la "$DST"
