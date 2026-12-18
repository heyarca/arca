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

Xcode resolved ArcaVoiceKit + PostHog 3.85.2 but rejected the destination: **“iOS 26.5 is not installed. Please download and install the platform from Xcode > Settings > Components.”** The SDK and device disk images exist; the destination is unavailable and actool requires an absent simulator runtime (see investigation below). Separate actual actool PNG-catalog probe failed **“No available simulator runtimes for platform iphonesimulator. SimServiceContext supportedRuntimes=[]”.** No simulator or platform was downloaded. No phone/simulator is available via simctl/devicectl. Initial MacBook SSH timed out and Tailscale reported it offline.

Therefore there is **no installable IPA/archive and no claimed complete iOS build**. Full generic-iOS archive is queued on the already-provisioned MacBook through the existing no-agent retry job below; upload still requires approval. Neither TestFlight nor the user's installed app changed. No push, deployment, release, secret, signing/account profile changes, or outgoing messages performed.

## Continued full-build investigation — 2026-11-03 KST

Evidence: `platform-diagnosis.log` (live commands and exit codes), existing `full-ios-build.log`, `actool-probe.log`.

- Active developer directory: `/Applications/Xcode-26.6.0.app/Contents/Developer`; `DEVELOPER_DIR` is unset. This installation reports Xcode **26.6 / 17F113** and **iOS/watchOS SDK 26.5**. The apparent version difference is not a project deployment-target error.
- Both ARCA and Widgets resolve `SDKROOT` to `iPhoneOS26.5.sdk` / `SDK_NAME=iphoneos26.5`, with **iOS deployment target 26.0**; Watch deployment is **26.0**. No deployment target or platform settings were changed.
- `iPhoneOS.platform` and its SDK are present, and `/Library/Developer/DeveloperDiskImages/iOS_DDI/version.plist` identifies a public device image matching Xcode build **17F113**. Candidate iOS/watchOS DDIs are present. `xcodebuild -checkFirstLaunchStatus` returns **0**. This is **not established to be a missing small device-support payload**.
- `-showdestinations` still lists generic iOS as ineligible; only Mac destinations are eligible. `simctl list runtimes` is empty; CoreSimulator runtime volumes are empty. Direct actool asset compilation independently fails for absent `iphonesimulator` runtimes. We do not substitute a Mac build or bypass asset catalogs.
- [Apple's component documentation](https://developer.apple.com/documentation/xcode/downloading-and-installing-additional-xcode-components) explicitly defines `xcodebuild -downloadPlatform iOS` as downloading **simulator runtimes**. It would violate the standing prohibition, not install a verified device-only fix. No install/download was attempted.
- Only one indexed/local Xcode install was found (also inspected `/Applications`, `~/Applications`, downloads, mounted volumes). Mac mini had **2.0GiB free**, below the 3GiB heavy-write floor; memory-pressure free percentage was **49%**, swap about **7.6GiB**. No processes, caches, or other workers were killed/cleaned to force a build.
- GitHub APIs return **0 workflows / 0 artifacts** for both `METHEZONE/arca` and `heyarca/arca-app`; recent run lists are empty. No existing CI archive can be reused, and no paid/public CI was created.
- The only other Mac in the tailnet is `minsungpark@100.75.0.125`. Initial SSH timed out. Its Tailscale node later fluctuated online/offline; one SSH `true` succeeded and source transfer was attempted, but a complete transfer or archive start was not verified. Subsequent port-22 attempts timed out again. Tailscale online status is not reliable build-host reachability. Latest durable state from the natural cron tick at **20:10:01 KST** is **`waiting_macbook_offline`**; no archive is claimed.

## Durable retry — activated, not a completed archive

Reused the already-approved OS cron:

```text
*/10 * * * * /bin/bash /Users/octo/.hermes/profiles/arca/scripts/macbook_pending_fixes.sh
```

Its new independent hook runs **before** the legacy DONE/offline early exits and calls `apps/arca/scripts/retry-icon-ios-build.py --tick`. No new cron entry, LLM invocation, agent worker, paid service, or upload task was added. The original script was backed up beside it as `macbook_pending_fixes.sh.bak-ios-icons-20261103`; all legacy operations remain untouched.

- Exact source pinned to **`2e5c976b4345087c85855902b86463d375dd6af2`**, not whatever another worker later edits. Interactive preparation verifies branch ancestry and `git get-tar-commit-id`, then stores `git archive <commit> apps/arca` in the durable state directory. Each cron attempt verifies its SHA-256 (`f68958c1a48d3ed56576cafdf970ea9d14e3acf1f8abd2e54323240d17d96d12`) against `source.json` before transferring it. This intentionally avoids following the worktree's `.git` into TCC-protected `~/Documents` from cron. No secret files, rsync deletion, checkout, source modifications, or push.
- Remote directory: **`/tmp/arca-ios-icons-2e5c976-build`**. Local/remote locks prevent overlap; any existing `xcodebuild`, remote disk below **8GiB**, or memory-pressure free below **25%** defers the build without touching that worker. No platform/runtime downloads are present in the retry.
- Real command queued: `xcodebuild -project apps/arca/ARCA.xcodeproj -scheme ARCA -configuration Release -destination generic/platform=iOS -archivePath /tmp/arca-ios-icons-2e5c976-build/ARCA.xcarchive -derivedDataPath /tmp/arca-ios-icons-2e5c976-build/DerivedData -onlyUsePackageVersionsFromResolvedFile -skipPackageUpdates -jobs 2 CODE_SIGNING_ALLOWED=NO COMPILER_INDEX_STORE_ENABLE=NO archive`. **No global `-sdk iphoneos` override**, so the Watch target keeps its watchOS SDK.
- Success requires the actual archive, main app + Widgets + Share + embedded Watch app, `CFBundleSupportedPlatforms` and ARM64 Mach-O build-platform checks; archive/log/manifest are read back. It creates an **unsigned validation archive**, not an installable signed IPA. It never exports/uploads. If local disk allows a 1GiB reserve, it also retrieves an archive tarball and SHA-256. A real compile/validation failure pauses rather than repeatedly rebuilding identical failing source.
- Durable state/log/artifact directory: **`~/.hermes/profiles/arca/build-retries/ios-icons-20261103/`** (`status.json`, `events.jsonl`; later `remote-run.log`, `archive.log`, `manifest.json`, optional `ARCA.xcarchive.tar.gz`). `status.json` is authoritative for last attempt and exact next tick.
- First live offline retry at **19:58:26 KST** verified `waiting_macbook_offline`. The **natural 20:00 cron tick did execute**, exposing a Git common-directory failure with the worktree metadata under `~/Documents`; the immutable snapshot preparation above removes that protected-path dependency. Subsequent live retry at **20:03:14 KST** reached the SSH gate and recorded the actual port-22 timeout. The **post-fix natural cron tick at 20:10:01 KST succeeded through snapshot validation and recorded `waiting_macbook_offline`**, proving the existing scheduler invokes the corrected workflow without the Git failure. **Next automatic attempt: 2026-11-03 20:20:00 KST**, then every ten minutes while offline/unreachable/resource-busy.
- `/usr/bin/python3 .../retry-icon-ios-build.py --self-test` passes tick-boundary, remote-syntax, snapshot-tamper, mocked-offline and overlap-lock tests. `retry-verification.json` independently records exact tar commit/checksum, unchanged icon/app sources, preserved legacy script plus only the retry hook, existing cron expression, and observed live state. These are workflow tests, **not** an iOS build.

**Still unresolved:** actual full iOS/Watch compilation and archive, signing/installability, and physical iPhone/ActivityKit visual verification. The icon source patch is preserved without unrelated app changes; no release authorization is implied by this retry.

## 2026-11-05 — Lock Screen gray square: root cause found and fixed

- Reproduced on the iPhone 17 Pro simulator (iOS 26.4) from baseline 4ddd386: the Lock Screen banner and compact island showed a tilted **gray square** with the pose badge, the same thing Min saw on the phone.
- Cause: `WidgetPet` was one 1136x1114 universal PNG (~800KB). ActivityKit will not draw a Live Activity image that big, so it shows a gray placeholder instead. Template mode was not the cause.
- Fix: the widget catalog now ships 48pt @1x/@2x/@3x rasters (5-31KB) made by `scripts/make-widget-pet.sh`. Full-size art lives in `docs/icon-fix/WidgetPet-source.png`.
- Proof: `lockscreen-before-after.png`, simulator screenshots of the real Live Activity (left = baseline, right = fix). These are simulator captures, not a phone screenshot.
- `scripts/retry-icon-ios-build.py` is retired. `scripts/autoship/` (a cron driver on the Mac mini that builds on the MacBook) ships every change to apps/arca on METHEZONE/mac-sync.
- Shipped as TestFlight build 37 (mac-sync 3e0625b). Internal and external are both IN_BETA_TESTING, and beta review was APPROVED automatically.
- Autoship: a Mac mini cron runs `driver.py` every 30 minutes (`~/.hermes/profiles/arca/autoship/`). The MacBook runs `build.sh` to archive and upload. The CI keychain now holds the Apple Distribution identity, so export signs over SSH. `export-only.sh` handles manual recovery. Changes that touch only scripts/ or docs/ don't trigger a build.
