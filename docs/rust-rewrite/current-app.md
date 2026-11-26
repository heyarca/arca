# Current Arca app and porting map

The current Arca app runs its desktop and mobile surfaces in SwiftUI, with **SwiftData** for app records and GitHub for meeting sync. The desktop rewrite must keep those mobile contracts working while replacing the Mac client.

Baseline: `heyarca/arca-app` main at `553394c85676abd7fabd488a95e0f331e7a8f40d`. This is an inventory and proposed migration map, not a port.

## Xcode targets

`apps/arca/project.yml:1–18` is the source of truth. The project defaults are macOS 15.0, iOS 26.0, and watchOS 26.0. Paths in this table are relative to `apps/arca/`. “VoiceKit” and “MaxKit” mean the local package products `ArcaVoiceKit` and `ArcaMaxKit`.

| Target → product | Platform / min OS | Sources | Package and target dependencies | `project.yml` |
|---|---|---|---|---|
| `ARCA` → `ARCA` (display: Arca) | iOS 26.0 / macOS 15.0 | `ArcaVoice/` (excludes `Resources/Fonts/SOURCE.md`), `ArcaVoiceWidgets/RecordingIntents.swift` | VoiceKit, PostHog; embeds Widgets, Share and Watch only on iOS | 130–211 |
| `ARCA-Beta` → `ARCA Beta` | macOS 15.0 | Same app sources as ARCA | VoiceKit, PostHog; `ARCA_BETA` compile condition | 215–258 |
| `ARCA-Test` → `ARCA Test` | macOS 15.0 | Same app sources as ARCA | VoiceKit, PostHog; `ARCA_TEST_BUILD` compile condition | 262–306 |
| `ARCA-Max` → `Arca Max` | macOS 15.0 | `ArcaMax/`, `ArcaVoice/DesignSystem/{ArcaPet,ArcaInteractiveCursor}.swift` | MaxKit, VoiceKit | 21–54 |
| `ARCA-CallLab` → `CallLab` | iOS 26.0 / macOS 15.0 | `CallLab/` | VoiceKit | 308–341 |
| `ArcaVoiceWidgets` → `ArcaVoiceWidgets` (display: Arca) | iOS 26.0 | `ArcaVoiceWidgets/` | VoiceKit; WidgetKit extension, including Live Activity (not a separate target) | 343–374 |
| `ArcaVoiceShare` → `ArcaVoiceShare` (display: Share to Arca) | iOS 26.0 | `ArcaVoiceShare/` | VoiceKit; share-services extension | 376–403 |
| `ArcaVoiceWatch` → `ARCA` (display: Arca) | watchOS 26.0 | `ArcaVoiceWatch/` | No package dependency; companion to `com.thezone.arca.voice` | 405–end |
| `MarkdownTests` | macOS 15.0 | `MarkdownTests/`, `ArcaVoice/Features/Shared/MarkdownParsing.swift` | None | 56–69 |
| `AudioRelayTests` | macOS 15.0 | `AudioRelayTests/`, `ArcaVoice/Features/Sessions/SessionAudioDownloadCommit.swift` | VoiceKit | 71–87 |
| `GatewayUsageTests` | macOS 15.0 | `GatewayUsageTests/` (excludes `Fixtures`), `ArcaVoice/Features/Notch/GatewayUsage.swift` | VoiceKit | 90–108 |
| `ArcaSidebarUITests` | iOS 26.0 | `ArcaSidebarUITests/`, `ArcaUITests/` | Test host: `ARCA` | 110–128 |

There is no notification extension target in `apps/arca/project.yml`. Beta and Test have distinct bundle identifiers, not runtime flags (`apps/arca/project.yml:248–258,297–306`).

## Swift module and feature size

Counts are non-blank lines of tracked Swift source, including comments. They are not estimates of porting effort. See the appendix for the count and its exclusions.

`ArcaVoiceKit` exports one library and re-exports its internal targets. `ArcaMaxKit` exports its sole source target. Both packages declare macOS 15 and iOS 26; neither is a watchOS package (`apps/arca/Packages/ArcaVoiceKit/Package.swift:4–35`; `apps/arca/Packages/ArcaMaxKit/Package.swift:1–5`).

| Swift package target | Files | Non-blank Swift LOC |
|---|---:|---:|
| `ArcaMaxKit/ArcaMaxKit` | 4 | 227 |
| `ArcaVoiceKit/ArcaVoiceCore` | 59 | 7,523 |
| `ArcaVoiceKit/ArcaVoiceKit` | 2 | 316 |
| `ArcaVoiceKit/Calling` | 13 | 1,810 |
| `ArcaVoiceKit/Capture` | 11 | 1,816 |
| `ArcaVoiceKit/Diarize` | 1 | 49 |
| `ArcaVoiceKit/Intelligence` | 32 | 6,636 |
| `ArcaVoiceKit/Store` | 19 | 3,209 |
| `ArcaVoiceKit/Transcribe` | 11 | 1,922 |
| `ArcaVoiceKit/Vitals` | 8 | 1,371 |
| **Package production total** | **160** | **24,879** |

`apps/arca/ArcaVoice/Features/` totals **53,535 LOC** in **182 Swift files**:

| Feature | LOC | Feature | LOC |
|---|---:|---|---:|
| `Brain` | 2,015 | `Onboarding` | 2,603 |
| `Browser` | 1,314 | `Ops` | 2,632 |
| `Chat` | 5,844 | `Profile` | 3,427 |
| `Connectors` | 2,757 | `Record` | 2,372 |
| `Context` | 608 | `Sessions` | 5,734 |
| `DayLog` | 1,233 | `Settings` | 2,400 |
| `Growth` | 672 | `Shared` | 1,853 |
| `Home` | 3,169 | `Sync` | 1,937 |
| `Meeting` | 366 | `Tasks` | 5,432 |
| `Notch` | 3,582 | `Vitals` | 2,761 |
| `Notices` | 275 | `Zone` | 549 |

