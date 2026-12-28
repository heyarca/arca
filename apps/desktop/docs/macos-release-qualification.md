# Qualify the signed Arca Mac release

A local build and a passing static inspection do not establish permission or
runtime parity. Keep shipping the Swift Mac app until the retirement gates below
pass on the exact Electron release candidate. Do not change the iPhone or watch
release as part of Mac cutover.

## Build and inspect the candidate

Build from a clean checkout of the candidate commit on Apple Silicon with full
Xcode, CMake, and the workspace's [pinned tools](../package.json) and
[Rust toolchain](../rust-toolchain.toml). The release build needs the pinned T3
engine, Whisper tools, SwiftPM dependencies and speaker models, and the locked
Talk model and daemon dependencies. See [release-mac.sh](../apps/electron/scripts/release-mac.sh)
for the build and staging order. If reusing `ARCA_ENGINE_DIR`, it must pass the
current engine patch-set check. Do not copy resources from a running app or
re-sign a candidate during qualification.

The release owner runs `pnpm --filter @arca/electron dist` from `apps/desktop/` with
an approved Developer ID Application identity and a configured
`APPLE_KEYCHAIN_PROFILE`. This step accesses public dependencies as needed and
submits to Apple. Do not run it for a local smoke test with sign-in or production
credentials. A local ad hoc or unnotarized package is not eligible. Preserve the
DMG, updater ZIP, and `latest-mac.yml` from the same invocation, together with
build and notarization logs that contain no secrets. The update metadata must
name the ZIP and match its size and `artifacts.zip.sha512Base64` in the evidence
JSON (`checks.artifacts`). The separately stapled DMG is not an update input.

On an offline Apple Silicon test host, inspect the artifacts from that build:

```sh
cd apps/desktop/apps/electron
node scripts/qualify-mac.mjs --isolated-offline \
  "$RC_ZIP" "$RC_DMG" "$EXPECTED_FULL_COMMIT" "$EXPECTED_DEVELOPER_ID_TEAM" \
  "$NEW_EVIDENCE_JSON"
```

Supply the expected commit and Team ID from the approved release record, not
from the app you are verifying. Supply only trusted build artifacts and a new
path in a private evidence directory. `--isolated-offline` is the operator's
attestation, not a network control. The runner hashes both files, verifies the
DMG signature and ticket, then expands the actual updater ZIP into a private
temporary directory. It verifies the app and named helpers, their architectures,
identity and entitlements, sealed revision, minimum OS and usage descriptions.
It checks the app's stapled ticket and Gatekeeper verdict. It neither mounts
the DMG nor launches any app or helper. If offline trust assessment fails, keep
the failed evidence and mark the candidate blocked. Do not disable Gatekeeper
or waive notarization to make it pass.

Run the static checks on the **minimum supported macOS** in `electron-builder.yml`
and a **current supported macOS**, with at least one machine other than the
build host. The signed app inside the DMG still needs to be tied to the tested
ZIP app: when approved to install in the test environment, compare its
`codesign --display --verbose=4` `CDHash` against `app-signature.cdHash` in the
JSON, and confirm `codesign --verify --deep --strict` on the installed copy.
Do not accept a mixed build set.

## Installed-app matrix

Run every row on the minimum and current OS with both (1) a fresh DMG install
and clean app/TCC state, and (2) an upgrade from the previous supported signed
Electron build with synthetic data and existing permission choices. Use separate
disposable macOS accounts or clean snapshots when a case needs first-use state.
Use isolated local Notes and Calendar stores, synthetic audio from a test
source, non-sensitive windows, fake profiles, and a disposable paired-device
fixture. Do not use personal accounts, recordings, mail, or calendars. Get
explicit operator approval before installing, starting a prompt, changing a
permission or locale, recording, injecting a failure, or writing a calendar
entry. Do not use blanket permission resets. No unapproved Internet traffic or
provider calls; use an approved isolated HTTPS fixture for the updater.

Use the repository [installed-app driver](../apps/electron/scripts/installed-app.mjs)
for scripted inspection of the selected isolated install only. End with `stop`
using the same app path and port if you started it with the driver. A CDP run
cannot prove real focus, first-use prompts, or notification delivery. The tester
must observe those macOS behavior cases on the normal signed launch.

