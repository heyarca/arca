#!/bin/bash
# Build ARCA for the iOS simulator on the MacBook, install, launch, screenshot the Live Activity.
# usage: sim-proof.sh <label>   (source already rsynced to /tmp/arca-autoship/src-<label>)
set -uo pipefail
L=$1
ROOT=/tmp/arca-autoship
SRC=$ROOT/src-$L/apps/mobile
DD=$ROOT/dd-sim
OUT=$ROOT/proof-$L
mkdir -p "$OUT"
export PATH=/opt/homebrew/bin:$PATH
cd "$SRC" && xcodegen generate >/dev/null || exit 2
UDID=64E0B9DF-D2FC-41EE-AB3F-D9068985B3B4   # iPhone 17 Pro (Dynamic Island)
xcodebuild -project ARCA.xcodeproj -scheme ARCA -configuration Debug \
  -destination "id=$UDID" -derivedDataPath "$DD" -jobs 4 \
  CODE_SIGNING_ALLOWED=NO COMPILER_INDEX_STORE_ENABLE=NO build > "$OUT/build.log" 2>&1
rc=$?; tail -3 "$OUT/build.log"; [ $rc = 0 ] || exit $rc
APP=$(ls -d "$DD"/Build/Products/Debug-iphonesimulator/ARCA.app)
xcrun simctl boot $UDID 2>/dev/null; xcrun simctl bootstatus $UDID -b >/dev/null
xcrun simctl uninstall $UDID com.thezone.arca.voice 2>/dev/null
xcrun simctl install $UDID "$APP" || exit 3
xcrun simctl launch $UDID com.thezone.arca.voice; sleep 12
xcrun simctl io $UDID screenshot "$OUT/1-app.png" >/dev/null 2>&1
echo built-and-launched
