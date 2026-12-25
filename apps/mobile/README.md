# Arca for iPhone and Apple Watch

The SwiftUI apps share [ArcaVoiceKit](Packages/ArcaVoiceKit/). The [Mac app](../desktop/apps/electron/) uses Electron. The mobile targets retain the ArcaVoice name and existing bundle identifiers for compatibility.

## Build and test

Use Xcode 26 or later and XcodeGen on macOS 26 or later. Run these commands from `apps/mobile`:

```sh
xcodegen generate
xcodebuild -project ARCA.xcodeproj -scheme ARCA \
  -destination 'generic/platform=iOS' CODE_SIGNING_ALLOWED=NO build
swift test --package-path Packages/ArcaVoiceKit
swift test --package-path Packages/ArcaMaxKit
```

For simulator tests, run `xcrun simctl list devices available` and set `SIMULATOR_UDID` to an available iPhone simulator's ID:

```sh
xcodebuild test -project ARCA.xcodeproj -scheme ArcaSidebarUITests \
  -destination "platform=iOS Simulator,id=$SIMULATOR_UDID"
```

See the [mobile agent guide](AGENTS.md) before changing generated project files.

## The two note engines

Settings › Note engine offers two. The choice decides every step of a recording
([EngineFactory.swift](ArcaVoice/App/EngineFactory.swift)).

| Step | Best | Free |
| --- | --- | --- |
| Words | ElevenLabs Scribe v3, spelling checked by Claude Haiku 5.5 | Cohere Nano on the iPhone |
| Voices | Nemotron 3 on the iPhone, next to Scribe's own labels | Nemotron 3 on the iPhone |
| Who said what | Claude Sonnet 5.6 rereads the conversation | – |
| Notes | Claude Sonnet 5.6 | Apple's on-device model |
| Needs | an ElevenLabs and an Anthropic key, or ARCA Cloud | Apple Intelligence for the notes |

The free engine must never ask a model anywhere else, also not for tasks, names
or memory. Its notes are pieced together from sentences of the transcript:
the small model only points at lines, and
[OnDeviceSummarizer.swift](Packages/ArcaVoiceKit/Sources/Intelligence/OnDeviceSummarizer.swift)
keeps what the transcript bears out. Without Apple Intelligence it still writes
the transcript, but no notes.

## Transcription models on the iPhone

The speaker model (102 MB) downloads by itself. Cohere Nano (585 MB) follows
when someone picks the free engine. Both wait for Wi-Fi and stay away once they
were removed in Settings. Cohere 2B (2.19 GB) is no longer offered. Phones that
have it keep it.

- With the free engine, Apple Speech writes until Nano is there.
- With the best engine, an installed model stands in while the cloud is out of
  reach or the month's minutes are used up. It reads each recording once, and
  the recording still gets its cloud transcript later.

The files come from two third-party Hugging Face repositories,
`FluidInference/cohere-transcribe-2.0-nano-coreml` (Apache-2.0) and
`Muesli-HQ/cohere-transcribe-2.0-metal-q8q4`. The second one states no licence.
Before a release offers Cohere 2B, get its owner's permission or publish our own
conversion. The app pins each revision and checks every file's size and SHA-256
before installing it
([CohereModels.swift](Packages/ArcaVoiceKit/Sources/Transcribe/CohereModels.swift)).

Speaker separation is NVIDIA's Nemotron 3 Diarization in FluidAudio's Core ML
conversion,
`FluidInference/nemotron-3-diarization-coreml` (OpenMDW-1.1), pinned and checked
the same way ([SpeakerModel.swift](Packages/ArcaVoiceKit/Sources/Transcribe/SpeakerModel.swift)).
It tells up to eight voices apart on the Neural Engine while the words are being
written. Cohere's word times then split a line that two people share. Chinese
and Japanese have no word times, so there a line keeps one speaker. Without this
model, or if it fails, the app uses its built-in voice separation.

