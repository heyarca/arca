#!/bin/bash
# Retry only the export/upload of an existing archive (manual recovery).
SHA=$1; ROOT=/tmp/arca-autoship; K=~/Library/Keychains/arca-ci.keychain-db
ORIG_KC=$(security list-keychains -d user | tr -d '"' | xargs)
security list-keychains -d user -s $K ~/Library/Keychains/login.keychain-db
security unlock-keychain -p "$(cat ~/.arca/secrets/arca-ci-keychain-pass)" $K
cd $ROOT/src-$SHA/apps/mobile
xcodebuild -exportArchive -archivePath $ROOT/ARCA-$SHA.xcarchive -exportOptionsPlist ExportOptions-testflight.plist \
  -exportPath $ROOT/export-$SHA -authenticationKeyPath ~/.appstoreconnect/private_keys/AuthKey_D3CFFDDQFB.p8 \
  -authenticationKeyID D3CFFDDQFB -authenticationKeyIssuerID 14e5aa60-5bc9-474f-8217-077735364dbe \
  -allowProvisioningUpdates > $ROOT/export-retry-$SHA.log 2>&1
rc=$?
security list-keychains -d user -s $ORIG_KC
grep -E "Upload succeeded|EXPORT SUCCEEDED|EXPORT FAILED|error" $ROOT/export-retry-$SHA.log | head -8
exit $rc
