# Rust core + Tauri v2 desktop: research and porting plan

**Status: plan only. Nothing is ported.** This folder holds the research, the evidence and the phase plan for moving the Arca desktop app to a Rust core with a Tauri v2 UI. The one finding that changes the order of work: the meeting library and chat history live in local SwiftData and a GitHub relay today, not behind the Next.js server. The first read-only desktop build therefore attaches read-only to the user's existing sync repo, and chat history arrives later through an export from the Swift app ([current-app.md](./current-app.md#local-stores-and-sync)).

Baseline: `heyarca/arca-archived` main at `553394c85676abd7fabd488a95e0f331e7a8f40d`, which includes the Arca v3 architecture from [PR #82](https://github.com/heyarca/arca-archived/pull/82) ([`docs/architecture/v3/`](../architecture/v3/README.md)). Evidence cutoff: 2026-11-27 KST.

## The decision

Made by the owner and Minsung on 2026-11-27 KST. This folder does not reopen it.

1. The engine stays in one **Rust core**: audio capture, the SQLite brain, the router, connectors and the T3 bridge.
2. The desktop UI moves to **Tauri v2** with TypeScript and React. The Rust core runs inside the Tauri host process.
3. **iOS and Apple Watch stay SwiftUI.** The Next.js server at the repo root stays as it is.
4. All new desktop code goes in one new root folder, **`desktop/`**, with its own Cargo workspace and its own pnpm workspace.
5. The Swift macOS app stays the shipping desktop app until the cutover gate in phase P6, and a signed Swift build that can import data back from the new app stays available until a rollback rehearsal has passed. Minsung's 11/27–12/1 Harness v3 dogfood runs on the existing Swift apps and is not touched.

How the plan applies it: Harness v3, the authoritative brain databases, T3 Orchestrator V2 and Codex stay separate per-user services, as PR #82 requires. The desktop's Rust core holds recording, the device-local database, brain replicas, sync, chat routing, hashline edits and the Harness v3 client. Each of these has a phase and a gate in [porting-plan.md §4](./porting-plan.md#4-phases-and-gates).

## Key evidence

Every number links to the section that holds the command, the method and the limits. MiB is binary (1,048,576 bytes).

| Finding | Number | Source |
| --- | --- | --- |
| Minimal Tauri 2.12.7 release app on this Mac (static page, no React) | 9.76 MiB bundle, 2.85 MiB ZIP, **64.05 MiB** physical footprint over 4 processes (174.22 MiB by RSS) | [research.md](./research.md#minimal-release-builds-test-apps-only) |
| Minimal GPUI 0.2.2 release app | 5.29 MiB bundle, **40.83 MiB** physical footprint, 1 process | [research.md](./research.md#minimal-release-builds-test-apps-only) |
| Electron apps already running on this Mac | Slack 538.23 MiB over 7 processes; Notion 911.33 MiB over 8 processes; bundles 273.11 and 263.14 MiB | [research.md](./research.md#installed-applications-one-quiet-session-snapshot) |
| Current SwiftUI app bundle (`ARCA.app` 1.0 (33)) | 41.92 MiB, 27 files. Runtime footprint not measured | [research.md](./research.md#installed-applications-one-quiet-session-snapshot) |
| A shipped Tauri v2 chat-and-projects product (Hark Pro 0.1.24) | Tauri 2.12.1; 19.97 MiB DMG; 51.92 MiB universal app | [reference-apps.md](./reference-apps.md#hark) |
| Closest open-source match (Anarlog, MIT) | Tauri 2.11.5 + tauri-specta 2.0.0-rc.21; `cpal` mic, `cidre` Core Audio process tap, `wasapi` loopback | [reference-apps.md](./reference-apps.md#hyprnote) |
| T3 Code desktop is Electron | Electron 44.10.1; arm64 DMG 237,227,036 bytes | [reference-apps.md](./reference-apps.md#t3-code-desktop-packaging) |
| T3 Orchestrator V2 wire protocol at `8bbdd336` | Effect RPC over `GET /ws?orchestrationProtocol=2`; replay capped at 128 events and 1,048,576 bytes | [t3.md](./t3.md#transport-and-authorization) |
| Swift code that the plan has to account for | 24,879 LOC in 160 package files; 53,535 LOC in 182 feature files; 12 Xcode targets | [current-app.md](./current-app.md#swift-module-and-feature-size) |
| Framework claims checked | 24 claims: 5 supported, 6 partly, 5 not supported, 8 unverifiable | [research.md](./research.md#claim-check) |
| Korean IME is not solved by using a DOM | WebKit turned the corrected key-event order on, then off again (bug 317127) | [research.md](./research.md#korean-ime) |
| `SpeechAnalyzer` cannot be called from Rust directly | Swift-only API, macOS 26.0+; the app floor is macOS 15.0 | [porting-plan.md](./porting-plan.md#24-native-bridges) |
| Typed IPC generator for Tauri v2 is still a release candidate | tauri-specta 2.0.0-rc.29; latest stable 1.0.2 is for Tauri v1 | [porting-plan.md](./porting-plan.md#23-typed-ipc) |
| WebDriver tests can run on macOS | Through an embedded server plugin, per Tauri docs updated 2026-11-25. Not run here | [porting-plan.md](./porting-plan.md#5-testing-strategy) |
| Markdown rules in the Swift app | 777 lines of Swift parser; 48 test functions in total, including the cases from PR #79 and PR #80. The unmodified parser compiles alone with `swiftc` in 3.2 s | [porting-plan.md](./porting-plan.md#p1-read-only-shell-and-markdown-contract) |
| No stock Markdown parser reproduces the Swift block structure | 156 of 184 XCTest (method, source) cases agree in each of three configurations (micromark/mdast, remark, markdown-rs; the first two share a parser family). Over all six candidates, 32 of 192 cases differ (30 of 184 XCTest and 2 of 8 adversarial), from 31 distinct source strings. Case labels: 25 intended Swift behaviour, 4 candidate difference, 3 Swift bug; these count cases, not distinct defects | [markdown.md](./markdown.md#measurements), [mismatch index](./evidence/markdown/spike-summary.md) |
| Direct micromark + GFM is the smallest measured parser entry | 23,768 gzip bytes, against 50,539 for react-markdown + remark-gfm | [markdown.md](./markdown.md#measurements) |
| Syntax highlighting is deferred | A two-grammar Shiki entry adds 87,773 gzip bytes, more than the parser itself | [markdown.md](./markdown.md#what-changes-the-decision) |

No Tauri-based Arca desktop build exists yet. Its footprint, bundle size, start time and Korean input behaviour are **Unverified** until phases P0 and P1 produce them.

## The `desktop/` folder

```text
desktop/
├── Cargo.toml  Cargo.lock  rust-toolchain.toml    # Cargo workspace
├── package.json  pnpm-workspace.yaml  pnpm-lock.yaml   # pnpm workspace
├── crates/
│   ├── arca-core/     # domain types, server clients, chat routing, hashline, task rules, Harness v3 client
│   ├── arca-store/    # SQLite (app database + brain replicas), GitHub relay sync, export import
│   └── arca-audio/    # recording lifecycle, mic + system audio adapters, transcription adapters
├── apps/desktop/      # React UI (Vite)
│   └── src-tauri/     # Tauri v2 app crate: commands, events, channels, capabilities
├── packages/markdown/ # micromark + mdast + GFM -> Arca AST with source maps; React renderer as a separate entry point
├── tools/             # dumps the Markdown baseline from the unmodified Swift parser
├── native/macos/      # Swift bridge for Apple Speech; added only if decision D5 picks it
└── fixtures/          # named Markdown contract fixtures; synthetic Harness v3 fixtures
```

Four Rust crates and one TypeScript package to start. The full tree, the toolchain pins and the four root-file edits are in [porting-plan.md §3](./porting-plan.md#3-desktop-layout-toolchain-pins-root-edits-local-gates).

## Phases

Phases are ordered by gates, not by calendar.

| Phase | Goal | Exit gate (short) |
| --- | --- | --- |
| P0 | Scaffold `desktop/` and a composer test harness | Gates cover only what P0 builds (bindings or the contract-test fallback, app launch through WebDriver, release checks that fail on a deliberate leak, the unmodified Swift `MarkdownTests` scheme); Korean IME checklist passes or the owner approves button-only send; first footprint and start-time numbers recorded; root web build unchanged |
| P1 | Read-only shell with inert, read-only Markdown | Browser sign-in with no server change works beside the Swift app; read-only repo attach reads meetings, sends no request other than `GET` or `HEAD` to GitHub outside device authorization, and makes zero content reads for a wrong account, public repo or revoked token; Markdown passes named contract fixtures (not block-tree equality with Swift) and fail-closed security gates on the packaged app: no raw HTML, URL allowlist behind the real Rust validator, no WebView navigation, effective CSP and per-window capabilities, clipboard untouched by rendering |
| P2 | Chat send, Harness v3 client, tasks and workflow UI | Desktop contract tests on synthetic fixtures; chat success, 401 and 429; atomic stale-tag rejection for hashline; Markdown streaming snapshots; the streaming threshold from decision 9 met on the packaged app; highlight selection (duplicate-quote fixture) and receipt handling against a test double, with no annotation saved while a message streams; live isolation and fault checks run by the Harness host owner |
| P3 | macOS recording (P3a), then cloud transcription and notes (P3b) | P3a: recording works with the network off; signed, notarized and stapled build; fresh permission prompts. P3b: no cloud upload before opt-in; on-device transcript offline without a grant (if on-device Speech is selected in D5); cloud transcription and cloud summary tested separately |
| P4 | Device data, sync, import, brain replica, connectors | Full export manifest with field, relationship and checksum equality; a signed Swift build with a reverse importer before any handoff; mutually exclusive writer ownership tested across crashes; rollback rehearsed after new data; team data online only; live highlight integration through Harness v3, with one P2 case replayed live |
| P5 | Windows | Clean-machine install, WASAPI loopback, WebView2 IME checklist, signed installer |
| P6 | Cutover; retire the Swift macOS target | Every in-scope checklist line points to a passed gate; updater and rollback rehearsed on the release candidate; then the Swift Mac release is withdrawn |
| P7 | Optional: iOS uses the Rust core through UniFFI | Decided after P4 |

Details, dependencies and risks per phase: [porting-plan.md §4](./porting-plan.md#4-phases-and-gates).

## Decisions needed

The owner and Minsung decide these. Options and a recommendation for each are in [porting-plan.md §7](./porting-plan.md#7-decisions-needed).

1. The production bundle identifier, URL scheme and data directory of the new app, fixed at P0 and kept through cutover.
2. Who deploys and maintains each user's Harness v3 and brain write service, and in which language. Where they run is not open: separate per-user services through P6.
3. That the brain schema has one authoritative implementation, the desktop holds personal replicas, and team and restricted data stays online only through P6.
4. macOS floor: stay on 15.0 or move to 26.0.
5. How Apple Speech is reached from Rust, and which speech-to-text path Windows uses.
6. The accent colour. PR #82 says `#FF6000`; the code and `DESIGN.md` say other values.
7. The Korean UI font. The app ships Plus Jakarta Sans, which has no Hangul glyphs of its own.
8. Distribution: Developer ID with the Tauri updater is recommended, with the Mac App Store as a non-goal. A reversal must come before the first signing gate (P3a).
9. Provisional performance ceilings for the P1 gate, and the streaming metric and threshold that must be fixed from the P1 packaged baseline before P2 sign-off.
10. T3 Orchestrator V2 packaging after P6. Through P6 it stays a separate process.
11. The scope of the first cutover, confirmed at P0, including whether the pet stays in ordinary windows (recommendation: keep it).
12. **For Minsung to accept, as one item:** three additions to the Swift Mac app in one signed build before any writer handoff: the export command, the importer for the reverse export, and the writer-handoff state. Without them there is no tested way back.
13. Markdown contract choices: how far the Swift legacy bold-heading rule applies, syntax highlighting after P1, the wiki-link syntax, and the canonical plain-text projection that Minsung's Harness v3 stores for highlights.

## Reading order

1. This file.
2. [porting-plan.md](./porting-plan.md): target architecture, `desktop/` layout, phases, tests, risks, decisions.
3. [markdown.md](./markdown.md): the Markdown package, parser candidates and measurements, security, streaming, highlights, gates by phase.
4. [current-app.md](./current-app.md): what exists today and where each Swift module goes.
5. [t3.md](./t3.md): T3 Code at the pinned commit and the bridge options.
6. [research.md](./research.md): Tauri v2, Electron, GPUI and SwiftUI facts, local measurements, Korean IME, claim check, Windows.
7. [reference-apps.md](./reference-apps.md): Hark, Anarlog, Cap, Screenpipe, Spacedrive, T3 Code packaging.
8. PR #82 documents, in Korean: [README](../architecture/v3/README.md), [ARCHITECTURE](../architecture/v3/ARCHITECTURE.md), [MEMORY-ENGINE](../architecture/v3/MEMORY-ENGINE.md).

## Replication Appendix

This file adds no measurement of its own. Each number in the tables above is copied from the linked section, and that document's appendix holds the commands, the raw-output location and the limits. The facts first stated in the plan (Apple API availability, crate versions and released sources, WebDriver support, Markdown line and test counts) are reproduced from the appendix of [porting-plan.md](./porting-plan.md#replication-appendix).

**Access required:** read access to this repository at `553394c8`. **Snapshot date:** 2026-11-27 KST.

- **Signal definitions:** unchanged from the source documents. Memory means summed `phys_footprint`, not RSS. Bundle size means `du -sk` allocated blocks. **Outcome sensitivity:** quoting RSS instead of physical footprint would move the minimal Tauri figure from 64.05 MiB to 174.22 MiB.
- **Verbatim queries:** none run for this file. To check a row, open the linked section and its appendix.
- **Derivation:** claim-check counts are a tally of the bold verdict in each row of the research.md claim table; "Unverifiable as a production range" counts as unverifiable. The Markdown case counts are tallies of the mismatch index: 32 rows of 192 cases (IDs up to 184 are XCTest cases, higher IDs adversarial) and its label column. The 31 distinct sources come from the review's recount of the raw comparison output. Re-tally if either table changes.
- **Rebuild command:** none; this Markdown is the source of record. Check links with the anchor script described in the porting-plan appendix, and whitespace with `git diff --no-index --check /dev/null docs/rust-rewrite/README.md`.
- **Drift and limits:** the table goes stale when a source document changes. No Tauri-based Arca desktop build exists, so every product-level number for it is Unverified.