| Source group | Folder or test target | Non-blank Swift LOC |
|---|---|---:|
| App shell | `App` | 4,902 |
| App shell | `DesignSystem` | 3,514 |
| Other target | `ArcaMax` | 1,063 |
| Other target | `ArcaVoiceShare` | 142 |
| Other target | `ArcaVoiceWatch` | 1,748 |
| Other target | `ArcaVoiceWidgets` | 1,000 |
| Other target | `CallLab` | 314 |
| Package test | `ArcaMaxKit/ArcaMaxKitTests` | 92 |
| Package test | `ArcaVoiceKit/ArcaVoiceKitTests` | 10,032 |
| Xcode test | `ArcaSidebarUITests` | 354 |
| Xcode test | `ArcaUITests` | 624 |
| Xcode test | `AudioRelayTests` | 144 |
| Xcode test | `GatewayUsageTests` | 128 |
| Xcode test | `MarkdownTests` | 562 |

Package tests total **10,124 LOC**; standalone Xcode test source folders total **1,812 LOC**. The production source files shared into Xcode test targets are counted only in their original feature folders.

## Platform integrations and permissions

Paths below are relative to `apps/arca/`. In tables, `V/` means `Packages/ArcaVoiceKit/Sources/` and `F/` means `ArcaVoice/Features/`. This is source evidence, not a permission or device test.

| Capability | Current implementation and permission boundary |
|---|---|
| Microphone and audio devices | `V/Capture/MicCapture.swift:1–25,408,541–584` uses `AVAudioEngine`, plus macOS input-device inspection and iOS `CallKit` integration. Voice chat, Watch live talk and Arca Max also use their own audio engines (`F/Chat/VoiceTalk.swift:26–27`; `ArcaVoiceWatch/WatchLiveTalk.swift:148–160`; `ArcaMax/Voice.swift:20,41–49`). On macOS the app declares microphone usage and an audio-input entitlement (`project.yml:167,208–211`; `ArcaVoice/Support/ArcaVoice-macOS.entitlements:4–7`). |
| System audio vs. screen recording | The Mac audio path is `CATapDescription` → `AudioHardwareCreateProcessTap` → aggregate device → I/O callback (`V/Capture/SystemAudioTap.swift:29–95`); system-audio consent is distinct from screenshot consent (`project.yml:167–169`; `V/Capture/SystemAudioTap.swift:29–31`). Chat and DayLog screenshots use `/usr/sbin/screencapture`, not ScreenCaptureKit; permission checks use Core Graphics and avoid repeated prompts (`F/Chat/ScreenGrab.swift:5–24`; `F/DayLog/DayLogEngine.swift:242–256,374–376`; `F/Shared/ScreenCapturePermission.swift:4–24`). |
| Speech and cloud STT | `V/Transcribe/AppleLiveTranscriber.swift:6–8,56–65` and `AppleFileTranscriber.swift:8–10,42–45` use `SpeechAnalyzer`; legacy `SFSpeechRecognizer` covers older OS or unsupported locales (`LegacySpeechTranscriber.swift:6–28,127–145`; `ArcaVoice/App/EngineFactory.swift:123–143`). `OpenAIDiarizedTranscriber.swift:12–56,83–108` defines OpenAI and ElevenLabs paths and cloud proxy fallback. Voice chat has a separate Apple Speech path (`F/Chat/VoiceTalk.swift:53–77,149`); Watch live talk opens the OpenAI realtime WebSocket (`ArcaVoiceWatch/WatchLiveTalk.swift:187–202`). The app declares speech use separately from mic use (`project.yml:167–169`). No WhisperKit/CoreML import found; Whisper in the cloud path is not WhisperKit. |
| Speaker attribution | `V/Diarize/Diarizer.swift:4–53` defines diarization and speaker-embedding interfaces and contains per-channel transcript merge, not a local voice model. The cloud transcription adapter parses diarized responses (`V/Transcribe/OpenAIDiarizedTranscriber.swift:12–56`). The Mac can also use a meeting roster through Accessibility below. Preserve the single Me/Other attribution requirement (`REVIEW.md:10`). |
| CallLab | Separate test app and media stack, not the product’s own transcription capture. `V/Calling/CallAudioEngine.swift:24–53` uses AVAudioEngine; `CallCodec.swift:36–60` configures AAC-ELD; `CallCrypto.swift:51–89` uses CryptoKit ChaChaPoly; `CallSignaling.swift:53–64` uses WebSocket signaling; `CallTransport.swift:2–3,47–61` uses Apple Network UDP. Its microphone declaration and mobile background-audio mode are in `project.yml:308–341`. |
| Local notifications vs. APNs | Notification prompts and delivery use `UserNotifications` (`ArcaVoice/App/SummaryNotifier.swift:2–37`; `F/Ops/ActionPlanRunner.swift:153–178`; `F/Vitals/MorningMoment.swift:343–352`). No APNs registration, push entitlement or notification extension was found in the pinned app configuration/source. Foundation `NotificationCenter` is not APNs. |
| Widgets, Live Activity, App Intents | `ArcaVoiceWidgets/ArcaVoiceWidgetsBundle.swift:1–13` registers widgets, recording Live Activity and control; `RecordingLiveActivity.swift:2–17` imports WidgetKit, ActivityKit and AppIntents; `RecordingIntents.swift:1–36` and `ArcaVoice/App/ArcaShortcuts.swift:1–25` connect actions/Shortcuts. `V/ArcaVoiceCore/RecordingActivityAttributes.swift:1–10` defines activity types. ARCA embeds these only on iOS (`project.yml:137–151`). |
| Watch, share, health | `ArcaVoice/App/PhoneWatchSync.swift:1–25,211–245` and `ArcaVoiceWatch/WatchSync.swift:1–38,57–94` use WatchConnectivity for direct phone/watch exchange, including audio files from Watch. This is not GitHub audio sync. Share enqueues into the shared App Group (`ArcaVoiceShare/ShareViewController.swift:104–150`; `V/ArcaVoiceCore/SharedInbox.swift:7–32`). HealthKit access is on iPhone and Watch (`F/Vitals/HealthVitals.swift:1–12,50–67`; `ArcaVoiceWatch/WatchDeepMeasure.swift:1–8,124–135`); desktop consumes summaries, not HealthKit (`ArcaVoice/App/RelaySync.swift:436–450`). |
| Calendar and Contacts | `F/Context/ContextEngine.swift:104–121` reads EventKit; `F/Shared/CalendarEventCreator.swift:40–54,87–107` asks for full event access and can create events. `project.yml:172–173,235–236,283–284` declares Apple Calendar usage. People/Connect uses app/server data (`V/ArcaVoiceCore/PeopleClient.swift:266–306`); Apple Contacts framework or contacts consent was not found. |
| Accessibility and global shortcuts | `F/Meeting/MeetingAXReader.swift:16–27,45–69` uses `AXIsProcessTrusted` and `AXUIElement` for meeting rosters. `F/Chat/HotkeyMonitor.swift:42–69,80–95` watches local/global modifier events for double-tap; it is not a registered key-combination shortcut. `F/Onboarding/MacPermissionCoach.swift:61–88` checks screen, microphone and Accessibility and links to System Settings. |
| Notch, floating pet, browser | `F/Notch/NotchWindowController.swift:18–57,91–120,318–325` uses a status-bar-level `NSPanel` and global mouse monitor, not a confirmed menu-bar item. `F/Notch/FloatingCompanion.swift:16–48` uses its own panel. The browser is a separate `WKWebView` window (`F/Browser/BrowserAgent.swift:54–73`; `F/Browser/BrowserAgentWindow.swift:38–55,114–119`); keep its privileges separate from the desktop UI. |
| Keychain | `V/ArcaVoiceCore/KeychainStore.swift:32–75` handles credentials; `SharedAccountBridge.swift:26–60` and `ConnectOwnerStore.swift:49–72` handle specific shared items. iOS has explicit keychain groups (`ArcaVoice/Support/ArcaVoice-iOS.entitlements:14–26`). Do not assume a separately signed desktop bundle can access existing Keychain items. |
| Login item, Bluetooth, updater, purchases, iCloud | No login-item (`ServiceManagement`/`SMAppService`), CoreBluetooth, Sparkle, StoreKit or explicit CloudKit code was found in the tracked app/package source or app entitlements. The separate ESP32 firmware implements BLE with NimBLE (`firmware/arca-core-v1/main/arca_ble.c:1–24`); its README describes an intended iOS CoreBluetooth client, not one found on main (`firmware/arca-core-v1/README.md:124–154`). Live distribution is a separate concern. No in-app updater of another kind was identified; confirm distribution and Tauri updater separately. |

