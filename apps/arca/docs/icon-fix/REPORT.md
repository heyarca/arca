# ARCA iOS icon fixes — verified local patch

## Scope and result

Based on approved `origin/METHEZONE/mac-sync` / `4ddd386` (not abandoned web code), in task-owned branch `fix/ios-icons-20261103`.

- Home now uses a correctly-sized, transparent 24pt @1x/@2x/@3x raster of the **existing selected WidgetPet**, including its white eyes. No new artwork, launcher icon change, or whole-app redesign. Both asset metadata and SwiftUI use original color.
- Chat keeps its existing custom bubble glyph, explicitly template-rendered. Native iOS 26 selected-tab capsule remains: the supplied crop does not prove it is a defect or prove overflow.
- Dynamic Island no longer puts a laptop badge outside the companion's frame or duplicates a pose symbol on compact trailing. Recording timer remains. Expanded pose text/symbol, stop intents, and pause indicators remain. Rotated poses are inset to stay within 18/22pt compact allocations. Widget asset is explicitly original-color.
- Original WidgetPet has RGBA transparent corners, not a baked gray square. The exact gray polygon in Min's screenshot is **not reproduced or proven resolved on iPhone**. Upstream baseline already replaced the older procedural SpiritGlyph with WidgetPet; this patch preserves that work and fixes demonstrable remaining issues.

## Real verification

Run from repository root:

```sh
python3 apps/arca/scripts/verify-icon-fixes.py
# regenerate Home rasters after an approved WidgetPet change:
python3 apps/arca/scripts/verify-icon-fixes.py --generate
xcrun swiftc -parse apps/arca/ArcaVoice/App/RootView.swift apps/arca/ArcaVoiceWidgets/RecordingLiveActivity.swift
git diff --check
```

Executed successfully using Xcode 26.6 / Swift 6:

- Three exact-pixel original-art tab rasters; alpha/padding/white-eye checks.
- Actual before/after CompanionGlyph source extracted from baseline and working tree, with only macOS bundle image lookup adapted for ImageRenderer. No forced template mode invented for the baseline.
- Native baseline snapshot **reproduces badge overflow**. Twenty patched native snapshots (18/22/34/44pt × idle/code/music/sleep/stretch) have no visible pixels outside their allocated bounds (alpha threshold 8/255).
- Real ARM64 iOS 26.0 compiler object from extracted production CompanionGlyph **and exact Home/Chat Label bodies**, not a fake API response or a complete app build.
- Native executable ran and generated `before-after-native.png`; vision-reviewed for eyes, shape, duplicate removal and clipping. This is a **macOS native component harness, not an iPhone screenshot**. Native tabbar selection chrome and system ActivityKit hosting are not simulated/proven.
- Timer/stop/pause source guards pass; physical recording/audio flow not changed and not exercised on a phone.

Artifacts: `/tmp/arca-icon-evidence/render-icons`, `ios-icon-components.o`, `report.json`, 21 bounds PNGs, comparison PNG. Durable snapshot/log copies live beside this report.

## Full iOS app build: BLOCKED, not succeeded

Actual attempted command:

```sh
xcodebuild -project apps/arca/ARCA.xcodeproj -scheme ARCA \
  -destination 'generic/platform=iOS' \
  -derivedDataPath /tmp/arca-ios-icons-build/DerivedData \
  -disableAutomaticPackageResolution CODE_SIGNING_ALLOWED=NO \
  -jobs 2 COMPILER_INDEX_STORE_ENABLE=NO build
```

Xcode resolved ArcaVoiceKit + PostHog 3.85.2 but rejected the destination: **“iOS 26.5 is not installed. Please download and install the platform from Xcode > Settings > Components.”** The SDK exists; installed platform support does not. Separate actual actool PNG-catalog probe failed **“No available simulator runtimes for platform iphonesimulator. SimServiceContext supportedRuntimes=[]”.** No simulator or platform was downloaded. No phone/simulator is available via simctl/devicectl. MacBook SSH timed out and Tailscale reports it offline.

Therefore there is **no installable IPA/archive and no claimed complete iOS build**. Finish full generic-iOS build/archive on the already-provisioned MacBook when reachable; upload requires approval. Neither TestFlight nor the user's installed app changed. No push, deployment, release, secret/profile edits, or outgoing messages performed.
