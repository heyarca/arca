#!/bin/bash
# iOS typecheck of the real ARCA app + widget sources on a Mac without the iOS
# platform component (xcodebuild refuses the destination). Uses the iOS SDK
# directly: builds ArcaVoiceKit + PostHog modules for arm64-apple-ios, then
# runs swiftc -typecheck over every app/widget source. Not a full build:
# no asset catalogs, no linking, no signing.
set -uo pipefail
ROOT=${1:-$(cd "$(dirname "$0")/.." && pwd)}
SDK=$(xcrun --sdk iphoneos --show-sdk-path)
T=arm64-apple-ios26.0
W=/tmp/arca-ios-typecheck
mkdir -p "$W"
( cd "$ROOT/Packages/ArcaVoiceKit" && swift build --triple $T --sdk "$SDK" --scratch-path "$W/akit" >"$W/akit.log" 2>&1 ) \
  || { echo "ArcaVoiceKit iOS build failed"; grep error: "$W/akit.log" | head; exit 1; }
PH=$(ls -d /tmp/arca-dd-*/SourcePackages/checkouts/posthog-ios 2>/dev/null | head -1)
[ -n "$PH" ] || { echo "posthog-ios checkout not found (run xcodebuild -resolvePackageDependencies once)"; exit 1; }
( cd "$PH" && swift build --triple $T --sdk "$SDK" --scratch-path "$W/posthog" >"$W/posthog.log" 2>&1 ) \
  || { echo "PostHog iOS build failed"; grep error: "$W/posthog.log" | head; exit 1; }
MODS=(-I "$W/akit/arm64-apple-ios/debug/Modules" -I "$W/posthog/arm64-apple-ios/debug/Modules")
for d in "$W/akit/arm64-apple-ios/debug" "$W/posthog/arm64-apple-ios/debug"; do
  for m in $(find "$d" -name module.modulemap 2>/dev/null); do MODS+=(-Xcc -fmodule-map-file="$m"); done
done
APP_SRCS=$(find "$ROOT/ArcaVoice" -name '*.swift'; echo "$ROOT/ArcaVoiceWidgets/RecordingIntents.swift")
echo "== app ($(echo "$APP_SRCS" | wc -l | tr -d ' ') files)"
xcrun swiftc -typecheck -target $T -sdk "$SDK" -swift-version 6 -parse-as-library "${MODS[@]}" $APP_SRCS >"$W/app.log" 2>&1
APP=$?
grep -E "error:" "$W/app.log" | sort -u | head -40
WSRCS=$(find "$ROOT/ArcaVoiceWidgets" -name '*.swift')
echo "== widgets ($(echo "$WSRCS" | wc -l | tr -d ' ') files)"
xcrun swiftc -typecheck -target $T -sdk "$SDK" -swift-version 6 -parse-as-library "${MODS[@]}" $WSRCS >"$W/widgets.log" 2>&1
WID=$?
grep -E "error:" "$W/widgets.log" | sort -u | head -40
echo "app rc=$APP widgets rc=$WID"
[ $APP -eq 0 ] && [ $WID -eq 0 ]