Runtime behavior after changing bundle identifier/signing is **Unverified**. In particular, test fresh consent for mic, system audio, screenshots, Accessibility, calendar and notifications. Do not promise that the previous permissions or keychain access carry over.

## Persistence, sync, and servers

### Local stores and sync

| Data | Store and code-defined location |
|---|---|
| Sessions, assets, segments, speakers, notes; tasks, steps, chat logs, memory facts, proposals | The current app uses **SwiftData**, not a direct SQLite/GRDB or Core Data stack. `ArcaVoice/App/ArcaVoiceApp.swift:210–288` assembles the schema. Types are in `V/Store/Models.swift:22–231`, `TaskModels.swift:119,269,307`, `MemoryModels.swift:8`, and `OpsModels.swift:9,64`. Default production uses SwiftData’s default URL (called `default.store` in the source comment); the resolved installed path was not sampled. Beta/Test specify `Application Support/{ArcaVoiceBeta/arca-beta.store,ArcaVoiceTest/arca-test.store}` for their default accounts. The explicit non-default-account store is `Application Support/ArcaVoice/accounts/<id>/arca.store`, using `ArcaVoice` in the path even in this shared code. |
| Recording files | `Application Support/<edition>/sessions/` or `Application Support/<edition>/accounts/<id>/sessions/`; `<edition>` is `ArcaVoice`, `ArcaVoiceBeta` or `ArcaVoiceTest` (`ArcaVoice/App/SessionPaths.swift:4–7,24–55`; `ArcaVoice/App/ArcaEdition.swift:24–32`). Model paths are relative (`V/Store/Models.swift:155–169`). CallLab uses a separate root (`CallLab/CallLabView.swift:305–308`). |
| File-backed state | `Application Support/<edition>/[accounts/<id>/]chat-projects.json` and `…/vitals/` (daily JSON and `coach.json`); Mac DayLog uses `Application Support/ArcaVoice/daylog/<day>/timeline.jsonl` and snapshots. See `F/Chat/ChatProjectsStore.swift:293–301`, `F/Vitals/VitalsStore.swift:16–56,100–115`, `F/DayLog/DayLogEngine.swift:231–256,347–376`. |
| App Group and config | iOS Share inbox and Widget state live under `group.com.thezone.arca.voice` (`V/ArcaVoiceCore/SharedInbox.swift:6–34`; `NowCard.swift:84–113`). `~/.arca/` includes connector configuration and local key import inputs; account credentials use Keychain (`V/ArcaVoiceCore/ArcaConfig.swift:9–18,76–110`; `KeychainStore.swift:32–75`). Preserve account scope; never print, ingest or ship secret files as migration fixtures. |

