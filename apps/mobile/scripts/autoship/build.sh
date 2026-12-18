#!/bin/bash
# ARCA iOS autoship — MacBook side. Archives + uploads one source snapshot to TestFlight.
# usage: build.sh <sha> <src-dir containing apps/mobile>
# exit 0 = uploaded, 75 = busy/not now (not a failure), other = failure. No agents.
set -uo pipefail
SHA=$1; SRC=$2
ROOT=/tmp/arca-autoship
LOG=$ROOT/release-$SHA.log
K=~/Library/Keychains/arca-ci.keychain-db
P8=~/.appstoreconnect/private_keys/AuthKey_D3CFFDDQFB.p8
KID=D3CFFDDQFB; ISS=14e5aa60-5bc9-474f-8217-077735364dbe
export PATH=/opt/homebrew/bin:/usr/bin:/bin:/usr/sbin:/sbin
mkdir -p $ROOT
if ! /usr/bin/shlock -f $ROOT/release.pid -p $$ 2>/dev/null; then echo "BUSY lock"; exit 75; fi
ORIG_KC=$(security list-keychains -d user | tr -d '"' | xargs)
trap 'rm -f $ROOT/release.pid; security list-keychains -d user -s $ORIG_KC >/dev/null 2>&1' EXIT
free_kb=$(df -k / | awk 'NR==2{print $4}')
if [ "$free_kb" -lt $((6*1024*1024)) ]; then echo "WAIT disk<6G"; exit 75; fi
if pgrep -x xcodebuild >/dev/null; then echo "BUSY another xcodebuild"; exit 75; fi
# stale snapshots/archives from earlier failed runs
for d in $ROOT/src-* $ROOT/ARCA-*.xcarchive $ROOT/export-*; do [ -e "$d" ] && [ "$d" != "$SRC" ] && rm -rf "$d"; done
cd "$SRC/apps/mobile" || { echo "no source"; exit 2; }
xcodegen generate >$LOG 2>&1 || { echo "xcodegen failed"; exit 3; }
security list-keychains -d user -s $K ~/Library/Keychains/login.keychain-db
security unlock-keychain -p "$(cat ~/.arca/secrets/arca-ci-keychain-pass)" $K && security set-keychain-settings -t 7200 $K
AUTH=(-authenticationKeyPath $P8 -authenticationKeyID $KID -authenticationKeyIssuerID $ISS -allowProvisioningUpdates)
ARCH=$ROOT/ARCA-$SHA.xcarchive
xcodebuild -project ARCA.xcodeproj -scheme ARCA -configuration Release \
  -destination generic/platform=iOS -archivePath $ARCH -derivedDataPath $ROOT/dd-release \
  -jobs 4 COMPILER_INDEX_STORE_ENABLE=NO OTHER_CODE_SIGN_FLAGS=--keychain=$K "${AUTH[@]}" archive >>$LOG 2>&1
grep -q "ARCHIVE SUCCEEDED" $LOG || { echo "ARCHIVE FAILED"; grep -E "error:" $LOG | head -5; exit 4; }
rm -rf $ROOT/export-$SHA
xcodebuild -exportArchive -archivePath $ARCH -exportOptionsPlist ExportOptions-testflight.plist \
  -exportPath $ROOT/export-$SHA "${AUTH[@]}" >>$LOG 2>&1
if grep -q "EXPORT SUCCEEDED" $LOG && grep -q -i "Upload succeeded" $LOG; then
  BN=$(/usr/libexec/PlistBuddy -c "Print :ApplicationProperties:CFBundleVersion" $ARCH/Info.plist 2>/dev/null)
  rm -rf $ARCH $ROOT/export-$SHA "$SRC"
  echo "UPLOADED $SHA archive_build=$BN"; exit 0
fi
echo "EXPORT/UPLOAD FAILED"; grep -i -E "error|fail" $LOG | tail -5; exit 5
