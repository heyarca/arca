# Porting plan: Rust core + Tauri v2 desktop

**Status: plan only. Nothing is ported.** The plan has eight phases with exit gates, and starts with four Rust crates. Four facts shape it. The meeting library and chat history are in local SwiftData and a GitHub relay, not behind the Next.js server. `SpeechAnalyzer` is a Swift-only API. Harness v3 must keep serving iOS and Telegram when the desktop window is closed. The Swift Mac app keeps syncing on its own timer, so a data handoff needs a rule that both apps follow.

Baseline: `heyarca/arca-archived` main at `553394c85676abd7fabd488a95e0f331e7a8f40d`. Evidence cutoff: 2026-11-27 KST. Inputs: [current-app.md](./current-app.md), [research.md](./research.md), [reference-apps.md](./reference-apps.md), [t3.md](./t3.md) and [`docs/architecture/v3/`](../architecture/v3/README.md) from PR #82. This document links to those sections instead of repeating them. Paths without a prefix are relative to the repo root; `V/` and `F/` are the short forms used in current-app.md (`apps/arca/Packages/ArcaVoiceKit/Sources/` and `apps/arca/ArcaVoice/Features/`).

## 1. Scope and non-goals

| Moves to `desktop/` | Stays where it is |
| --- | --- |
| The macOS desktop UI (target `ARCA` on macOS, `apps/arca/project.yml:130–211`) is rebuilt in React inside Tauri v2. | iOS, watchOS, widgets, Live Activity, share extension and Shortcuts stay SwiftUI (`apps/arca/project.yml:343–440`). |
| Portable engine logic from `ArcaVoiceKit` is rewritten in Rust: domain types, recording lifecycle, transcription routing, device-local store, sync, chat routing, hashline edits, task and plan rules. See the [porting map](./current-app.md#porting-map). | `ArcaVoiceKit` stays for iOS. The Swift macOS target stays the shipping desktop app until the P6 gate. |
| A Windows desktop build becomes possible (P5). | The Next.js server at the repo root. P0–P6 need no route change. The one exception is the optional native sign-in callback, which is not scheduled and would ship as its own web PR (§4, P1). |
| A Rust client for the Harness v3 API. | Harness v3, the brain write service, T3 Orchestrator V2 and `codex app-server` stay separate per-user services, as in PR #82 (`docs/architecture/v3/ARCHITECTURE.md:7–21`). |

Non-goals:

- No port in this PR. This PR adds `docs/rust-rewrite/` only.
- No change to shipping Swift code before P4. Minsung's 11/27–12/1 Harness v3 dogfood and the 12/2–12/15 gesture and brief work run on the existing Swift apps (`docs/architecture/v3/README.md:92–97`). P0–P3 add files under `desktop/` and make four root edits (§3.3). They read files under `apps/arca` and change none.
- No Tauri on iOS or watchOS, and no Electron shell.
- No Mac App Store build, unless the owner reverses this before the first signing gate in P3 (D8).
- No Harness v3 or authoritative brain database inside the desktop window or tray process (§2.1). No offline copy of team or restricted brain data through P6 (§2.2).
- No native deep-link sign-in in P1. It needs a change to two server routes and its own deploy (§4, P1).
- Deferred from the first cutover (the owner confirms at P0, D11): CallLab, Arca Max, the browser agent, DayLog, Growth, Vitals and Zone UI ("defer/drop" in the [porting map](./current-app.md#porting-map)); connectors other than the two in P4; summary e-mail sending, ambient auto-brief and crash-note sync. The notch and floating companion windows are a native-bridge row in the porting map, not a dropped one: they are built after P6 only if D11 keeps them, and ordinary windows come first.

## 2. Target architecture

### 2.1 Processes

| Process | Runs | Owns | Does not own |
| --- | --- | --- | --- |
| Arca desktop host | Rust binary built with Tauri v2. The Rust core is linked in. | Windows, tray, IPC, capabilities, recording, the device-local database, read replicas, relay sync, Keychain access, updater, the Harness v3 client. | Run execution state. Authoritative brain collections. Codex credentials. |
| WebView | WKWebView on macOS, WebView2 on Windows. Separate OS processes ([research.md](./research.md#tauri-v2)). | Rendering and input for the React UI. | Secrets, audio frames, database handles, child processes, direct network calls to Harness v3 or T3. |
| Harness v3 | Per-user service on the Mac host, loopback, own launchd service and SQLite WAL (`docs/architecture/v3/ARCHITECTURE.md:21–26`). | Users, devices, project permissions, intake keys, router, approvals, delivery to desktop, iOS and Telegram. | Thread and tool events. |
| Brain write service | One authoritative writer per collection: a personal collection on that user's registered Mac, a team collection on one team-managed host (`docs/architecture/v3/MEMORY-ENGINE.md:19–20`). | Commits, facts, promises, search indexes for its collection. | Other collections. |
| T3 Orchestrator V2 | Node process pinned to `8bbdd336`, own port and data directory ([t3.md](./t3.md#t3-code-at-the-pinned-commit)). | Threads, runs, tool events, command receipts, effect outbox. | Arca permissions and approvals. |
| `codex app-server` | One per user, child of T3, JSON-RPC over stdio. | The provider turn in a per-task Git worktree. | Anything else. The worktree is not a security boundary by itself: PR #82 requires a separate boundary for paths, network and credentials (`docs/architecture/v3/ARCHITECTURE.md:45`), and it must be confined by a tested OS policy. |
| Next.js server | Vercel. | Account, device claim, cloud grants and proxy, `/api/brain` routes ([route table](./current-app.md#root-nextjs-route-call-sites)). | Local recordings. |

**Frozen through P6 (option A in [t3.md](./t3.md#compare-the-boundaries)):**

- Harness v3, the brain write service, T3 and Codex are services outside the desktop app. They keep running when the desktop window is closed, because iOS and Telegram start and watch runs without it.
- Each user's services run under that user's own logged-in macOS account or on a separate host. Separate state directories under one OS user are not accepted (`docs/architecture/v3/ARCHITECTURE.md:21`). The desktop app never starts a runner for another user.
- The desktop host reaches Harness v3 from Rust over the same HTTP and SSE API that iOS uses (`docs/architecture/v3/ARCHITECTURE.md:29`). The WebView never holds a Harness or T3 session.

Which language the 12/1 dogfood services are written in is **Unverified**: PR #82 describes them, but no Harness server code is on main. Decision D2 covers only who owns their deployment and in which language they are written, not where they run.

### 2.2 Data ownership

| Data today | Target owner | Migration |
| --- | --- | --- |
| 11 SwiftData models: sessions, audio assets, segments, speakers, notes, tasks, task steps, chat log entries, memory facts, reply and action proposals (`apps/arca/ArcaVoice/App/ArcaVoiceApp.swift:242–254`) | `arca-store` app database, one per account: device-local state only (sessions, transcripts, tasks, chats, settings, outbox, cursors). The desktop is its only writer. | P4, through the export manifest below. Rust never reads the SwiftData store file. |
| Recording files under `Application Support/<edition>/sessions/`, or `Application Support/<edition>/accounts/<id>/sessions/` for a non-default account (`apps/arca/ArcaVoice/App/SessionPaths.swift:38–47`) | `arca-audio` writes the same relative-path contract in the new app's own data directory, per account. | P4 copies files by session ID and checks SHA-256. Originals are not deleted. |
| File-backed state: `chat-projects.json`, `vitals/`, `daylog/` ([current-app.md](./current-app.md#local-stores-and-sync)) | App database for chat projects. Vitals and DayLog are deferred. | Listed in the manifest with a disposition; nothing is dropped silently. |
| GitHub relay: `sessions/` for every paired account; `tasks.json`, chats, vitals and presence only where the local connection permits the legacy relay (`apps/arca/ArcaVoice/App/RelaySync.swift:90–131`) | `arca-store` sync module. Read-only attach in P1; writer only after the P4 handoff. | None while iOS uses the relay. A change of sync transport is a separate decision after P6. |
| Brain facts, people, promises | The brain write service for that collection (§2.1). For **personal** collections the desktop holds a replica: a scoped snapshot plus ordered deltas, and an outbox of offline commands (`docs/architecture/v3/MEMORY-ENGINE.md:20–21`). **Team and restricted** collections are online only through P6: the server authorizes every read, and the desktop keeps no cache and has no offline fallback for them. | Follows the PR #82 stages (`docs/architecture/v3/MEMORY-ENGINE.md:337–345`). It is a different cutover from the relay handoff and has its own gate. |
| Harness intake, approvals, delivery receipts; T3 threads and events | Harness v3 database; T3 `statev2.sqlite`. | None. The desktop reads through the Harness API and never opens either file ([t3.md](./t3.md#storage-execution-and-recovery)). |
| Credentials in Keychain (`V/ArcaVoiceCore/KeychainStore.swift:32–75`) | OS secret store, reached only from Rust. | No carry-over. The user signs in again (§2.5). |

Rules:

- One authoritative writer per collection and per database file. A replica never opens the authoritative WAL file, and no WAL file sits on a network volume (`docs/architecture/v3/MEMORY-ENGINE.md:20`). Replica writes are commands sent to the collection's host.
- The React UI gets rows through commands and never gets SQL access.
- **Export manifest (P4).** `SessionWire` is the relay format and is not enough: it carries the directory name as `uid` but has no retry state, processing error, participants or audio assets (`V/Store/SessionWire.swift:23–36,44–46` against `V/Store/Models.swift:30–51`). The export is a versioned, per-account manifest that lists every model and file with one disposition: *preserve* (same fields and relationships), *import* (mapped, with the mapping written down), *archive* (kept in the export, not loaded) or *exclude* (with the reason).
- **Writer handoff (P4, P6).** The Swift Mac app syncs on a timer (`apps/arca/ArcaVoice/App/RelaySync.swift:31–42`); a setting in the new app cannot stop it. The handoff is: quiesce the old writer, let its last sync finish and record the relay revision, back up, import, reconcile anything newer than that revision, then enable writes in the new app. Exactly one app owns relay writes at any time. Both apps honour a persisted handoff state; where the Swift app cannot, it is quit and disabled, and that condition is enforced, not assumed.

### 2.3 Typed IPC

- **Commands** for request and response, **events** for small notifications, **channels** for ordered streams such as transcript text and run events. Tauri documents channels as the fast, ordered path and warns that events are not meant for large data ([Tauri: calling the frontend](https://v2.tauri.app/develop/calling-frontend/#channels)).
- **Typed bindings** with [tauri-specta](https://github.com/specta-rs/tauri-specta) (MIT): Rust command and event signatures generate one TypeScript file. Anarlog, Screenpipe and an older Tauri-based release of Cap use it ([reference-apps.md](./reference-apps.md#hyprnote)). Its Tauri v2 line is still a release candidate: the newest version on crates.io is `2.0.0-rc.29`, and stable `1.0.2` targets Tauri v1. Pin it with `=`. The gate runs a named generation step and then fails if the committed file differs (§3.4). **Unverified:** that `2.0.0-rc.29` builds against Tauri 2.12.7; P0 checks it. If it does not, write the wrappers by hand and replace the diff with contract tests that round-trip every command and event payload through both sides.
- **Capabilities:** every Arca command is on an explicit allowlist per window. No remote origin gets command access ([research.md](./research.md#tauri-v2)). A window that renders untrusted content gets named Arca commands only: no generic opener, no clipboard read, no file or shell permission. P1 asserts the effective capability set of that window.
- **Never over IPC:** audio samples, tokens, file handles. The UI gets meter levels and transcript text only.

### 2.4 Native bridges

| Need | macOS | Windows |
| --- | --- | --- |
| Microphone | `cpal` 0.18.2 (Apache-2.0), as Anarlog does ([reference-apps.md](./reference-apps.md#hyprnote)). Replaces `AVAudioEngine` in `V/Capture/MicCapture.swift:1–25`. | `cpal`, same adapter. |
| System audio | Core Audio process tap, the same path the Swift app uses (`V/Capture/SystemAudioTap.swift:29–95`). [`AudioHardwareCreateProcessTap`](https://developer.apple.com/documentation/coreaudio/audiohardwarecreateprocesstap(_:_:)) is a C-level API (Objective-C and Swift interfaces) available from macOS 14.2. Call it from Rust with `cidre` 0.30.1 (MIT, used by Anarlog) or `objc2-core-audio` 0.3.2. P3 starts with a spike to choose. | WASAPI loopback with the `wasapi` crate 0.27.0 (MIT) ([research.md](./research.md#runtime-audio-and-distribution)). |
| Permissions | Info.plist needs `NSMicrophoneUsageDescription`, `NSAudioCaptureUsageDescription` and `NSSpeechRecognitionUsageDescription` (today in `apps/arca/project.yml:167–169`). The system-audio key exists from macOS 14.2 ([Apple](https://developer.apple.com/documentation/bundleresources/information-property-list/nsaudiocaptureusagedescription)). Entitlement: `com.apple.security.device.audio-input`, the only one the Swift Mac app has (`apps/arca/ArcaVoice/Support/ArcaVoice-macOS.entitlements:4–7`). | Consent behaviour for microphone and loopback capture is **Unverified**; P5 tests it on a clean machine. |
| On-device speech | [`SpeechAnalyzer`](https://developer.apple.com/documentation/speech/speechanalyzer) is Swift-only and needs macOS 26.0. Rust cannot bind it through Objective-C. [`SFSpeechRecognizer`](https://developer.apple.com/documentation/speech/sfspeechrecognizer) has an Objective-C interface from macOS 10.15 and is the app's fallback today (`apps/arca/ArcaVoice/App/EngineFactory.swift:123–143`). Options are in decision D5. | No Apple Speech. Options are in decision D5. |
| Cloud speech | `POST /api/arca/transcribe` ([route table](./current-app.md#root-nextjs-route-call-sites)). It sends audio off the device, so by product policy (§2.5) it is an explicit, opted-in user action and never part of plain recording. Pure Rust, same code on both systems. | Same. |
| Calendar, Accessibility roster, global hotkey, notifications, screenshots | Small adapters in the app crate behind commands; Tauri plugins where one exists ([research.md](./research.md#desktop-integrations)). Each one asks for consent again. | Separate adapters, added only after the macOS behaviour is fixed. |

Each bridge sits behind a Rust trait in `arca-audio` or the app crate, so the core tests run without a device.

### 2.5 Secrets and cloud grants

- Store tokens with the [`keyring`](https://github.com/open-source-cooperative/keyring-rs) crate 4.2.0 (MIT or Apache-2.0). With its default `v1` feature the released crate selects `apple_native_keyring_store::keychain::Store` on macOS and `windows_native_keyring_store::Store` on Windows ([`src/v1.rs`](https://docs.rs/crate/keyring/4.2.0/source/src/v1.rs)), that is, the Keychain and the [Credential Manager](https://learn.microsoft.com/en-us/windows/win32/secauthn/credentials-management). **Unverified:** its runtime behaviour in a signed build; P3a tests it.
- The new app does not read the Swift app's Keychain items. Sharing needs a common access group in both apps' entitlements ([Apple](https://developer.apple.com/documentation/security/sharing-access-to-keychain-items-among-a-collection-of-apps)); the plan is a fresh sign-in instead.
- **Server authorization.** The client holds two credentials: the **device token** from `POST /api/arca/device`, and the **cloud grant** that `POST /api/arca/cloud/enroll` issues from device proof (`app/api/arca/cloud/enroll/route.ts:18–20`). The account claim is server-side state on the device, set during browser sign-in; it is not a third client credential. `cloud/messages` requires a grant or invite (`app/api/arca/cloud/messages/route.ts:19–21`, `lib/arca/provider-grants.ts:38–52`). `transcribe` accepts a session, a device token or a grant (`app/api/arca/transcribe/route.ts:46–52`, `lib/arca/identity.ts:31–42`).
- **Product policy, enforced in this client, not by the server.** No audio or text is uploaded to Arca Cloud until the user has turned Arca Cloud on (enrolment) and confirmed the action. The Swift app enrols only after the user asks (`V/ArcaVoiceCore/ArcaCloud.swift:117–119`); the new app keeps that rule.
- `~/.arca/` connector config and key-import files are read only by Rust, never copied into fixtures or logs (`V/ArcaVoiceCore/ArcaConfig.swift:76–110`).
- Codex and other provider logins stay in the per-user runtime home that T3 and Harness v3 manage (`docs/architecture/v3/ARCHITECTURE.md:43`).

### 2.6 Updater, signing, notarization

- **Channel (D8, recommended):** Developer ID signing, hardened runtime, notarization and stapling on macOS ([Tauri](https://v2.tauri.app/distribute/sign/macos/), [Apple](https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution)), with the Tauri updater. The Swift app already builds with hardened runtime and without App Sandbox (`apps/arca/project.yml:201`; entitlements file above). Entitlements and Info.plist keys are declared under `src-tauri/` ([Tauri](https://v2.tauri.app/distribute/macos-application-bundle/)).
- **First signing gate: P3a.** It is the first phase whose results depend on the signing identity (permission prompts, entitlements, Keychain). Its prerequisites are a Developer ID certificate, notary credentials, and decisions D4 and D8. P0–P2 use locally built, ad-hoc signed bundles and make no claim about distribution.
- **Updates:** the Tauri updater plugin 2.14.1. Update artifacts are signed with a separate updater key, and this check cannot be turned off ([Tauri](https://v2.tauri.app/plugin/updater/#signing-updates)). The private key is a release secret and never enters git.
- **Windows:** Authenticode for the executable and installer, WebView2 Evergreen bootstrapper ([research.md](./research.md#runtime-audio-and-distribution)).
- How the Swift Mac app is distributed today, and whether it has an updater, is **Unverified** ([current-app.md](./current-app.md#platform-integrations-and-permissions) found no updater code).

### 2.7 Crates

Start with four. A new crate needs a concrete reason: a second binary, a platform dependency that must not reach another target, or a measured build-time problem.

| Crate | One line | Replaces (Swift) | First used |
| --- | --- | --- | --- |
| `arca-core` | Domain types, API DTOs, clients for the Next.js routes, cloud grant handling, chat routing, hashline edits, task and plan rules, the Harness v3 client and run state. No platform APIs. | `ArcaVoiceCore` (portable part), `Intelligence`, `Diarize` merge rules; `F/Tasks/TaskEngine.swift`, `F/Ops`, `F/Context`, `F/Connectors` | P1 |
| `arca-store` | SQLite through `rusqlite` 0.43.0 with `sqlite-vec` 0.1.9: the app database, brain replicas, migrations, GitHub relay sync, export import. | `Store`, `F/Sync`, `apps/arca/ArcaVoice/App/RelaySync.swift` | P1 |
| `arca-audio` | Recording state machine and file contract; mic and system-audio adapters per OS; transcription adapters (cloud, Apple Speech bridge). | `Capture`, `Transcribe`, `F/Record` | P3 |
| `arca-desktop` (`apps/desktop/src-tauri`) | The Tauri v2 app: commands, events, channels, capabilities, OS adapters (Keychain, permissions, hotkey, notifications), updater. | `apps/arca/ArcaVoice/App` composition, `KeychainStore`, `F/Meeting`, `F/Onboarding` permission checks | P0 |

Why three core crates and not one: `arca-audio` pulls in Core Audio and WASAPI bindings that a headless service or an iOS build (P7) must not compile; `arca-store` carries the bundled SQLite C build without audio. `rusqlite` 0.43.0 depends on `libsqlite3-sys` 0.40.0, whose released bundled build sets `SQLITE_ENABLE_FTS5` ([build.rs](https://docs.rs/crate/libsqlite3-sys/0.40.0/source/build.rs)), and `sqlite-vec` links statically through its Rust crate ([sqlite-vec docs](https://github.com/asg017/sqlite-vec/blob/main/site/using/rust.md)). **Unverified:** the FTS5 `trigram` tokenizer and `vec0` with 384 dimensions (`docs/architecture/v3/MEMORY-ENGINE.md:229–232`) in that exact build; P4 starts with that test.

The React UI replaces the SwiftUI views in `F/Chat`, `F/Home`, `F/Sessions`, `F/Tasks`, `F/Brain`, `F/Settings`, `F/Profile`, `F/Notices`, `F/Shared` and `apps/arca/ArcaVoice/DesignSystem`.

### 2.8 Shared UI contracts

These are contracts between the Swift app and the new UI that no engine crate owns. Each has an owning phase and a gate. Only a contract with its own test suite gets a package.

| Contract | Today | Desktop rule | Phase | Gate |
| --- | --- | --- | --- | --- |
| Markdown | Hand-written Swift parser and SwiftUI renderer | The `@arca/markdown` package ([markdown.md](./markdown.md#recommendation)) | P1, P2, P4 | The Markdown gates in §4 |
| UI strings | Korean and English pairs written inline as `L(ko, en)` (`V/ArcaVoiceCore/ArcaLocalization.swift:93–98`); the language follows the device or an explicit choice (`:27–65`). The only catalogs are three `InfoPlist.xcstrings` files for permission prompts. | One string catalog inside the app (`apps/desktop/src/strings/ko.json` and `en.json`, typed keys). When a screen is ported, its strings are taken from the `L(` call sites of the Swift view it replaces, listed with `git grep -n 'L("'` on that file and reviewed; permission prompt text comes from the `.xcstrings` files. Markdown, transcript and other source text is never translated. Not a package: one consumer, and key parity is its only contract. | P0 for the catalog and the language setting; each later phase for its screens | The type check fails on a key missing in either language; a lint rule rejects user-visible string literals in components; each new screen has a screenshot in both languages |
| Dates and numbers | Formatters use `ko_KR` or `en_US` from the language choice (`V/ArcaVoiceCore/ArcaLocalization.swift:87–90`); wire timestamps use fixed formats | `Intl` date, number, duration and relative-time formatting with the app language, never the WebView default; wire formats unchanged | P1 | Unit tests with a fixed clock and time zone in both languages: day boundary, hour cycle, duration, relative date |
| Accessibility | Labelled read-only checkbox (`F/Shared/ArcaMarkdown.swift:116–121`); table column width and typography scale with text size (`F/Shared/ArcaMarkdown.swift:182–192`, `apps/arca/ArcaVoice/DesignSystem/ArcaFont.swift:37–57`) | Real heading, list and table semantics with column headers; checkbox state readable and not editable; text reflows at 200% zoom without clipping; keyboard reach for copy and scroll controls | P1 for rendering, P2 for composer and approvals, P5 for Narrator, P6 for the full pass | End-to-end tests assert roles, table headers and checkbox state; a 200% zoom screenshot per screen; a recorded VoiceOver pass |
| Status glyphs | PR #82: five Arca status marks, only the latest by sequence, failure and cancel shown in the card (`docs/architecture/v3/RELATIONSHIP-OS.md:145–153`). SF Symbols do not exist in a WebView. | An Arca-owned SVG set with accessible names; never colour-only | P4 | Out-of-order status fixtures show only the highest sequence; every glyph has an accessible name; failure is visible without the glyph |
| Pet sprites | Animated sprite; a still pose under Reduce Motion (`apps/arca/ArcaVoice/DesignSystem/ArcaPet.swift:584–630`) | Only if D11 keeps the pet in ordinary windows. `prefers-reduced-motion` gives the still pose; animation stops when the window is hidden | P2, if kept | With reduced motion on, no animation frame is requested; with the window hidden, no timer runs |
| Dark mode and paper | Adaptive tokens; the paper reading surface keeps fixed light colours in both modes (`apps/arca/ArcaVoice/DesignSystem/ArcaTheme.swift:48–55`) | Follow the live OS appearance; paper stays paper | P0 for tokens, P1 for rendering | Computed contrast of body text, links, code, selection and table rules on each surface, including paper, meets [WCAG 2.2 AA](https://www.w3.org/TR/WCAG22/#contrast-minimum) in both themes; a screenshot in each |

## 3. `desktop/` layout, toolchain pins, root edits, local gates

### 3.1 Layout

```text
desktop/
├── AGENTS.md                 # desktop-only build and verification rules
├── Cargo.toml                # [workspace] members = crates/*, apps/desktop/src-tauri
├── Cargo.lock
├── rust-toolchain.toml
├── package.json              # private; "packageManager": pnpm; script "gate"
├── pnpm-workspace.yaml       # packages: apps/*, packages/*
├── pnpm-lock.yaml
├── crates/
│   ├── arca-core/
│   ├── arca-store/
│   └── arca-audio/
├── apps/
│   └── desktop/              # @arca/desktop: React + Vite
│       ├── src/              # UI, generated bindings.ts, design tokens as CSS variables
│       ├── e2e/              # WebdriverIO specs
│       └── src-tauri/        # crate arca-desktop
│           ├── tauri.conf.json
│           ├── tauri.e2e.conf.json   # test-only overlay, used with the `e2e` Cargo feature
│           ├── capabilities/         # release capabilities; e2e capability in a separate file
│           ├── Entitlements.plist  Info.plist
│           └── src/
├── packages/
│   └── markdown/             # @arca/markdown: ./core (parser, Arca AST, source maps, projections) and ./react (renderer)
├── tools/
│   └── markdown-golden/      # Swift command-line tool; dumps the baseline from the unmodified Swift parser
├── native/macos/             # Swift bridge package; created only if D5 picks it
└── fixtures/
    ├── markdown/             # named contract fixtures: input, expected semantics, recorded differences, Swift baseline
    └── harness/              # synthetic Harness v3 requests, responses and SSE streams
```

A TypeScript package is created only where there is a contract with its own tests. Markdown is the one such contract at the start ([markdown.md](./markdown.md#package-layout-and-api)): micromark and mdast with GFM, projected to an Arca-owned AST with source maps, with the React renderer as a separate entry point of the same package. The Tauri bridge stays in the app. UI strings do not get a package (§2.8).

### 3.2 Toolchain pins

| Tool | Pin | Where | Basis |
| --- | --- | --- | --- |
| Rust | 1.98.0 | `desktop/rust-toolchain.toml` | Installed on the planning Mac. Tauri 2.12.7 declares `rust-version` 1.90; `rusqlite` 0.43.0 declares 1.89. |
| `tauri` crate | 2.12.7 | `Cargo.lock` | Latest stable ([research.md](./research.md#tauri-v2)). |
| Tauri CLI | `@tauri-apps/cli` 2.12.6 as a devDependency | `desktop/apps/desktop/package.json` | Keeps the CLI in the lockfile. The globally installed `tauri-cli` on the planning Mac is 2.11.4 and is not used. |
| `@tauri-apps/api` | 2.12.5 | `pnpm-lock.yaml` | Latest on npm at the cutoff. |
| `tauri-specta` | `=2.0.0-rc.29` | `Cargo.toml` | Release candidate; exact pin (§2.3). |
| Node | 26.5.0 | `desktop/.node-version` | Installed on the planning Mac. T3 Code pins its own Node and pnpm for its own build; do not align the two ([t3.md](./t3.md#pr-82-differences-and-unverified-items)). |
| Markdown parser | micromark 4.0.3, mdast-util-from-markdown 2.1.0, micromark-extension-gfm 3.0.0, mdast-util-gfm 3.1.0 (all MIT) | `pnpm-lock.yaml` | The versions measured in [markdown.md](./markdown.md#candidates-evidence). No syntax highlighter in P1. |
| pnpm | 9.15.9 | `packageManager` in `desktop/package.json` | Installed on the planning Mac. The repo root keeps npm and `package-lock.json`. |
| Xcode | 26.5 | `desktop/AGENTS.md` | Needed for signing, the Markdown baseline tool and the Swift bridge, if chosen. |

### 3.3 Root edits in the first implementation PR

Four root files change. Every other root file stays as it is, including `tsconfig.json` (`desktop` is already in `exclude`, lines 39–43), `package.json` and `package-lock.json`. Source: [current-app.md](./current-app.md#adding-one-root-folder-without-changing-the-web-deployment). This PR makes none of the edits.

| File | Edit |
| --- | --- |
| `eslint.config.mjs:19–29` | Add `"desktop/**"` to `globalIgnores`. |
| `.vercelignore:1–31` | Add `/desktop`. |
| `.gitignore:1–39` | Add `/desktop/target/`. `node_modules/` and `dist/` rules already match by name (lines 1 and 5). |
| `AGENTS.md:3–47` | Add `desktop/` as a third product with its build commands; keep the "nothing here is Electron" rule. |

Whether Vercel rebuilds the web app on a commit that only touches `desktop/` is **Unverified** and is checked once in P0.

### 3.4 Local gates

This revision has no `.github/` directory, so it has no GitHub Actions workflow. Whether another service runs checks on the repo (for example Vercel) is **Unverified**. Gates are commands a person or an agent runs on the exact commit before pushing, with the output attached to the PR. The desktop commands are proposed; they exist once P0 lands.

```sh
# [P0] Web, unchanged (from the repo root)
npm ci && npm run typecheck && npm run lint && npm run build

# [P0] Desktop (from desktop/, so rustup reads desktop/rust-toolchain.toml)
cd desktop
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
pnpm install --frozen-lockfile
pnpm -r typecheck && pnpm -r lint && pnpm -r test
pnpm --filter @arca/desktop bindings                      # regenerate bindings.ts from the Rust signatures
git diff --exit-code -- apps/desktop/src/bindings.ts      # fails if the committed file was stale

# [P0] End to end: instrumented build, kept apart from the release artifacts
CARGO_TARGET_DIR=target/e2e pnpm --filter @arca/desktop tauri build --features e2e --config src-tauri/tauri.e2e.conf.json --bundles app
pnpm --filter @arca/desktop e2e                           # P0: launch only; P1 adds sign-in and attach; P2 adds send and approve

# [P0] Release bundle and its negative checks
pnpm --filter @arca/desktop tauri build --bundles app
pnpm --filter @arca/desktop check:release                 # exits non-zero on any finding and on any read or command error
pnpm --filter @arca/desktop check:release:leak-test       # passes only if check:release FAILS on a deliberately leaked input

# [P1] Markdown contract (from desktop/; reads apps/arca, changes nothing there)
swiftc -O ../apps/arca/ArcaVoice/Features/Shared/MarkdownParsing.swift tools/markdown-golden/main.swift -o target/markdown-golden
target/markdown-golden --dump fixtures/markdown/baseline   # regenerate the Swift baseline from the unmodified parser
git diff --exit-code -- fixtures/markdown/baseline         # the committed baseline is current
pnpm --filter @arca/markdown test                          # named contract fixtures, CommonMark and GFM subset, URL and HTML corpus

# [P0] Swift, unchanged (from apps/arca)
xcodebuild -project ARCA.xcodeproj -scheme MarkdownTests -destination 'platform=macOS' test CODE_SIGNING_ALLOWED=NO
xcodebuild -project ARCA.xcodeproj -scheme ARCA -destination "generic/platform=iOS" build CODE_SIGNING_ALLOWED=NO
```

The tag in brackets is the first phase in which a block exists; a phase gate runs every block tagged with that phase or a phase in its dependency chain, so P3a, which runs in parallel with P1 and P2, does not wait for their blocks. rustup picks the toolchain file closest to the current directory ([rustup](https://rust-lang.github.io/rustup/overrides.html)), which is why Cargo runs from `desktop/`. A phase is not done until its gate output is saved with the PR. Logs from input tests contain synthetic text only.

`check:release` is a script, not a `grep` one-liner, so that "nothing found" and "could not look" cannot be confused. It fails on any of these, and on any file or command it cannot read or run:

- The effective production dependency set (`cargo tree -p arca-desktop -e normal --locked` with release features) lists `tauri-plugin-wdio` or `tauri-plugin-wdio-webdriver`.
- The effective merged release configuration (`tauri.conf.json` plus platform overlays, without the e2e overlay) has `withGlobalTauri` on, or any capability file it resolves grants a `wdio:` permission.
- The built binary inside the release bundle (from P3a: the signed, notarized bundle) contains a WDIO plugin identifier.
- A smoke test of that uninstrumented binary finds a WebDriver listener after launch, or a WebdriverIO session can connect to it.

`check:release:leak-test` runs the same script on a copy of the release inputs with one test-only permission added, then with the `e2e` feature on, and requires a failure each time. The instrumented build uses its own target directory and bundle identifier suffix, so it cannot be signed or shipped as the release.

## 4. Phases and gates

A phase starts when its dependencies have passed their gates. The only calendar dates in this plan are the ones PR #82 set.

The suggested order was kept, with these changes that the evidence forced:

1. **P1 cannot be a thin client of server routes.** No Next.js route returns a meeting list or a chat thread ([route table](./current-app.md#root-nextjs-route-call-sites)). Sessions sync through `sessions/` in the user's GitHub repo; chats sync only where a local connection flag permits the legacy relay (`apps/arca/ArcaVoice/App/RelaySync.swift:92–98,222,306–329`). P1 therefore attaches read-only to an existing repo and shows meetings. Real chat history arrives in P2 (new chats) and P4 (import).
2. **P2 builds against a written contract and synthetic fixtures.** No Harness server or client code is on main, and the `prototype client branch` branch is not on origin. Live isolation and fault checks belong to the Harness host, not to the desktop.
3. **P3 is split.** Local recording needs only P0 and proves that nothing leaves the device. Cloud transcription and summary need the account and grant work from P1.
4. **Shipping Swift code changes only in P4, in one signed Swift Mac build with three additions:** the export command, an importer for the reverse export, and the writer-handoff state. Minsung must accept all three (D12). They land after the 12/2–12/15 work in PR #82, and that build is released and kept before any writer handoff.

| Capability from the porting map | Phase | Behaviour gate |
| --- | --- | --- |
| Hashline edits (`V/Intelligence/Hashline.swift`; rule in `AGENTS.md:23–27`) | P2 | One stale tag refuses the whole edit and leaves the document byte-identical. Cases are taken from `HashlineTests.swift`. |
| Chat routing, answer or task (`V/Intelligence/ChatRouter.swift:10–29`) | P2 | Same decision as the Swift router for each synthetic transport fixture. The model and effort router of PR #82 is Harness-side; the desktop only shows its receipt. |
| Task and plan rules, proposals, approvals (`F/Tasks/TaskEngine.swift`, `F/Ops`) | P2 rules, P4 persistence | An approved plan runs once; a denied or expired one runs nothing. |
| Connectors (`F/Connectors`) | P4: Composio account link with one toolkit that the owner names at P0, and Obsidian import | Setup, consent, first import and revocation end to end; after revocation the next call is refused and no cached data is shown as live. |
| Context (`F/Context`, EventKit adapter) | P4 | Calendar permission denied gives an empty context, not an error loop. |

### P0: Scaffold and composer harness

| | |
| --- | --- |
| Goal | A `desktop/` app that opens one window on the planning Mac, and a proof of how Korean input behaves in the packaged WebView. |
| Scope | Cargo and pnpm workspaces, the four crates as stubs, one typed command, one typed channel, the bindings step, design tokens as CSS variables (D6, D7), a composer page that logs key and composition events, the four root edits, `desktop/AGENTS.md`, the `gate` script, the `e2e` feature and overlay. |
| Deliverables | The first implementation PR. An event log from the composer page (synthetic text). A measurement script in `desktop/` that reuses the method in [research.md](./research.md#measurements). |
| Exit gate | (1) The §3.4 blocks marked P0 pass: web (unchanged), Rust, UI, bindings, the instrumented launch test, the release checks, and the unmodified Swift `MarkdownTests` scheme. `tsc --listFiles` at the root shows no `desktop/` path. (2) The bindings step rewrites `bindings.ts` and the diff is empty; a deliberate signature change makes it fail. If tauri-specta cannot be used, the §2.3 contract tests are the gate instead, with the same deliberate-failure check. (3) One WebdriverIO test launches the instrumented build on macOS and reads the window. The release checks pass on the uninstrumented bundle, and the deliberate leak test fails as required (§3.4). (4) The [manual Korean input checklist](./research.md#manual-korean-input-release-checklist) is run on the packaged app on macOS 26.2. The result is a full pass, or the degraded mode in §5 with the owner's written approval. (5) Empty-profile idle footprint, bundle size, cold start and warm start are recorded (§5). (6) A commit that only touches `desktop/` is checked against the Vercel project. |
| Dependencies | D1, D6, D7, D11. None on the Harness dogfood. No signing credentials: the bundle is ad-hoc signed and stays on the build Mac. |
| Risks | tauri-specta RC does not build with Tauri 2.12.7. The embedded WebDriver plugin does not work as documented. |

### P1: Read-only shell and Markdown contract

| | |
| --- | --- |
| Goal | A person can sign in, attach their existing sync repo and read their meetings in the new app. Nothing is written to shared data. |
| Sign-in | No server change. The app mints its own device token (`POST /api/arca/device`), opens the system browser at the existing `flow=device` Google sign-in with that token, and polls `GET /api/arca/me` with the `x-arca-device` header until it answers `linked: true` (`app/api/arca/me/route.ts:16–33`). The server claims the device in the callback (`app/api/arca/auth/google/callback/route.ts:88–90`). The app shows the account that `/api/arca/me` returns, never text from a redirect. The UI has "check again", "cancel", and an expiry after which polling stops and the user restarts. |
| Cloud grant | Settings has an explicit "use Arca Cloud" action that calls `POST /api/arca/cloud/enroll` and stores the grant in the OS secret store. Nothing enrols on start-up. |
| GitHub attach | A separate read-only flow: GitHub App device authorization (public client ID, `apps/arca/project.yml:178–180`); the user picks an existing private repo; a confirm screen shows the GitHub login and the repo. Before any content read the app probes the token, the account and the repo's privacy and revision; these probes are metadata reads. After every await, and before it shows or caches data, it checks the account, token and connection generation again, as the Swift sync does (`apps/arca/ArcaVoice/App/RelaySync.swift:219–229`). Apart from the named device-authorization endpoints, every GitHub request is `GET` or `HEAD`: no repo creation (`V/Store/GitHubSyncClient.swift:126–131`), no connection-test marker (`:181–190`). Content reads cover `sessions/` only. The app never requests `chats/` or `tasks.json` and never infers legacy rights from what the repo contains: that right is a flag on the Swift app's local connection (`F/Sync/SyncCenter.swift:392`). |
| Screens | Account and profile, Now card, people (`GET /api/brain/people`), meeting list and transcript, Markdown renderer, chat thread view on fixtures. Empty state: "no synced meetings in this repo". Offline state: last cached list, marked offline, no retry loop. |
| Markdown | Design and evidence: [markdown.md](./markdown.md). The Swift rules are in `F/Shared/MarkdownParsing.swift` (777 lines) with 48 test functions in `apps/arca/MarkdownTests/MarkdownParsingTests.swift`, including the table, Setext, checklist and nested-list cases from PR #79 and PR #80. No Swift file changes, and the Swift tests keep running unchanged. Parity is **not** an identical block tree. Three parser configurations (micromark/mdast, remark and markdown-rs; the first two share a parser family) each agree with Swift on block shape in 156 of 184 XCTest (method, source) cases. Over all six candidates and 192 cases (184 XCTest and 8 adversarial), 32 cases differ for at least one candidate: 30 XCTest and 2 adversarial, from 31 distinct source strings. Each case carries a label: 25 intended Swift behaviour, 4 candidate difference, 3 Swift bug. The labels count cases, not distinct defects ([spike](./markdown.md#spike-results), [index](./evidence/markdown/spike-summary.md)). Parity is judged by **named contract fixtures**: intended Arca behaviour kept (Korean bold repair, literal math, legacy bold headings, adjacent tables, list boundaries); each accepted difference from Swift recorded with its reason; CRLF treated as LF for syntax while original byte offsets are kept, without reproducing the Swift CRLF bugs; and required inline, security and selection outputs ([compatibility layer](./markdown.md#compatibility-layer)). P1 renders inert, read-only content: no streaming optimisation, no saved highlights, no syntax highlighting. |
| Exit gate | (1) On a Mac with the Swift app installed and signed in: fresh sign-in, cancel, expiry and "check again" each behave as specified, and the Swift app stays linked. (2) Attach reads a private fixture repo. For a wrong account, a public repo and a revoked token, the app makes zero content reads (metadata and auth probes are allowed) and says why. (3) A GitHub test double fails the run on any request that is not `GET` or `HEAD`, on any host or path, except the named device-authorization endpoints. (4) A response that arrives after an account switch is discarded: nothing from the old account is shown or cached in the new profile. (5) The packaged baseline for the loaded thread is recorded on the named device (§5), and D9 fixes the streaming metric and its threshold from it before P2 sign-off. (6) Before enrolment the client sends nothing to `cloud/messages` or `transcribe`. |
| Markdown gate | From [markdown.md](./markdown.md#test-gates-by-phase), rows "P1 — read-only" and "P1 — safety and UI". (7) The unmodified `MarkdownTests` macOS scheme passes and the regenerated Swift baseline has an empty diff. (8) `@arca/markdown` passes every named contract fixture on block structure, inline runs, link labels, table cell text, copied code, compact and search text, and source spans; the base profile passes the pinned CommonMark and GFM subset. Every difference from the Swift baseline is listed with a reason; a raw block-shape match alone is not a pass. (9) Security, on the packaged app ([security](./markdown.md#security)). Every check fails closed: a check that cannot read its input fails. (a) The effective CSP is read from the packaged app and asserted per directive: bundled scripts only, no `unsafe-eval`; `img-src`, `connect-src`, `frame-src`, `object-src` and `base-uri` limited to the local asset and IPC origins the app needs. (b) The effective capabilities of the rendering window are asserted; a generic opener call and a clipboard read from that window are denied. (c) An observer sits behind the real Rust URL validator, not in its place. Rendering the hostile corpus causes zero privileged invokes, zero untrusted requests, zero opens and zero navigations or new windows, including by modifier-click, middle-click and context menu; raw HTML is shown as text and never becomes DOM. (d) Rendering leaves the clipboard unchanged; one explicit Copy writes exactly one payload, the expected one. The test observes the app's own clipboard command and needs no system clipboard contents. (e) Positive controls: an approved external link reaches the opener exactly once, and a deliberately forbidden test configuration (a widened CSP, an added capability) is detected by a and b. (10) Selecting and copying mixed Hangul, links and code returns the exact rendered text; code Copy writes the code payload only. |
| Dependencies | P0. D1. The GitHub App client ID as build configuration. |
| Risks | Accounts that never paired a repo see an empty library until P4. The `flow=device` page is a web onboarding page, so the user returns to the app by hand. |
| Later option | Native deep-link sign-in. It needs a new flow value in `app/api/arca/auth/google/route.ts:47` and a scheme mapping in `app/api/arca/auth/google/callback/route.ts:30`, shipped as its own web PR with its own deploy and rollback, and a test with both apps installed. The owner schedules it; no phase depends on it. |

### P2: Chat send, Harness v3 client, tasks and workflow UI

| | |
| --- | --- |
| Goal | Chat from the desktop, and start, watch, stop and approve a coding run that is also visible on iOS and Telegram. |
| Scope | Plain chat through `POST /api/arca/cloud/messages` with the P1 grant: renewal, 401 and 429 handling. Chat routing and hashline (table above). Rust client for the six run and approval routes (`docs/architecture/v3/ARCHITECTURE.md:29`), SSE with `Last-Event-ID` resume, snapshot on a pruned cursor, run state per [t3.md](./t3.md#rust-state-and-key-sketch). Composer send with the IME contract. Approval cards, read-only stage graph, diff view ([t3.md](./t3.md#ui-patterns-to-port)). Streaming Markdown ([markdown.md](./markdown.md#streaming-and-performance)) and the highlight and selection client ([markdown.md](./markdown.md#highlights-and-selection)). |
| Chat durability | Plain chats are stored in the app database on this device only. They are not synced and not backed up until P4, and the UI says so. Run threads are durable in Harness v3 and T3. |
| Exit gate, desktop-owned | (1) Contract tests pass against hand-written, synthetic fixtures under `desktop/fixtures/harness/`: retry with the same key, resume with current and pruned cursors, stop, double approval, expiry. No fixture is captured from the dogfood: no real headers, credentials, messages, diffs or transcripts. (2) Plain chat: one success; 401 leads to the enrol prompt and keeps the draft; 429 shows the quota state and sends nothing twice. (3) Hashline and routing gates from the table. (4) The built web assets contain no Harness or T3 address or token. (5) The Korean checklist passes on the real composer on macOS 26 and on the floor from D4; the floor run needs a machine on that OS. |
| Markdown gate | From [markdown.md](./markdown.md#test-gates-by-phase), rows "P2 — streaming" and "P2 — annotations"; all cases here are synthetic. (6) Streaming snapshots at several chunk boundaries, including one-character chunks, for tables, Setext headings, fences, nested lists, references and the Korean delimiter cases: the final streamed result equals a fresh parse of the saved source, completed blocks keep their DOM identity and the scroll anchor, and no generated token leaks. (7) Responsiveness: with one-character chunks and with representative chunks streamed into the long fixture inside the populated thread, the D9 metric stays within its threshold, the number of outstanding parse jobs stays bounded, and the final flush is correct. If it does not pass, superseded parse work is coalesced or dropped, or moved or limited; otherwise the owner accepts a measured exception in writing. (8) Selection: a DOM selection maps to a span of UTF-8 bytes in the canonical rendered plain text of one committed message revision, and back, with the exact quote and grapheme boundaries (`docs/architecture/v3/RELATIONSHIP-OS.md:103–122`). One fixture contains the same quote twice across mixed DOM runs, with a known expected byte range for the second occurrence; mapping to the first one fails. Mappings and caches are bound to profile, collection, thread, message, revision and projection version. Markdown source spans and canonical spans are different types with no implicit conversion. (9) Receipts (`docs/architecture/v3/RELATIONSHIP-OS.md:169–184`): a mark is durable only after a confirmed response that matches the stable `commandId`, the action and the collection; a lost reply followed by a retry gives one mark; the same `commandId` with a changed body is the 409 case; a stale revision asks the user to reselect and is never resent blindly; after reconnect, a retraction or a loss of permission clears the existing marks and quotes; a late response for an old revision or an old account, arriving after a switch, is ignored. (10) No annotation is committed while a message streams, for an unverified projection, for decorative text or across messages. |
| Exit gate, host-owned | Run by the Harness host owner on the live services, with the result attached: every row of the [pilot acceptance table](./t3.md#pilot-acceptance-evidence), including distinct macOS users or hosts per runner and a non-desktop client that keeps its stream when the desktop quits. The desktop then adds one live check: a run started on the desktop is reopened on iOS and Telegram with the same run ID, and a guessed run ID of the other user is refused. |
| Dependencies | P1. The Harness v3 API after the 12/1 dogfood; Minsung states the contract version and supplies a fixture of the canonical plain-text projection (D13). Saving highlights stays off until the desktop and Harness v3 produce the same canonical text. |
| Risks | The API changes during 12/2–12/15. The Harness is reachable only over the tailnet (`docs/architecture/v3/ARCHITECTURE.md:90–92`). Gesture and relationship routes (`docs/architecture/v3/README.md:55–60`) come with P4. |

### P3: macOS recording, transcription, meeting notes

Two parts with separate gates. P3a can start after P0, in parallel with P1 and P2. P3b needs P1.

| | |
| --- | --- |
| Goal | P3a: record a meeting with microphone and system audio and play it back, with no network use. P3b: transcribe and summarise it when the user asks. |
| P3a scope | Recording state machine and crash recovery in `arca-audio` (contract from `V/Capture/AudioCaptureEngine.swift:5–21` and `V/Capture/RecordingParts.swift:1–30`); `cpal` mic; Core Audio process tap; one Me or Other label per utterance, never both (`REVIEW.md:10`); permission onboarding; playback with seek. A spike report on the tap binding (`cidre` or `objc2-core-audio`). |
| P3b scope | The on-device Speech path chosen in D5. Cloud transcription and cloud summary as two separate explicit actions that state what leaves the device, allowed only after enrolment and consent (§2.5); clips prepared on the device below the server's size limit (`app/api/arca/transcribe/route.ts:61–65`); a pending state that survives restart. |
| P3a exit gate | (1) Rust tests replay PCM fixtures through the state machine: start, pause, device change, crash mid-write, recovery. (2) Record, stop, recover and play back all work with the network turned off, and a transport double fails the test on any outbound request. (3) The build is Developer ID signed, notarized and stapled: `codesign --verify --deep --strict`, `spctl -a -t exec -vv` and `xcrun stapler validate` all pass on a second Mac, and `check:release` passes on this signed bundle. (4) On that build: fresh prompts for microphone and system audio show the right text; denial and later grant both work; the secret store works. (5) Manual matrix: default input change, headphones in and out, sleep and wake, 60 minutes continuous, system audio from a meeting app. (6) No audio sample crosses IPC: the channel payload type has no byte buffer. (7) Footprint while recording is recorded. |
| P3b exit gate | (1) Without enrolment and consent the client starts no cloud upload (a transport double fails the test on one), and the recording is kept. This is client policy; the server would accept a device token. (2) If D5 includes on-device Speech: a synthetic audio file gives a transcript with the network off and no grant, on macOS 26 and on the D4 floor. A permission prompt alone does not pass this item. (3) After opt-in, cloud transcription succeeds on a synthetic file; the same file is transcribed in the Swift app and differences are listed. (4) Cloud summary is its own opt-in action with its own success test; a transcript does not pass it. (5) 401 leads to the enrol prompt; 429 or quota leaves the job pending and retries later without a duplicate upload; an oversized clip is split, not dropped. |
| Dependencies | P3a: P0, D4, D8, a Developer ID certificate and notary credentials. P3b: P1, D5. |
| Risks | The tap needs main-thread and aggregate-device handling that the Swift code already solved; port its behaviour, not only its calls. Hardened runtime blocks an unsigned helper. Mic and loopback clocks drift. P3 is the largest unknown in the plan. |

### P4: Device data, sync, import, brain replica, connectors

| | |
| --- | --- |
| Goal | The new app holds everything the user had in the Swift Mac app, becomes the one desktop relay writer, and reads the brain through a replica. |
| Scope | App database schema and migrations; the Rust importer; relay write path with the Swift privacy checks (`F/Sync/SyncCenter.swift:144–173`), audio transfer kept separate from routine sync (`F/Sync/SyncCenter.swift:472–610`); a reverse export from the new app in the same manifest format; brain replica reader, brain and people screens, gesture and relationship routes from PR #82; connectors, context and plan persistence (table above). |
| Swift build (D12) | One signed Swift Mac release, shipped and kept before any writer handoff, with: the **export command** that writes the manifest (§2.2); a **reverse importer** that loads the new app's reverse export idempotently; the persisted **writer-handoff state** that stops its relay writes. A separately tested Swift restore utility may replace the importer. The earlier Swift release without these cannot serve as the rollback target. |
| Import gate | (1) Fixtures are deliberately non-default: a non-default account, a session with a pending quality pass, participants, several audio assets, proposals, chat projects. (2) After import every *preserve* and *import* field and relationship is equal to the source; every audio file matches by SHA-256; *archive* and *exclude* items are listed with reasons. (3) A second import changes nothing. (4) The owner and Minsung each import their own store on their own Mac and check it; no data leaves the machine for this test. |
| Handoff gate | (5) Before the handoff the new app makes no relay write (the P1 double still holds). (6) The handoff runs as written in §2.2 and its log shows: old writer stopped, last sync finished, relay revision recorded, backup made, import done, later changes reconciled, writes enabled. (7) Ownership is mutually exclusive, not detected after the fact: at every step exactly one app is allowed to write, and a test double counts relay writes per app. The test kills and restarts each app at each step of the handoff and of the hand-back; neither app writes while it is not the owner, including on its first sync after restart. (8) A round trip with a current iOS build: no duplicate sessions, no lost edits, conflicts resolved as the Swift app resolves them. |
| Rollback rehearsal | (9) On a fixture account, with the D12 Swift build installed, after the handoff: create new audio, notes, chats and offline edits in the new app. Run the reverse export and hand the writer back in the §2.2 order: quiesce the new app, import into the Swift app, verify every new item by field and checksum, reconcile, and only then let the Swift app resume relay sync. Import the same reverse export again: nothing changes. No real account is handed off before this passes; until then real accounts use the new app as a read-only pilot (import, no relay writes). |
| Brain replica gate | (10) FTS5 trigram and `vec0` checks from §2.7 pass in the shipped SQLite build. (11) Personal replica tests: restart from a saved cursor, snapshot on a pruned cursor, an offline edit that conflicts on reconnect. (12) Team and restricted data: every read goes to the host and is authorized there; a request for another collection is denied; with the network off or access revoked the app shows nothing from that collection, and the app data directory holds no row or file from it. (13) Offline team data is not part of P0–P6. It needs its own later gate on real devices with PR #82's rules: a read lease of at most 24 hours, cache and key purge on reconnect, and no raw text, recordings or restricted documents offline (`docs/architecture/v3/MEMORY-ENGINE.md:22`). (14) Living Dossier read p95 is below the 50 ms target in `docs/architecture/v3/MEMORY-ENGINE.md:5` on the agreed fixture, or the owner and Minsung change the target in writing. |
| Markdown gate | (15) Live highlight integration through Harness v3, from [markdown.md](./markdown.md#test-gates-by-phase), row "P4 — live integration": stored annotations are fetched and drawn at their verified ranges after reopen and reconnect; ordered updates apply in order; the revision and the exact quote are checked; an unauthorized or failed save shows no durable mark; a mark becomes durable only after the receipt. One representative P2 case is replayed against the live service: the duplicate-quote selection with a lost reply and a retry, ending in one mark at the expected range. |
| Dependencies | P1, P2 for chats. D2, D3 and D12. PR #82 brain migration stages 0–1 (`docs/architecture/v3/MEMORY-ENGINE.md:341–342`); the brain write cutover (stage 3, line 344) is a separate event with its own gate and is not combined with the relay handoff. The 12/2–12/15 Swift work is finished. |
| Risks | Fields lost while counts match. Two desktop apps pushing `tasks.json`. Local-only data created after the handoff. The installed SwiftData store path is **Unverified** ([current-app.md](./current-app.md#drift-limits-and-known-gaps)); the export route avoids reading it. |

### P5: Windows

| | |
| --- | --- |
| Goal | The same app on Windows 11 with recording. |
| Scope | WASAPI loopback and mic; Credential Manager; WebView2 bootstrapper; NSIS installer; Authenticode; cloud transcription first, local speech per D5; the [cross-WebView checks](./research.md#cross-webview-visual-checks). |
| Exit gate | (1) Install on a clean Windows 11 machine, with and without WebView2 present. (2) The Korean checklist in WebView2 with the Microsoft Korean IME: full pass, or the approved degraded mode. (3) The P3a matrix, adapted: endpoint change, unplug, sleep and resume, network off. (4) Signed installer verified on a second machine. (5) Rust tests pass on `x86_64-pc-windows-msvc`. (6) Footprint and bundle size recorded. |
| Dependencies | P3 for the audio contract, P4 for data. A Windows test machine and a code-signing certificate; neither is available on the planning Mac. |
| Risks | No Windows measurement of any kind exists yet ([research.md](./research.md#open-questions)). No Apple Speech. Candidate-window placement bugs in WebView2 ([research.md](./research.md#what-the-engine-gives-us-and-what-it-does-not)). |

### P6: Cutover and retirement of the Swift macOS target

| | |
| --- | --- |
| Goal | The Tauri app is the Mac app. The Swift macOS target stops shipping. |
| Scope | A parity checklist written at P0 from the [porting map](./current-app.md#porting-map): one line per in-scope row with the phase that built it, and one line per deferred item from §1. Release with updater under the bundle identifier chosen at P0 (no identifier change here). Final handoff for remaining accounts. Removal of macOS from the `ARCA` target and of `ARCA-Beta` and `ARCA-Test` in `apps/arca/project.yml`; `AGENTS.md` update. iOS keeps `ArcaVoiceKit` unchanged. |
| Exit gate | (1) Every in-scope checklist line points to a passed phase gate; sign-off covers the deferred lines only as "accepted as missing". The owner and Minsung sign after one week of daily use by both. (2) Update from version N to N+1 through the updater on the signed channel, and a manual return to N with data intact. (3) The P4 rollback rehearsal is repeated on the release candidate against the D12 Swift build. Only after it passes is that Swift Mac build withdrawn. (4) Performance ceilings from D9 are met on the release build. (5) VoiceOver pass on chat, library and recording. (6) Licence notices for bundled Rust and npm dependencies are generated and shipped. (7) iOS and watchOS build and sync as before. |
| Dependencies | P2, P3, P4. P5 is not required. |
| Risks | Deferred features turn out to be in daily use. Users must grant every permission again. |

### P7 (optional): iOS uses the Rust core through UniFFI

Not planned in detail. [UniFFI](https://github.com/mozilla/uniffi-rs) generates Swift bindings for a Rust library (version 0.33.0, MPL-2.0). The first candidates are the parts that must not differ between devices: sync merge rules, wire codecs, replica logic. Decide after P4, when `arca-core` and `arca-store` are stable. Costs to check first: `sqlite-vec` static linking on iOS (flagged in `docs/architecture/v3/MEMORY-ENGINE.md:11`), app size, and two build systems for the iOS app.

## 5. Testing strategy

| Layer | Tool | What it proves | Runs in |
| --- | --- | --- | --- |
| Rust unit and integration | `cargo test` with in-memory SQLite, HTTP and GitHub test doubles, PCM fixtures, synthetic Harness SSE | Core rules without a device or network: recording state machine, merge rules, importer equality, hashline, run state, resume cursors | Every gate |
| Markdown contract | `@arca/markdown` tests on the named fixtures in `desktop/fixtures/markdown/`; the Swift baseline dumped by `tools/markdown-golden` from the unmodified parser; export manifests written by the Swift export | The desktop meets the written contract, and every difference from Swift is recorded | Contract and baseline from P1; manifests from P4. The unmodified `MarkdownTests` macOS scheme (`apps/arca/project.yml:56–69`) from P0 |
| UI unit | Vitest with [`@tauri-apps/api/mocks`](https://v2.tauri.app/develop/tests/mocking/) | Components and the composer guard against mocked IPC | Every gate |
| Bindings | Named generation step, then `git diff --exit-code` | Rust and TypeScript types match | Every gate |
| End to end | WebdriverIO with [`@wdio/tauri-service`](https://v2.tauri.app/develop/tests/webdriver/) 1.5.1 on the instrumented build | P0: the packaged app launches. P1: sign-in against a test double, attach, open a meeting. P2: send, approve | From the phase that builds the flow |
| Manual | Korean IME checklist; recording matrix; permission prompts; screenshots of the real build | What automation cannot reach | Phase exit |

**Markdown baseline tool.** The Swift parser file imports only Foundation. Compiled alone with `swiftc` (Swift 6.3.2) together with a small `@main` driver, it built in 3.2 s on the planning Mac and returned a block tree for a heading, a task list and a table. The tool that dumps the baseline is not written. The package design, the candidate measurements and the gate list are in [markdown.md](./markdown.md); they were measured in Node, not in a WebView.

**WebDriver on macOS.** The Tauri documentation (last updated 2026-11-25) says the WebdriverIO service works on Windows, Linux and macOS. On macOS it does so through an embedded WebDriver server inside the app (`tauri-plugin-wdio-webdriver`), because macOS has no WKWebView driver; driving `tauri-driver` directly still supports only Windows and Linux. The alternative for macOS is a paid CrabNebula driver. The plan uses the embedded server. Conditions:

- The service needs `tauri-plugin-wdio`, a `wdio:default` permission and `withGlobalTauri: true` ([plugin setup](https://webdriver.io/docs/desktop-testing/tauri/plugin-setup)). These exist only in the instrumented build (`e2e` Cargo feature, `tauri.e2e.conf.json`, a separate capability file). The release bundle is built separately, and `check:release` proves their absence (§3.4).
- **Unverified:** this was read from the documentation and not run. P0 exit gate item 3 is the check, including how the embedded server's listener is detected.
- WebDriver sends synthetic keys. It does not go through the OS input method, so it cannot replace the manual Korean checklist.

**Korean IME.** The checklist is in [research.md](./research.md#manual-korean-input-release-checklist) and the composer rules in [research.md](./research.md#arca-composer-contract). It runs at P0 (harness), P2 (real composer, also on the D4 floor) and P5 (WebView2), and again whenever the minimum macOS or the WebView2 channel changes. Each run saves the event log with OS and WebView versions. There are two accepted outcomes:

- **Full pass:** every checklist item passes with Enter-to-send on.
- **Degraded mode, per runtime, with the owner's written approval:** sending is by button only. No key or shortcut submits, during or after composition. Clicking Send during composition first commits the syllable in progress and then sends the complete text once. The degraded checklist is the same list with the Enter items replaced by: Enter and Shift+Enter never send; click during composition keeps the final syllable; exactly one message is sent. The approval and the runtime version are recorded in the PR.

**Performance.** No Tauri-based Arca desktop build exists yet. The table gives the measured reference points and the proposed ceilings. Ceilings are provisional proposals for decision D9, not results. Target machine for all rows: the planning Mac (Apple M1 Max, 64 GB, macOS 26.2), release build, arm64.

| Metric | Method | Measured reference points | Proposed ceiling |
| --- | --- | --- | --- |
| Idle memory, empty profile | Sum of `phys_footprint` over the host and its WebKit helpers 60 s after launch; signed out, main window open ([research.md](./research.md#minimal-release-builds-test-apps-only)) | Minimal Tauri app 64.05 MiB; Slack 538.23 MiB; Notion 911.33 MiB. Swift app: **Unverified** | 200 MiB. That is 3.12 times the minimal sample and 37.2% of the Slack sample |
| Memory, loaded thread | Same sum, 60 s after opening a 500-message synthetic thread | None | Reported separately from idle. Set at the P1 gate |
| Memory while recording | Same sum, 10 minutes into a mic + system audio recording | None | Set at the P3a gate |
| `.app` size | `du -sk`, no bundled model, no sidecar | Minimal Tauri app 9.76 MiB; `ARCA.app` 41.92 MiB; Hark 51.92 MiB (universal) | 60 MiB |
| Cold start | First launch after a reboot, from process start to the first frame in which the composer accepts input (timestamp logged by the app). One sample per reboot, five reboots, report each | None. **Unverified** for every app, including the Swift app | Not proposed. P0 records it; D9 sets it |
| Warm start | Quit and relaunch without reboot, same end point, median of 10 | None | Not proposed. P0 records it; D9 sets it |
| Streaming responsiveness | Packaged app on the target machine: a response streams into the long fixture inside the 500-message thread, with one-character and with representative chunks. Candidate metrics: p95 input-to-paint, scroll-anchor displacement while browsing history, outstanding parse jobs | None. The Node parse timings in [markdown.md](./markdown.md#measurements) are a reason to test, not a WebView budget | P1 records the baseline; D9 fixes both thresholds (p95 input-to-paint and allowed scroll-anchor displacement) before P2 sign-off; P2 must pass both |

Proposed rule (D9): a phase may not raise a recorded number by more than 10% without a written reason in its PR. UI changes also need screenshots of the real build (`REVIEW.md:8`), and every "passed" needs the command and its output (`REVIEW.md:6`).

## 6. Risks and mitigations

| Risk | Evidence | Mitigation | Checked at |
| --- | --- | --- | --- |
| WKWebView and WebView2 render and behave differently | [research.md](./research.md#cross-webview-visual-checks) | Opaque fallbacks for blur; bundled fonts; fixture screenshots on both engines; no dependence on one engine's scrollbar | P0, P5 |
| Korean IME: Enter sends during composition, dropped keys | WebKit reverted its key-order fix; open Tauri and WRY reports ([research.md](./research.md#korean-ime)) | The composer contract; manual checklist on the packaged app; the owner-approved degraded mode in §5 | P0, P2, P5 |
| Permissions do not carry over; system-audio consent differs from microphone consent | New bundle, new signature ([current-app.md](./current-app.md#platform-integrations-and-permissions)) | Plan for fresh prompts; one bundle identifier from P0 to cutover (D1); test on a clean user account | P3a |
| Notarization or hardened runtime blocks audio, the Swift bridge or a helper | Not yet tried for this app | Signing, notarization and stapling are a P3a gate with stated prerequisites, not a release-week task; every helper binary signed | P3a |
| Data loss or duplicates in migration | The relay format lacks fields the store has (§2.2) | Full export manifest; field, relationship and checksum equality on non-default fixtures; repeat import; originals kept | P4 |
| Two desktop writers during the transition; no way back | The Swift Mac app syncs on a timer (`apps/arca/ArcaVoice/App/RelaySync.swift:31–42`); today's Swift release cannot read a reverse export | Read-only until the handoff; mutually exclusive ownership tested across crashes and restarts; the D12 Swift build exists before any handoff; rollback rehearsal before any real account moves | P1, P4, P6 |
| Sign-in or attach touches the wrong account | Browser session and redirect text are not proof of identity (`app/api/arca/me/route.ts:16–33`) | Identity comes from `/api/arca/me` with the device token; attach confirms login and repo and rechecks before each read | P1 |
| Audio leaves the device without a clear user action | The transcribe route accepts a device token alone (`app/api/arca/transcribe/route.ts:46–52`), so the server does not enforce consent | P3a proves local recording with the network off; the client refuses cloud upload before enrolment and consent, and a test proves it | P3 |
| Runner isolation is assumed, not tested | Per-user accounts are a PR #82 rule (`docs/architecture/v3/ARCHITECTURE.md:21,45`) | Host-owned live checks in P2; the desktop never hosts a runner | P2 |
| T3 upstream changes | Pinned at `8bbdd336`; the wire framing comes from the Effect version in T3's lockfile ([t3.md](./t3.md#transport-and-authorization)) | Only Harness v3 talks to T3; the desktop depends on the Harness API; upgrade as its own PR | P2 |
| Copyleft and commercial licences in reference code | Cap and Spacedrive 0.4.3 are AGPL-3.0; Screenpipe is commercial source-available ([reference-apps.md](./reference-apps.md#what-to-avoid)) | Read for ideas only. Code may be taken from MIT or Apache sources (Anarlog community code, T3 Code) with notices kept. Record commit and licence for anything copied. UniFFI is MPL-2.0, a file-level copyleft licence; get a licence check before P7 | Every PR |
| Apple-only APIs have no Windows match | `SpeechAnalyzer`, process taps, EventKit, Accessibility roster | Traits per capability; cloud transcription on Windows; no promise of parity for the roster | P5 |
| Team bandwidth: two people, and the 12/1 and 12/2–12/15 work comes first | `docs/architecture/v3/README.md:92–97` | P0–P3 change no shipping Swift file; phases are gated, not dated; P5 and P7 can wait | Each gate |
| Two owners of one brain collection; team data served from a stale cache | One writer per collection and a 24-hour limit on offline team reads are PR #82 rules (`docs/architecture/v3/MEMORY-ENGINE.md:19–22`) | Personal replicas only; team and restricted data online only through P6 with no cache; offline team data needs its own real-device gate | P4 |
| Markdown rendering drifts from what users rely on, or renders hostile content | 28 of 184 XCTest cases differ in block shape between Swift and the chosen parser configuration; stock parsers keep raw HTML nodes and unsafe link targets ([markdown.md](./markdown.md#what-changes-the-decision)) | Named contract fixtures with recorded differences; HTML as text; URL allowlist checked twice with an observer behind the real validator; navigation blocked natively; effective CSP and window capabilities asserted fail-closed, with positive controls | P1, P2 |
| tauri-specta is a release candidate | crates.io | Exact pin; generation step plus diff; contract-test fallback | P0 |
| Harness v3 not reachable from the desktop | Tailnet HTTPS in the MVP (`docs/architecture/v3/ARCHITECTURE.md:90–92`) | Clear connection state in the UI; no fallback to a direct T3 or Codex call | P2 |

## 7. Decisions needed

The owner and Minsung decide. Each row has a recommendation; none is decided here.

| # | Decision | Options | Recommendation | Needed by |
| --- | --- | --- | --- | --- |
| D1 | Production bundle identifier, URL scheme and data directory of the new app | (a) A new identifier, a reserved scheme and an own data directory, fixed at P0 and kept through cutover. (b) Reuse `com.thezone.arca.voice` and `arca://`, replacing the Swift app in place. | (a). The Beta and Test editions already use separate identifiers and schemes (`apps/arca/project.yml:242,249,292,298`). Choosing it once means permissions, Keychain items, data and updates are tested under the identity that ships. P1 sign-in does not use the scheme. | P0 |
| D2 | Who deploys and maintains each user's Harness v3 and brain write service, and in which language they are written | Location is not an option: they are separate per-user services through P6 (§2.1). Open: (a) Minsung's dogfood stack stays; (b) a later Rust port, built as a second binary in `desktop/`. | Keep (a) through P6. Consider (b) only with a measured reason. Name one owner for install, upgrade and the host-owned checks in P2. | P2 |
| D3 | The brain schema and its authoritative writer | (a) One implementation, in the brain write service; the desktop adds a personal replica reader in `arca-store`. (b) A second full implementation in the desktop. | (a). Until P4 the desktop reads through Harness v3 and `/api/brain`. Minsung states what the 12/1 dogfood uses; that is **Unverified** from main. Team and restricted collections stay online only through P6 (§2.2). | P4 |
| D4 | macOS floor for the desktop app | (a) 15.0, as today (`apps/arca/project.yml:5`). (b) 26.0. | (a) as the P0 default. Final answer before P3a: on 15.0 the Speech bridge needs the legacy recognizer as well, and the IME checklist needs a machine on that OS. | P0 (default); P3a (final) |
| D5 | Speech-to-text path | macOS: (a) cloud only; (b) a Swift bridge library that reuses the existing `Transcribe` Swift files, linked through [`swift-rs`](https://github.com/Brendonovich/swift-rs) 1.0.9; (c) a local Whisper model through `whisper-rs` 0.16.0. Windows: (a) or (c). | Cloud first on both systems, as an explicit action. Then (b) on macOS inside P3b, so on-device transcription is not lost at cutover. `swift-rs` is a linking and FFI candidate: it does not bind async Swift APIs by itself, the bridge must wrap them in a C-callable callback interface, and nothing was built. Evaluate (c) only with measured model size, speed and Korean accuracy; all three are **Unverified**. | P3b, P5 |
| D6 | Accent colour | PR #82 says `#FF6000` (`docs/architecture/v3/README.md:84`). The code says `ember` = `#E8590C` light and `#FF7A2E` dark, `emberDeep` = `#FF6000` in dark only, `pAccent` = `#D9480F` (`apps/arca/ArcaVoice/DesignSystem/ArcaTheme.swift:40–41,55`). `DESIGN.md:35` says `#dc5000` and `#ff7a1a`. | Copy the `ArcaTheme.swift` values into CSS variables with the same names (for example `bg` `#FFFFFF`/`#101113`, `ink` `#101113`/`#F4F5F7`, spacing in multiples of 4; lines 15, 25, 119–125), because the gate is parity with the Swift app. Minsung confirms whether `#FF6000` is a planned change; then change it in Swift and CSS together and fix `DESIGN.md`. | P0 |
| D7 | Korean UI font | The app bundles Plus Jakarta Sans in four weights (`apps/arca/ArcaVoice/DesignSystem/ArcaFont.swift:8–18`). Each file has 721 code points and no Hangul, so Korean text is drawn in a fallback font that the OS picks, and Windows will pick a different one. (a) Keep that. (b) Add Pretendard for Hangul ([research.md](./research.md#cross-webview-visual-checks)). | (b), so Hangul looks the same on both systems. The added bundle size is **Unverified**; measure it in P0. | P0 |
| D8 | Distribution channel | (a) Developer ID, notarization, stapling, Tauri updater; NSIS installer on Windows. (b) Mac App Store. | (a), with the Mac App Store as a non-goal (§1). The app is not sandboxed today, and process taps, worktrees and helper processes are an App Sandbox review risk ([research.md](./research.md#tauri-v2)). A reversal must come before the P3a signing gate, because that gate validates one channel. | P3a |
| D9 | Provisional performance ceilings and the streaming threshold | (a) Accept §5 (200 MiB empty-profile idle, 60 MiB bundle, start times set from P0, 10% rule), change them, or wait for P1 numbers. (b) Set both streaming thresholds from the P1 packaged baseline: p95 input-to-paint and the allowed scroll-anchor displacement. | (a) Accept as provisional and revisit at the P1 gate with real numbers. (b) Fix it before P2 sign-off, so the P2 gate can fail. | P1; before P2 sign-off |
| D10 | T3 Orchestrator V2 packaging | A: separate process. B: bundled Tauri sidecar. C: Rust talks to `codex app-server` directly ([t3.md](./t3.md#compare-the-boundaries)). | A through P6. B is considered after P6. C is a separate prototype track that gates no phase. | P2 |
| D11 | Scope of the first cutover | Confirm the deferred list in §1, name the one Composio toolkit for P4, say whether the notch and floating windows are wanted after P6, and whether the pet stays in ordinary windows (it is part of the Home screen today, `apps/arca/ArcaVoice/DesignSystem/ArcaPet.swift`). A server comment names "ARCA for Teams (Electron)" (`app/api/arca/auth/google/route.ts:44–45`); its source is not in this repo and its state is **Unverified**. | Keep the deferred list. Keep the pet in ordinary windows. Treat ARCA for Teams as out of scope. | P0 |
| D12 | Three additions to the Swift Mac app, in one signed build before any writer handoff | The export command, the reverse importer (or a separately tested Swift restore utility) and the writer-handoff state. (a) Accept all three. (b) Accept none: then there is no tested way back, and P6 must not proceed under this plan. | (a). This is the only Swift work the plan asks of the Swift code owner, and it is one item: without the importer the retained Swift release cannot read data created after the handoff. Minsung's acceptance is needed before P4. | P4 |
| D13 | Markdown contract choices ([markdown.md](./markdown.md#open-questions)) | (1) Keep the Swift legacy bold-heading rule for all content, or only for existing and generated prose. (2) Syntax highlighting after P1 or not. (3) The typed wiki-link syntax. (4) The canonical plain-text projection that Harness v3 stores for highlights. | (1) Keep it for existing content through a named fixture; decide new-document behaviour later. (2) Defer: the measured highlighter entry is 87,773 gzip bytes against 23,768 for the parser. (3) No wiki links from relative URLs until the syntax is defined. (4) Minsung supplies a projection fixture before P2; saving highlights fails closed until both sides match. | P1 for 1–3; P2 for 4 |

## 8. T3 Code

[t3.md](./t3.md) is the source for everything here. Summary:

- T3 Code at `8bbdd336` is a Node server built on Effect, a React web app, and an Electron shell. Arca uses the server part, T3 Orchestrator V2, and not the shell ([t3.md](./t3.md#t3-code-at-the-pinned-commit)).
- The wire protocol is Effect RPC over a WebSocket at `/ws?orchestrationProtocol=2`, plus HTTP for snapshots. T3 talks to `codex app-server` with JSON-RPC over stdio ([t3.md](./t3.md#transport-and-authorization)).
- The public Arca API stays Harness v3. Only Harness v3 speaks to T3 ([t3.md](./t3.md#public-harness-v3-stays-the-same)).

| Step | What happens | Phase |
| --- | --- | --- |
| 1 | Option A: Harness v3 next to a separately supervised, pinned T3 process, one set per user under that user's macOS account or host. This is the 11/27–12/1 dogfood in PR #82. The desktop is not involved. | Before P2 |
| 2 | The desktop becomes a Harness v3 client in Rust, tested against synthetic fixtures. The host owner runs the live fault list in [t3.md](./t3.md#pilot-acceptance-evidence). | P2 |
| 3 | Option A stays through P6. A bundled sidecar (option B) is considered afterwards, only if users need Arca without a host service, and only with measured size, memory and start time. | After P6 |
| 4 | Option C (Rust to `codex app-server`) is a separate prototype that replays the same fixtures ([t3.md](./t3.md#codex-app-server-from-rust)). It replaces T3 only if it matches every recovery case. | Separate track |

Licence and trademark duties, from [t3.md](./t3.md#ui-patterns-to-port) and `docs/architecture/v3/ARCHITECTURE.md:112`:

- T3 Code is MIT. Any copied file or substantial part keeps the copyright and permission notice, in source and in the shipped app.
- Record the upstream commit for each copied file in `desktop/THIRD_PARTY.md`.
- Use the Arca name, icons and visual design. Do not use the T3 name, logo, icon or look. If a derivative is distributed, say it is unofficial.
- Codex protocol types are Apache-2.0. The same notice rule applies if they are vendored.
- Port behaviour from the T3 web UI, not its state store ([t3.md](./t3.md#ui-patterns-to-port)).

## Replication Appendix

A reader with an agent and the same access can re-derive every fact first stated in this document from this appendix. Facts taken from the four input documents are reproduced from their own appendices.

**Access required:** read access to `heyarca/arca-archived` at the baseline commit; `git`, `gh` (for PR titles), Python 3, `uv`, `swiftc`; public internet for crates.io, npm, Apple, Microsoft, Tauri, rustup and WebdriverIO documentation. No account, no app launch, no desktop build. **Snapshot date:** 2026-11-27 KST (fetched 2026-11-26 UTC). Registry "latest" values and documentation pages drift after this date.

Raw outputs and scripts: [`evidence/plan/`](./evidence/plan/README.md). The downloaded pages are not committed; `source-fetch.tsv` lists each URL with its byte length and a SHA-256 prefix, and `registry-snapshot.tsv` keeps the version, publication time and licence of every pinned package.

### Signal definitions

| Signal | Definition | Why this one |
| --- | --- | --- |
| Latest stable crate version | Highest non-yanked version without a pre-release suffix in the crates.io sparse index, with its `created_at` from the crates.io API | The registry's own record. For tauri-specta this gives 1.0.2, so the pre-release line is reported separately as "newest version" (2.0.0-rc.29). |
| Minimum Rust version | `rust_version` of that index row | Declared by the crate; not a build result. |
| Licence | `license` field of that version in the crates.io or npm API | Declared metadata; not a legal review of dependencies. |
| Store selected by `keyring`; FTS5 flag | Text of `src/v1.rs` in the released `keyring` 4.2.0 crate and of `build.rs` in the released `libsqlite3-sys` 0.40.0 crate | Released source, not a branch. Runtime behaviour is still untested. |
| Apple API language and OS availability | `interfaceLanguage` variants and `metadata.platforms[].introducedAt` in the documentation JSON behind each Apple page | The same data the documentation site renders. "Swift-only" means the page has no Objective-C variant. |
| WebDriver support on macOS | Text of the Tauri WebDriver page, with its "Last updated" date | Documentation statement; not executed. |
| Hangul coverage of the UI font | Count of code points in U+AC00–U+D7A3 in each bundled TTF's best `cmap` | Direct read of the font files at the baseline. |
| Markdown rule size; baseline tool feasibility | Physical line count of the parser file; count of `func test…(` in the test file; one `swiftc` build of the unmodified parser with a small `@main` driver | Scope of the parity task, and proof that the parser compiles outside Xcode. |
| Markdown candidate numbers | Copied from [markdown.md](./markdown.md#measurements) and its [mismatch index](./evidence/markdown/spike-summary.md); reproduced from that document's appendix | Block-shape agreement per (method, source) case and per parser configuration. It excludes inline runs, URL policy and WebView behaviour, so it cannot serve as the parity gate. |
| Shared UI contract facts | `git ls-tree` and `git show` at the baseline for string catalogs, the `L(ko, en)` resolver, accessibility labels, the pet's Reduce Motion branch and the paper tokens | Source reads. No app was run, and the `L(` call sites were not counted. |

**Outcome sensitivity:** reading "latest stable" alone would report tauri-specta 1.0.2 and hide that the Tauri v2 line is a release candidate. Using the Tauri manual-driver page instead of the WebdriverIO service page would give "macOS not supported". Re-fetching "latest" after the cutoff can return newer versions; compare against `registry-snapshot.tsv`, or keep only versions whose publication time is before the cutoff.

### Verbatim queries

```sh
# Public sources (writes ./sources and ./source-fetch.tsv), then the derived facts
uv run --with httpx python fetch-sources.py
python3 derive-facts.py > derive-facts.log

# Released crate sources: keyring store selection, libsqlite3-sys FTS5 flag
curl -sSL https://static.crates.io/crates/keyring/keyring-4.2.0.crate | tar -xzO keyring-4.2.0/src/v1.rs | grep -n 'Store::new'
curl -sSL https://static.crates.io/crates/libsqlite3-sys/libsqlite3-sys-0.40.0.crate | tar -xzO libsqlite3-sys-0.40.0/build.rs | grep -n ENABLE_FTS5

# Bundled UI font: Hangul coverage
uv run --quiet --with fonttools python font-hangul-check.py <repo-root> > font-hangul-check.log

# Markdown baseline tool feasibility (builds in a scratch directory; changes nothing in the repo)
swiftc -swift-version 6 -O apps/arca/ArcaVoice/Features/Shared/MarkdownParsing.swift docs/rust-rewrite/evidence/plan/markdown-verifier-spike.swift -o /tmp/markdown-golden-spike && /tmp/markdown-golden-spike   # from the repo root

# Local toolchain and PR titles
rustc --version; cargo --version; cargo tauri --version; node --version; pnpm --version; xcodebuild -version; sw_vers
gh pr view 79 --repo heyarca/arca-archived --json number,title,state,mergedAt
gh pr view 80 --repo heyarca/arca-archived --json number,title,state,mergedAt
gh pr view 82 --repo heyarca/arca-archived --json number,title,state,mergedAt,mergeCommit

# Repository facts at the baseline (run at the repo root)
R=553394c85676abd7fabd488a95e0f331e7a8f40d
git grep -n -i -E 'FF6000|ember|accent' $R -- DESIGN.md apps/arca/ArcaVoice/DesignSystem/ArcaTheme.swift docs/architecture/v3/README.md
git grep -n -E 'PRODUCT_BUNDLE_IDENTIFIER|CFBundleURLSchemes|LSMinimumSystemVersion|ENABLE_HARDENED_RUNTIME' $R -- apps/arca/project.yml
git show $R:apps/arca/ArcaVoice/Support/ArcaVoice-macOS.entitlements
git grep -n -E 'permitsLegacyRelay|"sessions/|"chats' $R -- apps/arca/ArcaVoice/App/RelaySync.swift
git grep -n -E 'recordingsOnly|connection-test' $R -- apps/arca/ArcaVoice/Features/Sync apps/arca/Packages/ArcaVoiceKit/Sources/Store
git grep -n -E 'arca://|arca-teams|flow|nativeScheme|claimDevice' $R -- app/api/arca/auth/google
git grep -n -E 'x-arca-device|linked' $R -- app/api/arca/me/route.ts
git grep -n -E 'authorizeProvider|x-arca-token' $R -- app/api/arca/cloud app/api/arca/transcribe lib/arca/provider-grants.ts
git grep -n -E '4733|/v3/runs' $R -- . ':!docs'
git show $R:apps/arca/ArcaVoice/Features/Shared/MarkdownParsing.swift | wc -l
git show $R:apps/arca/MarkdownTests/MarkdownParsingTests.swift | grep -c -E '^\s*func test\w+\('
git show $R:eslint.config.mjs; git show $R:.vercelignore; git show $R:.gitignore; git show $R:tsconfig.json
git ls-tree -r --name-only $R -- apps/arca | grep -E '\.xcstrings$|Localizable|\.strings$|\.stringsdict$'
git show $R:apps/arca/Packages/ArcaVoiceKit/Sources/ArcaVoiceCore/ArcaLocalization.swift | sed -n '25,100p'
git grep -n -E 'accessibilityReduceMotion|reduceMotion' $R -- apps/arca/ArcaVoice/DesignSystem/ArcaPet.swift
grep -c -E '^\| [0-9]+ \|' docs/rust-rewrite/evidence/markdown/spike-summary.md      # 32 differing cases of 192; IDs above 184 are adversarial
```

The `4733|/v3/runs` search returns only Xcode object IDs and a PDF, which is the basis for "no Harness server or client code is on main".

### Derivation pseudocode

```text
TAURI_MIN_FOOTPRINT_MIB = 64.05     # research.md, minimal release build
SLACK_FOOTPRINT_MIB     = 538.23    # research.md, quiet-session snapshot
IDLE_CEILING_MIB        = 200       # proposal for D9, not a measurement
IDLE_CEILING_MIB / TAURI_MIN_FOOTPRINT_MIB = 3.12
IDLE_CEILING_MIB / SLACK_FOOTPRINT_MIB     = 37.2%
BUNDLE_CEILING_MIB      = 60        # proposal; above ARCA.app 41.92 and Hark 51.92
REGRESSION_LIMIT        = 10%       # proposal

hangul_code_points(font) = count(cp in cmap(font) where 0xAC00 <= cp <= 0xD7A3)   # 0 for all four files; 721 code points each

XCTEST_CASES = 184; ADVERSARIAL_CASES = 8                   # (method, source) cases; markdown.md
ALL_CASES = XCTEST_CASES + ADVERSARIAL_CASES = 192
DIRECT_CONFIG_AGREE = 156                                   # of XCTEST_CASES, block shape only; same count for remark and markdown-rs
direct_config_differences = XCTEST_CASES - DIRECT_CONFIG_AGREE = 28
differing_cases = rows(spike-summary.md) = 32               # at least one of six candidates differs: 30 with ID <= 184, 2 adversarial
distinct_sources = 31                                       # rows 90 and 180 share one source; from the review's recount of the raw comparison, not derivable from the sanitized index
case_labels = {intended Swift behaviour: 25, candidate difference: 4, Swift bug: 3}   # labels per case, not distinct defects
PARSER_GZIP = 23768; HIGHLIGHTER_GZIP = 87773              # markdown.md; highlighter / parser = 3.69
```

### Rebuild command

No build. The two Markdown files are the source of record. Verify them from the repo root:

```sh
python3 docs/rust-rewrite/evidence/plan/check-links.py      # relative links, anchors, path:line ranges at the baseline
git diff --no-index --check /dev/null docs/rust-rewrite/porting-plan.md
```

### Drift, limits and known gaps

- **Nothing in `desktop/` was built or run.** No Tauri scaffold, no tauri-specta build, no WebdriverIO run, no audio tap, no Speech bridge, no SQLite build with FTS5 trigram and `vec0`, no signing or notarization, no Windows machine. Each is marked Unverified where it is used and has a gate in §4. The one thing compiled was the unmodified Swift Markdown parser with a small `@main` driver.
- **Unverified items in this document:** the language, location and owner of the Harness v3 and brain services in the dogfood; tauri-specta 2.0.0-rc.29 against Tauri 2.12.7; the embedded WebDriver on macOS; `keyring` 4 at runtime in a signed build; Keychain and permission behaviour for a new bundle; how the Swift Mac app is distributed and updated; Vercel behaviour on a `desktop/`-only commit; whether any external CI is attached; cold and warm start of any app; Swift app runtime footprint; Pretendard size cost; the Speech bridge through `swift-rs`; local Whisper size, speed and Korean accuracy; Windows consent behaviour; the state and owner of "ARCA for Teams (Electron)"; availability of a macOS 15 test machine; Markdown rendering, CSP, opener and navigation behaviour in a packaged WebView; the canonical plain-text projection of Harness v3; Korean line-break parity with Swift; how many `L(` call sites exist.
- **Performance ceilings are proposals,** not measurements.
- **Input documents can change.** Section links were checked against the files in this folder on 2026-11-27; line citations were checked against the baseline commit, not against later commits.
- **Dates.** Only the PR #82 dates (11/27–12/1 and 12/2–12/15) are used. The plan sets no new date.