- **GitHub sync setup:** `F/Sync/SyncCenter.swift:144–173` pins each operation to the active account, token, repo and revision, and checks that the repo is private and writable. `V/Store/GitHubSyncClient.swift:14–18,56–82,177–194` uses GitHub App device flow and verifies a repo marker. `V/Store/GitHubRelay.swift:27–33,60–71` uses `https://api.github.com/repos/<repo>/contents/<path>`. These are not Next.js routes.
- **Current vs. legacy GitHub relay:** `ArcaVoice/App/RelaySync.swift:76–140,178–274` syncs meeting metadata/transcripts/notes under `sessions/` for newly set-up accounts; pre-provisioned legacy access adds `tasks.json`, chats, project organization, opt-in vitals and presence. Mac pulls and merges on its heartbeat (`RelaySync.swift:31–57`). Audio stays local in routine sync; explicit per-recording upload/download is separate under `audio/<uid>` (`F/Sync/SyncCenter.swift:472–610`; `V/Store/GitHubSyncClient.swift:349–427`). Keep this distinction when defining a migration or rollback test.
- **Not the same as One Ledger:** No explicit CloudKit integration or active `SyncBackend` implementation was identified; `V/Store/SyncBackend.swift:4–25` has an older CloudKit comment and an interface, not evidence of working mirroring. Harness v3’s per-collection SQLite WAL, FTS5, and sqlite-vec are in the blueprint (`docs/architecture/v3/MEMORY-ENGINE.md:3–24,51–57,232`). **The PR #82 v3 clients (`HarnessV3Client.swift`, `OneLedgerClient.swift`, `LivingDossierView.swift`) are not on main.** `docs/architecture/v3/README.md:3,35,71–79` describes them on `prototype client branch`; branch-only implementation is **Unverified** here. Treat existing SwiftData data as a separate import source. Do not duplicate production writes or read old SwiftData tables as if they were the v3 schema.

### Root Next.js route call sites

The common default host is `https://arca-the-zone-bio.vercel.app`. `ArcaConfig.cloudBaseURL` has a per-install override; `ArcaCloud.baseURL` has a distinct debug override and appends the `/api/arca/cloud` base by default. `BrainClient` derives `/api/brain` from that cloud base. Max independently uses `ARCA_MAX_RELAY` with the same default origin. See `V/ArcaVoiceCore/ArcaConfig.swift:22–50`, `ArcaCloud.swift:14–22,61–93`, `BrainClient.swift:143–147`, and `ArcaMax/ChatView.swift:26`. These are source defaults, not a claim that each route is deployed or enabled.

| Method and Swift route | Call site (`apps/arca/` relative) | Handler (`app/api/arca/` or `app/api/brain/` relative, from the route prefix) |
|---|---|---|
| `POST /api/arca/device`; `GET /api/arca/me` | `V/ArcaVoiceCore/ArcaCloudAccount.swift:117–127,151–164` | `device/route.ts:16`; `me/route.ts:25` |
| `POST /api/arca/auth/apple/challenge`, `/api/arca/auth/apple`; browser `GET /api/arca/auth/google` | `F/Onboarding/AppleSignIn.swift:9–34`; `F/Onboarding/GoogleSignIn.swift:22–52`. The browser’s callback is server-side, not a separate Swift URL. | `auth/apple/challenge/route.ts:8`; `auth/apple/route.ts:9`; `auth/google/route.ts:23` |
| `GET`, `PUT /api/arca/profile`; `GET /api/arca/now` | `V/ArcaVoiceCore/ArcaProfileClient.swift:31–65`; `V/ArcaVoiceCore/NowCard.swift:196–205` | `profile/route.ts:53,61`; `now/route.ts:16` |
| `GET`, `POST /api/arca/crash` | Mac crash note fetch: `F/Connectors/CrashNoteSync.swift:80–99`; phone report: `V/ArcaVoiceCore/CrashDiagnosticsReporter.swift:126–137` | `crash/route.ts:101,38` |
| `POST /api/arca/cloud/enroll`, `/api/arca/cloud/messages` | `V/ArcaVoiceCore/ArcaCloud.swift:73–75,154–176`; `V/Intelligence/ClaudeChat.swift:10` uses the selected messages URL; direct Anthropic path is not this proxy. | `cloud/enroll/route.ts:20`; `cloud/messages/route.ts:19` |
| `GET`, `POST` subpaths of `/api/arca/cloud/composio/<path>` | `V/ArcaVoiceCore/ArcaCloud.swift:76–93`; `F/Connectors/ConnectorHub.swift:153,250–261,457–458` for account/tool calls; `F/Ops/AmbientOps.swift:61–96`; `V/Intelligence/SummaryEmailSender.swift:147–191` for tool calls and upload initiation. | `cloud/composio/[...path]/route.ts:31,32` |
| `POST /api/arca/cloud/realtime/secret`, `/api/arca/transcribe` | `ArcaVoice/App/RealtimeSecretMinter.swift:41–55`; `ArcaVoice/App/EngineFactory.swift:73–80`; `V/Transcribe/OpenAIDiarizedTranscriber.swift:34–54,83–108`. Direct provider calls are distinct. | `cloud/realtime/secret/route.ts:13`; `transcribe/route.ts:42` |
| `POST /api/brain/remember`, `/api/brain/consolidate`, `/api/brain/events`; `GET /api/brain/context` | `V/ArcaVoiceCore/BrainClient.swift:171–229,362–390` | `remember/route.ts:42`; `consolidate/route.ts:24`; `events/route.ts:12`; `context/route.ts:16` |
| `GET`, `POST /api/brain/people`; `GET /api/brain/people/<id>`, `/api/brain/people/connect-handle` | `V/ArcaVoiceCore/PeopleClient.swift:273–306,353–357`; Connect also reads the handle route (`ConnectCardClient.swift:150–153`). | `people/route.ts:21,38`; `people/[id]/route.ts:14`; `people/connect-handle/route.ts:21` |
| `POST /api/brain/connect/proof`, `/api/brain/connect/sync` | `V/ArcaVoiceCore/ConnectCardClient.swift:111–152`. The Connect relay at `https://arca-connect.arca-labs.workers.dev` is a separate backend (`ConnectCardClient.swift:73–85,196–245,318–338`). | `connect/proof/route.ts:13`; `connect/sync/route.ts:18` |
| `GET`, `POST /api/arca/max/events`; `GET /api/arca/max/runners` | `Packages/ArcaMaxKit/Sources/ArcaMaxKit/RelayClient.swift:5–40` | `max/events/route.ts:10,11`; `max/runners/route.ts:9` |