| ID | Surface | What must pass |
| --- | --- | --- |
| CAPTURE | Microphone, system audio, notch | Deny microphone and system audio separately. Neither failure may show a false recording. With microphone-only access, the Notetaker and notch agree and no system track appears. Grant each access deliberately, then exercise input-device change, sleep/wake, helper exit and relaunch. Use a synthetic capture spanning midnight and a failed retry followed by recovery. Verify timing, active state, and playback without network egress. |
| SCREEN | Screen Ask | Clean install starts off. Opening Settings, toggling the shortcut on, and checking access do not request permission. Test shortcut conflict and retry. With denied permission the shortcut captures nothing. Record whether a first-use grant is possible via the current System Settings instructions and note any required relaunch. Grant, then recheck and capture on each of two displays with a non-sensitive test pattern; verify the display under the cursor is used. Repeat with the Arca window closed and after revocation. Confirm exactly one removable draft attachment and no upload before Send. Do not send a real message. If the first-use grant route is blocked, record a failure rather than treating the smoke test as consent to add a prompt. |
| EVENTKIT | Calendar writes | On the tested signed build, explicitly invoke access from the review flow. Denial and cancellation write nothing. With an isolated local calendar and affirmative confirmation, save only one synthetic entry. Use a fixture or test harness to lose the reply after saving, then reopen and reconcile; confirm one entry and no blind retry. Check the all-day date with a non-Gregorian system calendar. No fixture for reply loss means this case remains blocked. |
| ALERTS | Notifications | Verify generic notification delivery while unfocused, silent or muted behavior, focused suppression, and safe click routing. Change the fixture account or delete the meeting before clicking and verify it cannot open stale data. Include a recorded failure and retry success. The alert must not contain meeting names, notes, transcripts or attendee details. |
| NOTES | Apple Notes import | Opening Settings does not request automation or read notes. Run the explicit check, deny and verify no import; use a clean case for deliberate approval and import a disposable synthetic note. Revoke permission and verify no subsequent read until deliberately authorized. |

For each run, retain a private evidence record with: observer and date; static
JSON reference with artifact hashes and commit; test OS/build and architecture;
fresh or upgrade path and predecessor identity; fixture and permission state;
per-row `passed`, `failed`, or `blocked`, expected versus actual result, and
redacted evidence reference. Store no log with user paths, account identifiers,
credentials, audio, or real content. A missing test fixture or a denied approval
is `blocked`, never a pass. Record preexisting permission choices on upgrade
and unexpected requests or resets as failures until resolved.

## Upgrade, rollback and Swift retirement

1. Inventory the [Swift parity surfaces](swift-ui-parity.md) and the approved
   parity plan. Record an evidence reference for every in-scope row, a release
   owner decision for each deferral, and any known incompatibility. A build,
   unit test or merge is not a substitute for the installed-app matrix.
2. Exercise the real signed updater from version N to the exact N+1 candidate
   on the isolated HTTPS release channel. Record both artifact hashes and
   versions, ZIP metadata, the downloaded state, Restart to update behavior,
   and resulting app identity and commit. Confirm workspace, Brain, recording
   metadata and drafts, account boundaries, and settings with synthetic data
   before and after. Check that recording or other busy work blocks the restart
   rather than interrupting it. Do not point a test app at production.
3. In the same isolated environment, rehearse manual return from N+1 to the
   previous verified signed Electron package. Keep a pre-upgrade snapshot;
   stop the app before replacing the bundle and keep the app identifier
   unchanged. First check whether N can read post-upgrade state without loss.
   If it cannot, document the incompatibility and rehearse restoring the
   baseline separately. Restoring a baseline without preserving new work is
   not a successful lossless rollback. Stop cutover until the owner can recover
   that data. Verify no duplicate transfer, calendar write or upload on launch
   or reconnect.
4. Follow the [Swift Mac handoff instructions](../../mobile/docs/mac-handoff.md)
   with a synthetic legacy account. On the installed apps, pause that account's
   relay, export, and confirm the recording migration once. Verify the original
   and migrated recordings appear together in the Notetaker. Check search, note
   editing, audio, exclusions, missing files, profile isolation, and preservation
   of edits on reimport. Save the recovery archive from Electron and restore it
   into a fresh offline Swift store. Then reopen the original Swift account,
   verify its data is unchanged, and explicitly resume its relay. Test the last
   supported Swift Mac release and its recovery path. Record how every retained
   workflow and mutable record is recovered, including work created after
   switching. Stop cutover if required data is only retained in the recovery
   archive and the required workflow cannot resume. Confirm iOS/watchOS builds and
   paired sync still pass, and keep the Swift Mac download recoverable.
5. Before retirement, require evidence for signed artifacts, the matrix,
   updater and both rollback rehearsals on the exact candidate. Include the
   approved performance ceilings, VoiceOver in the Notetaker, Agent and Record,
   licensing notices, and a full week of daily use with sign-off by the product
   owner and Minsung, as specified in the [historic cutover criteria](../../../docs/rust-rewrite/porting-plan.md#p6-cutover-and-retirement-of-the-swift-macos-target).
   The older plan names Tauri; only Electron results count. Keep Swift available
   until explicit release owner approval. This checklist does not remove or
   disable any Swift target.

## Verify the qualification tools

```sh
cd apps/desktop/apps/electron
node --test scripts/qualify-mac.test.mjs
pnpm exec vitest run src/screenAsk.test.ts tests/entitlements.test.ts
bash -n scripts/release-mac.sh
```

The tests use synthetic artifact layouts and stubbed macOS command results.
They establish fail-closed parsing and permission-state behavior without account
access or app launch. They do not establish an Apple-signed artifact's integrity,
OS permission behavior, release readiness, or Swift retirement readiness.