Nano runs on the Neural Engine, in every iPhone that Arca supports. Never let
it run on the main processor alone: its Korean turns into noise there. Cohere 2B
needs an Apple GPU of family 9 or later (iPhone 15 Pro), and iOS allows that work
only while Arca is in front. Neither runs in the simulator. When the phone is hot
or short of memory, captions pause and the saved recording falls back to Apple
Speech.

After someone stops a recording, a continued processing task
([BackgroundPass.swift](ArcaVoice/App/BackgroundPass.swift)) lets Nano and the
speaker model finish it with the screen off. iOS 27 also wants the entitlement
`com.apple.developer.background-tasks.continued-processing.inference`, which
needs Xcode 27 and a provisioning profile that has it. Without the entitlement
the pass waits, and goes on when Arca is opened again. Apple's on-device model
writes the free engine's notes only while Arca is in front.

## GitHub sync in distribution builds

GitHub setup is optional. A build without the public GitHub App Client ID can
still run, but it cannot authorize or reconnect a GitHub account.

For a release intended to support GitHub sync, the release operator must:

1. Use the intended GitHub App with device flow enabled. Copy its public
   **Client ID**, not the numeric App ID, client secret, private key, or a token.
   The app needs repository Contents read/write access and must be installed
   for the selected private repository.
2. Pass `ARCA_GITHUB_APP_CLIENT_ID="$PUBLIC_CLIENT_ID"` as an `xcodebuild`
   build-setting argument when building or archiving, with `PUBLIC_CLIENT_ID`
   set to the exact public value. The same build setting can be supplied by
   the release Xcode configuration.
   The tracked [`autoship` build](scripts/autoship/build.sh) does not set this
   value or check it before uploading. Supply it through the operator's release
   configuration; do not assume a successful archive or upload means it was set.
3. Before uploading a GitHub-ready release, check the processed `Info.plist`
   of the **main app**, not the XcodeGen source, the archive's outer plist, or
   an extension. Set `APP_INFO` to one of these files:

   - iOS `.xcarchive`: `Products/Applications/ARCA.app/Info.plist` inside the archive.
   - Exported `.ipa`: extract only `Payload/ARCA.app/Info.plist`, for example
     with `unzip -p "$IPA" 'Payload/ARCA.app/Info.plist' > "$APP_INFO"` into a
     temporary file. If the main app has a different name, use its actual path.

   ```sh
   /usr/bin/python3 - "$APP_INFO" "$PUBLIC_CLIENT_ID" <<'PY'
   import plistlib
   import sys

   path, expected = sys.argv[1:]
   if not expected or expected != expected.strip() or expected.startswith("$("):
       sys.exit("Set PUBLIC_CLIENT_ID to the expected public GitHub App Client ID.")
   with open(path, "rb") as source:
       actual = plistlib.load(source).get("ArcaGitHubAppClientID")
   if actual != expected:
       sys.exit("Missing or different ArcaGitHubAppClientID in the main app.")
   print("The main app has the expected GitHub App Client ID.")
   PY
   ```

   Run the archive check before export/upload for TestFlight workflows that
   upload directly. This check verifies packaging only. It does not verify
   GitHub App installation, device authorization, or two-device sync.

## Cloud memory on iPhone

Enable the copy on the Mac. Actions shows up to five due promises and the full list opens from See all. An answer waits five seconds for Undo, then retries in order on refresh. The protected cache and pending answers belong to one linked account and one copy. Arca account → Cloud memory shows the status, Markdown export, reads and the two server deletion options. Neither removes memory from the Mac.

The simulator-only `MemoryUITests` in the ArcaSidebarUITests scheme use `-arcaUITestFixture -arcaMemoryFixture` with synthetic responses. Set `TEST_RUNNER_ARCA_SHOTS` to a writable screenshot directory. The Kit and the web route tests share `Packages/ArcaVoiceKit/Tests/ArcaVoiceKitTests/Fixtures/memory-page.json`.