The app also opens web pages and uses independent hosts, including GitHub, provider APIs, the local gateway (`F/Notch/GatewayUsage.swift:251,277–278`), CallLab signaling/media (`CallLab/CallLabView.swift:11–13,297–305`), and the Connect relay above. Those are not root Next.js route calls.

## Third-party Swift dependencies

| Dependency | Version / license | Evidence |
|---|---|---|
| `posthog-ios` | Manifest range starts at `3.0.0`; **3.85.2 resolved** at `80b0ee9014f854a99e9593b9046260e06fb519bb`. [MIT license at the resolved commit](https://github.com/PostHog/posthog-ios/blob/80b0ee9014f854a99e9593b9046260e06fb519bb/LICENSE), with notices for specifically attributed files. | `apps/arca/project.yml:16–18,139–142,223–226,270–273`; `apps/arca/ARCA.xcodeproj/project.xcworkspace/xcshareddata/swiftpm/Package.resolved:3–11` |
| `ArcaVoiceKit`, `ArcaMaxKit` | Local path packages, not third-party SDKs; no remote package dependencies declared by either manifest. | `apps/arca/project.yml:11–15`; `apps/arca/Packages/ArcaVoiceKit/Package.swift:4–37`; `apps/arca/Packages/ArcaMaxKit/Package.swift:1–5` |

PostHog is the sole remote Swift package in the tracked resolution file. OS frameworks, external HTTP services and separately built firmware are not SPM dependencies.

## Adding one root folder without changing the web deployment

The new root folder is `desktop/`. Its Cargo workspace owns the Rust core crates and Tauri application crate; its pnpm workspace owns the React UI. This research PR changes none of the files below.

| Root owner / baseline | Concrete action in the first desktop implementation PR |
|---|---|
| `package.json:5–25,53–55`; `package-lock.json:1–9` | Keep the root Next.js scripts, npm lockfile and install as-is. Put `package.json`, `pnpm-workspace.yaml`, `pnpm-lock.yaml`, and the Cargo workspace manifest/lock in `desktop/`. Run npm from root and `pnpm --dir desktop …` or Cargo with `--manifest-path desktop/Cargo.toml` for desktop. Do not add a root workspace or import desktop TS from root web code. |
| `tsconfig.json:5–7,32–43` | Root includes all `**/*.ts` / `**/*.tsx`. `desktop` is **already excluded** (line present in initial commit `67833425`), so keep that exclusion. Give the desktop app its own TS config. Do not rely on `exclude` to block files that web code imports. |
| `eslint.config.mjs:19–29`; `package.json:9` | Add `desktop/**` to `globalIgnores` so root `eslint .` skips desktop. Run desktop's own lint separately. |
| `.vercelignore:1–31`; `vercel.json:1–19`; `next.config.ts:3–20` | Add `/desktop` to the root `.vercelignore` for CLI uploads. Keep the web project’s existing Vercel Root Directory, install/build commands, redirects, asset prefix and cron configuration. Do not assume `.vercelignore` excludes tracked Git deployment files; separately verify the project’s Git build behavior, including a desktop-only commit. Do not change Vercel project settings just to install the independent desktop workspace. |
| `.gitignore:1–12,18–23` | Existing `node_modules/` and `dist/` rules cover those output names. Add `/desktop/target/` if Cargo uses its default workspace target path, and scope any extra generated desktop output (for example Vite or installer artifacts outside `target/`) to the desktop folder. Keep both new lockfiles tracked. Keep signing credentials, local secrets and databases out of git. |
| `AGENTS.md:3–33,35–47`; `CLAUDE.md:3–11`; `REVIEW.md:5–11` | Update the product/surface inventory and install/build commands in `AGENTS.md`; add `desktop/AGENTS.md` if desktop needs specific rules. Retain path ownership, native Apple targets, XcodeGen as the project/plist authority, hashline edits, no secrets and evidence-based reporting. Update the verification skill for actual desktop build and UI evidence before changing UI; do not use the Swift verification steps as proof of a Tauri build. |

Use the [TypeScript `exclude` reference](https://www.typescriptlang.org/tsconfig/#exclude) for import behavior and Vercel’s [`.vercelignore` reference](https://vercel.com/docs/deployments/vercel-ignore) and [monorepo configuration](https://vercel.com/docs/monorepos) for deployment checks. The existing Vercel project settings and actual Git/CLI deployment result are **Unverified** here. In the implementation PR, verify root `npm ci`, `npm run typecheck`, `npm run lint`, `npm run build` and inspect the tsc file list for desktop paths. Run the desktop gates separately; this PR does not add or run those gates. Verify the root web build and desktop release independently before changing the Vercel project.

## Porting map

The destination in each row owns that slice of work. Shared folders split into rows where the UI and engine have different owners. Keep the existing SwiftUI iOS/watchOS targets; no item in this map requires a simultaneous mobile rewrite. Sizes are qualitative: **S** one narrow surface or retirement; **M** multiple contracts or a focused native adapter; **L** stateful migration, real-time behavior, or a major surface. They are not deadlines or estimates derived from LOC.

| Package module or app feature | Destination | Size | What changes / evidence |
|---|---|:---:|---|
| `ArcaVoiceCore`: portable domain, API DTOs, preferences contracts | Rust core crate | L | Separate models/wire codecs from Apple UI or buffer types. `V/ArcaVoiceCore/AudioTypes.swift:1–30`, `BrainClient.swift:19–46,143–180`. |
| `ArcaVoiceCore`: Keychain, shared mobile types | macOS native bridge | M | Desktop credential ops belong in a native adapter, not renderer JS. Leave App Group and activity types in Swift for mobile. `V/ArcaVoiceCore/KeychainStore.swift:32–75`, `RecordingActivityAttributes.swift:1–10`. |
| `Capture`: lifecycle, channel separation, recovery, file contract | Rust core crate | L | Own the recording state and on-disk contract in Rust. Keep audio samples out of IPC to React. `V/Capture/AudioCaptureEngine.swift:5–21`, `RecordingParts.swift:1–30`. |
| `Capture`: macOS mic, routing and system taps | macOS native bridge | L | Wrap Apple callbacks with an `objc2`/C FFI bridge or focused Swift binding (binding choice requires a spike); Rust owns state beyond that boundary. `V/Capture/MicCapture.swift:10–25`, `SystemAudioTap.swift:29–95`. |
| `Capture`: Windows mic and loopback equivalents | Windows native bridge | L | Separate native adapter to the same core contract; no Windows implementation in the Swift module. `V/Capture/AudioCaptureEngine.swift:5–21`. |
| `Transcribe`: cloud adapters, chunking and retry | Rust core crate | L | Own provider choice, budgets, retries, normalized channel and speaker output. `V/Transcribe/OpenAIDiarizedTranscriber.swift:12–56`, `SpeechChunker.swift:1–20`. |
| `Transcribe`: Apple Speech and legacy fallback | macOS native bridge | L | Keep native consent, availability and recognition narrow; macOS 15 needs the fallback unless the product raises its minimum. `ArcaVoice/App/EngineFactory.swift:123–143`. |
| `Diarize` | Rust core crate | M | Port turn normalization/merge and the speaker adapter contract, not a nonexistent local model. `V/Diarize/Diarizer.swift:4–53`. |
| `Calling` / CallLab | defer/drop | L | Keep Swift CallLab as reference, outside first cut; if adopted, port its wire/media separately from recording with interoperability tests. `project.yml:308–341`; `V/Calling/CallTransport.swift:47–61`. |
| `Intelligence` | Rust core crate | L | Port router, connector and edit contracts into Harness v3; preserve the stale-tag refusal in hashline. Do not reimplement T3 execution state. `V/Intelligence/ChatRouter.swift:10–29`, `Hashline.swift:1–30`; `docs/architecture/v3/ARCHITECTURE.md:7,26`. |
| `Store` | Rust core crate | L | Implement target SQLite schema; import through stable exported wire data and transition sync without dual authority. `V/Store/Models.swift:22–43`, `SessionWire.swift:1–25`; `docs/architecture/v3/MEMORY-ENGINE.md:3–24`. |
| `Vitals` package | Rust core crate | M | Reuse scoring and merge semantics only if/when condition UI ships. Not a HealthKit replacement. `V/Vitals/VitalsModels.swift:125–149,313–348`; `Packages/ArcaVoiceKit/Package.swift:22–25`. |
| `ArcaVoiceKit` umbrella | stays Swift (iOS/watchOS) | S | Keep for iOS and its extensions; do not port Swift re-exports into a Rust wrapper. The Watch target has no VoiceKit dependency. `V/ArcaVoiceKit/ArcaVoiceKit.swift:1–7`; `project.yml:405–440`. |
| `ArcaMaxKit` + Arca Max shell | defer/drop | M | Preserve separately until the new chat satisfies required runner/relay behavior; don't port a second desktop shell. `project.yml:21–54`; `Packages/ArcaMaxKit/Sources/ArcaMaxKit/RelayClient.swift:5–40`. |
| `ArcaVoice/App` desktop composition; DesignSystem | Tauri UI (React) | L | Rebuild windows/navigation and visual components; move `EngineFactory`/run orchestration out of views. `ArcaVoice/App/RootView.swift:1–20`, `EngineFactory.swift:5–35`; `ArcaVoice/DesignSystem/ArcaPet.swift:573`. |
| `Brain` | Tauri UI (React) | L | Build a new memory/dossier surface against the Rust core. Keep local SwiftData extraction logic as migration reference, not a second desktop brain. `F/Brain/MacMemoryPane.swift:1–18`, `F/Brain/BrainEngine.swift:122`; `docs/architecture/v3/MEMORY-ENGINE.md:3–24`. |
| `Browser` | defer/drop | L | Do not port the browser agent into the main UI webview. Treat the approved isolated browser surface as its own later slice. `F/Browser/BrowserAgent.swift:54–73`; `docs/architecture/v3/BROWSER-ENGINE.md:1–20`. |
| `Chat` | Tauri UI (React) | L | Rebuild composer, messages, thread/project and approval UX over Harness v3; voice capture, hotkey and screen capture use native adapters. `F/Chat/MacChatPane.swift:79,125,183,418`; `F/Chat/HotkeyMonitor.swift:42–69`. |
| `Connectors` | Rust core crate | L | Own authorization, import/export and polling in core; connector setup/status belongs in React. Preserve account scoping and external service contracts. `F/Connectors/ConnectorHub.swift:153,250–269,457–458`, `ObsidianAutoImport.swift:11–25`. |
| `Context` | Rust core crate | M | Aggregate context from connectors; native EventKit adapter supplies calendar events. `F/Context/ContextEngine.swift:35,104–121`. |
| `DayLog` | defer/drop | L | Keep passive screenshots/app focus tracking outside the first cut; import only after consent and retention are settled. `F/DayLog/DayLogEngine.swift:130,222–256,347–376`. |
| `Growth` | defer/drop | M | Skills/shop/progress do not block recording, memory or T3 chat. `F/Growth/ShopView.swift:1–18`; `F/Growth/SkillsView.swift:1–15`. |
| `Home` | Tauri UI (React) | L | Rebuild companion shell, recording control, library/wiki links and task rail; Rust owns the data. `F/Home/CompanionHomeView.swift:56,889,935,979`. |
| `Meeting` | macOS native bridge | M | Read AX roster data behind consent, send portable roster data to Rust. `F/Meeting/MeetingAXReader.swift:16–27`; `MeetingRosterWatcher.swift:98–110`. |
| `Notch` window/hover/floating surfaces | macOS native bridge | L | Bridge the placement, all-spaces/activation and global mouse behavior; put content in Tauri if/when these windows ship. Use ordinary app windows first. `F/Notch/NotchWindowController.swift:18–57,91–120`; `FloatingCompanion.swift:16–48`. |
| `Notices` | Tauri UI (React) | S | Render notice feed in UI; it is not an APNs replacement. `F/Notices/NoticeBell.swift:9–29,66,170`; `V/ArcaVoiceCore/ArcaNotices.swift:31`. |
| `Onboarding` | Tauri UI (React) | M | Wire first-run UI and account choice to native permission APIs and server auth; retain iOS-native sign-in as needed. `F/Onboarding/MacOnboardingGate.swift:13–26`, `MacPermissionCoach.swift:61–88`, `AppleSignIn.swift:9–34`. |
| `Ops` | Rust core crate | L | Preserve plan approvals, scheduling and policy boundaries; execution goes through the chosen T3 bridge. `F/Ops/ProposalEngine.swift:8–26`; `F/Ops/ActionPlanRunner.swift:153–178`; `docs/architecture/v3/ARCHITECTURE.md:7,26`. |
| `Profile` | Tauri UI (React) | M | Render profile/Connect over signed-in data. Keep server and Connect relay contracts separate. `F/Profile/MacProfileView.swift:1–18`; `V/ArcaVoiceCore/ConnectCardClient.swift:79–98`. |
| `Record` | Rust core crate | L | Replace SwiftData-coupled recording orchestration; React renders state, never owns the device stream. `F/Record/RecordingCoordinator.swift:1–33`; `ArcaVoice/App/FinalPassRunner.swift:10–30`. |
| `Sessions` | Tauri UI (React) | L | Rebuild list, playback/seek and annotated transcript over core APIs. Port recording models and download transactions under `Store`, not in the UI. `F/Sessions/SessionDetailView.swift:10,1387`, `SessionPlayback.swift:1–25`. |
| `Settings` | Tauri UI (React) | M | UI edits settings through scoped core commands; native credentials stay off the WebView. `F/Settings/SettingsView.swift:11,846–852`; `ArcaCloudSection.swift:169`. |
| `Shared` portable UI behaviors | Tauri UI (React) | M | Preserve markdown/document rendering and affordances, not SwiftUI components; move filesystem/retention and protected APIs behind commands. `F/Shared/MarkdownParsing.swift:5,280,345`; `StorageJanitor.swift:69–73`. |
| `Shared`, `Chat`, `Context`: user-mediated desktop OS APIs | macOS native bridge | M | Expose only approved EventKit, screen permission, global hotkey and notification operations. `F/Shared/CalendarEventCreator.swift:40–54`; `F/Shared/ScreenCapturePermission.swift:13–24`; `F/Chat/HotkeyMonitor.swift:42–69`; `ArcaVoice/App/SummaryNotifier.swift:2–37`. |
| Equivalent Windows global shortcut, screen and notification UI hooks | Windows native bridge | M | Supply separate adapters only after matching privacy and product behavior; no Apple API parity promise. Current reference paths are the preceding row. |
| `Sync` | Rust core crate | L | Port metadata/audio distinction, privacy checks and legacy import until mobile compatibility or a coordinated cutover is verified. React displays state. `F/Sync/SyncCenter.swift:144–173,472–610`; `ArcaVoice/App/RelaySync.swift:76–140`. |
| `Tasks` | Tauri UI (React) | L | Rebuild task boards, reviews and delegation UI over core-owned task state and approvals; move `TaskEngine` rules into core. `F/Tasks/TaskEngine.swift:12–25`; `F/Tasks/MacActionsPane.swift:7–18`; `F/Tasks/ActionsReview.swift:1071`. |
| `Vitals` app feature, `Zone` | defer/drop | L | Do not promise Mac HealthKit replacement or focus automation in first cut. Revisit condition UI against authorized summaries. `F/Vitals/VitalsEngine.swift:16–25,220`; `F/Zone/ZoneEngine.swift:15,170`. |
| iPhone and Watch companion surfaces, widgets/Live Activities, share, iOS Shortcuts and HealthKit | stays Swift (iOS/watchOS) | L | Preserve native lifecycle and permissions; transition service contracts without replacing UI. `project.yml:130–151,343–440`; `ArcaVoice/App/PhoneWatchSync.swift:1–25`; `F/Vitals/HealthVitals.swift:1–12`. |
| Root web and hosted auth/proxy/Brain/Max routes | server (Next.js) | M | Keep existing root deployment. Change contracts only with explicit consumers and compatibility tests, not as part of bootstrapping the desktop workspace. `package.json:5–24`; `app/api/arca/cloud/composio/[...path]/route.ts:30–32`; route table above. |

For the first vertical slice, use a normal desktop window, mic/system capture, a local session/transcript and one Harness v3/T3 Code turn. Treat the old SwiftData and GitHub sync data as compatibility inputs, not authorities for the v3 SQLite brain. Defer browser, condition, passive screen history, CallLab and shell flourishes until the core flows have tests and an owner.

## Replication Appendix

**Access required:** local checkout containing the private baseline commit, Git, Python 3, and access to cited public documentation. No Arca account, credential, device, or running app is required. **Snapshot date:** 2026-11-27 KST. The [LOC script](evidence/inventory/inventory-loc.py) and [summary output](evidence/inventory/inventory-loc-summary.txt) are checked in. Bulky raw logs stayed local.

### Signal definitions

| Signal | What it means |
|---|---|
| Non-blank Swift LOC | One line whose stripped UTF-8 text is nonempty, read from a tracked blob at the baseline. Comments, previews and fixtures in production folders count. |
| Source-group boundary | SwiftPM module/test comes from the segment after `Sources/` or `Tests/`. Feature comes from the first directory under `ArcaVoice/Features/`. Xcode test comes from its physical test folder, not all the files it compiles. |
| Capability / route evidence | Active imports/declarations and call sites in pinned source, cross-checked against target configuration and route files. Comments can identify a lead but do not prove that it runs. |

**Outcome sensitivity:** Counting physical lines including blanks would give larger totals; excluding comments and production-tree previews would give smaller totals. Counting shared Swift source once per Xcode target would duplicate work. The destination map uses subsystem boundaries, not an LOC threshold.

### Verbatim queries

Run at the repo root. The commands below reproduce the source inventory and the pinned-file checks.

```sh
R=553394c85676abd7fabd488a95e0f331e7a8f40d
git ls-tree -r --name-only "$R" -- app/api docs/architecture/v3 apps/arca/Packages apps/arca/ArcaVoice
git grep -n -E '^[[:space:]]*(@preconcurrency[[:space:]]+)?import[[:space:]]|AudioHardware|CATapDescription|ScreenCaptureKit|screencapture|PHPhotoLibrary|MenuBarExtra|NSStatusBar|NSEvent.addGlobalMonitor|SMAppService|SMLoginItem|LaunchAgent|CKContainer|cloudKitDatabase|aps-environment|CNContactStore|CBPeripheral|ModelConfiguration' "$R" -- 'apps/arca/*.swift' 'apps/arca/*.entitlements'
git grep -n -E '^[[:space:]]*(import (AVFoundation|AVFAudio|ScreenCaptureKit|CoreAudio|Speech|WhisperKit|CoreML|UserNotifications|ActivityKit|WidgetKit|WatchConnectivity|EventKit|Contacts|AppIntents|ApplicationServices|Carbon|Security|CoreBluetooth|Sparkle|StoreKit|CloudKit|ServiceManagement|HealthKit)|.*\b(AVAudioEngine|AudioHardwareCreateProcessTap|AudioHardwareCreateAggregateDevice|SCStream|SpeechAnalyzer|SFSpeechRecognizer|AXIsProcessTrusted|AXUIElement|SMAppService|SecItem(Add|CopyMatching)|CGEventTapCreate|RegisterEventHotKey|EKEventStore|CNContactStore|registerForRemoteNotifications|requestAuthorization|NSStatusItem|NSPanel|CBCentralManager|NWProtocolQUIC|CallKit)\b)' "$R" -- 'apps/arca/*.swift'
git grep -n -E '(URL\(string:|/api/|api\.github\.com|/repos/|appendingPathComponent\("api\b|health\.apple|api\.elevenlabs|api\.deepgram)' "$R" -- 'apps/arca/*.swift'
git grep -n -E '(import (SQLite3|GRDB|SwiftData|CoreData)|CREATE TABLE|CREATE VIRTUAL TABLE|applicationSupportDirectory|groupContainerURL|containerURL\(forSecurityApplicationGroupIdentifier|sqlite3_open|\.sqlite|\.jsonl|appendingPathComponent\("\.arca"|OneLedger|RelaySync)' "$R" -- 'apps/arca/*.swift'
git blame -L 39,43 "$R" -- tsconfig.json
git grep -n -E 'HarnessV3Client|OneLedgerClient|LivingDossierView|prototype client branch' "$R" -- docs/architecture/v3
git ls-tree -r --name-only "$R" -- apps/arca | grep -E '(^|/)(HarnessV3Client|OneLedgerClient|LivingDossierView)\.swift$'
```

The last `grep` returns 1 (no names match), not a build failure. Use `git show "$R:<path>" | nl -ba` to inspect cited lines. Check returned imports and endpoint construction in their source context; tests and preview URLs are not production consumers.

### Derivation pseudocode

```text
REV = 553394c85676abd7fabd488a95e0f331e7a8f40d
PREFIX = apps/arca/
count[group] = sum(nonblank_swift_lines(blob) for each tracked Swift blob in group at REV)
total[kind] = sum(count[group] for groups of kind)
```

App shell and other targets are separate from the package/feature totals. Do not sum the row for an individual file twice when its source is shared into a target. No extrapolation or estimation is used.

### Rebuild command

Run from the repo root:

```sh
python3 docs/rust-rewrite/evidence/inventory/inventory-loc.py 553394c85676abd7fabd488a95e0f331e7a8f40d > /tmp/arca-inventory-loc.txt
sed '/^Per-file results$/,$d' /tmp/arca-inventory-loc.txt | sed '$d' | diff -u docs/rust-rewrite/evidence/inventory/inventory-loc-summary.txt -
```

The script emits the per-file counts as well as the checked-in summary. Compare the target table to `apps/arca/project.yml` and the generated deployment settings. Cross-check client route paths and verbs with `app/api/**/route.ts` at the baseline. There is no build or render for this Markdown inventory.

### Drift, limits and known gaps

- **Unverified:** exact installed production SwiftData store location, existing user migration scope, old-store import behavior, how signing changes affect permissions and keychain, and runtime device/OS behavior. No installed app data was read.
- **Unverified:** whether the tracked server routes and external services are live for a specific install; Vercel project settings and actual Git/CLI deployment behavior. No authenticated endpoint calls were sent.
- **Unverified:** branch-only Harness v3 client behavior, current live desktop release/update policy, and a firmware-to-Arca Bluetooth connection. The static inventory cannot prove the absence of an integration outside the tracked targets or separate deployed components.
- **Unverified:** Windows and macOS adapter feasibility/parity and relative porting effort. Size labels are architectural judgment; no desktop port was built or tested. Swift tests, UI screenshots, and runtime checks were not run for this docs-only change.
