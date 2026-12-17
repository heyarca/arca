# Arca

Arca is a personal AI assistant for chat, recordings, memory, and delegated
work. This repository contains separate native Apple, web, and desktop apps.
They share product concepts, but their runtimes and verification steps differ.

## Repository layout

| Path | Product | Implementation |
| --- | --- | --- |
| [apps/arca/](apps/arca/) | Native Apple companion apps | Swift 6 and SwiftUI for iOS, macOS, watchOS, extensions, and widgets |
| Repository root | Web dashboard, site, and server API routes | Next.js and TypeScript |
| [desktop/](desktop/) | Arca desktop | Electron shell, shared React UI, and Rust services |

Electron is the only desktop target for new features and release packaging.
The retained Tauri host in `desktop/apps/desktop/src-tauri/` is frozen. The React
source in `desktop/apps/desktop/src/` remains active and is shared by Electron.
The Swift macOS app is a separate native product.

## Current desktop behavior

The primary navigation is **Chat, Memory, Insights, Connect, and World**.
Library opens through recent recordings in Memory or the Record control.
Profile and Settings open from the account row. The
[shared app shell](desktop/apps/desktop/src/App.tsx) defines this navigation.

- **Chat** uses the bundled T3 engine in the default packaged app. Provider
  setup and model selection use the engine catalog, including supported
  reasoning, speed, and access controls. Available actions depend on the
  provider installation and authentication state.
- **Git tools** show repository status and let the user commit listed changes,
  push a branch, and create or open a pull request. These controls depend on
  the repository, remote, and authentication state. See
  [GitCard](desktop/apps/desktop/src/components/GitCard.tsx) and the
  [desktop Git backend](desktop/crates/arca-harnessd/src/desktop_chat/git.rs).
- **Memory** reads the local Brain and presents people, projects, writings,
  biography, promises, decisions, and source links. Its Dossier view is
  read-only. General fact editing with Undo is not complete. See
  [MemoryWiki](desktop/apps/desktop/src/screens/MemoryWiki.tsx).
- **Talk** uses local speech recognition and system speech synthesis.
  Conversational replies use a separate tool-free helper with the native Codex
  ChatGPT subscription login. Project-work requests are dispatched through
  ordinary project chat. Response generation remains remote, so Talk is not
  fully offline. Local speech assets and microphone permission are required.

These descriptions identify implemented code paths. They do not establish
runtime verification, provider availability, or release readiness.

### Desktop runtime

The default **packaged** Electron app starts a private `arca-harnessd
--desktop-chat` process with the bundled T3 executable. Chat state is scoped to
the signed-in owner, or a local profile when signed out. The main process
proxies authenticated loopback requests for the renderer.

A configured general Harness daemon is a separate path. If the default daemon
configuration exists, the packaged app can use it alongside private chat.
An explicit `ARCA_HARNESSD_CONFIG` selects the configured path. Development
startup also uses that path; it does not automatically reproduce packaged
private-chat startup. Read [main.ts](desktop/apps/electron/src/main.ts),
[bundledChat.ts](desktop/apps/electron/src/bundledChat.ts), and the
[general daemon configuration](desktop/crates/arca-harnessd/README.md) before
changing startup behavior.

The engine revision and required build toolchain are defined in
[build-engine.sh](desktop/apps/electron/scripts/build-engine.sh). Packaging
checks the revision in [copy-engine.mjs](desktop/apps/electron/scripts/copy-engine.mjs).
Use those files as the source of truth instead of copying a revision into setup
instructions.

### Desktop development and checks

From `desktop/`, use the workspace toolchain declared in
[package.json](desktop/package.json), [.node-version](desktop/.node-version),
and [rust-toolchain.toml](desktop/rust-toolchain.toml):

```sh
pnpm install --frozen-lockfile
pnpm --filter @arca/electron dev
```

The development shell requires a configured test daemon for backend operations.
Do not use personal accounts or production state as development fixtures.

Build and check the shared UI and Electron shell without packaging:

```sh
pnpm --filter @arca/desktop typecheck
pnpm --filter @arca/desktop lint
pnpm --filter @arca/desktop test
pnpm --filter @arca/electron typecheck
pnpm --filter @arca/electron lint
pnpm --filter @arca/electron test
pnpm --filter @arca/electron build:renderer
pnpm --filter @arca/electron build:main
```

See [desktop/AGENTS.md](desktop/AGENTS.md) for Rust checks, ownership, and
packaging prerequisites. `pnpm gate` still invokes retained Tauri builds and
release checks. It is not an Electron release gate.

## Web dashboard

From the repository root:

```sh
npm ci
npm run dev
```

The dashboard runs at `http://localhost:4174`. Its recording pipeline supports
browser uploads and a hardware ingest endpoint, then stores transcripts,
analysis, and integration status. Demo transcription and analysis are available
without provider keys; a demo result is not a real transcription.

For local configuration, copy `.env.local.example` to `.env.local` and review
[lib/config.ts](lib/config.ts). Current recording analysis selects OpenAI when
`OPENAI_API_KEY` is present and demo analysis otherwise. Transcription can use
OpenAI or ElevenLabs. Obsidian, Notion, and Slack integrations require their own
configuration and can write to external destinations. Do not use real
integration credentials in tests.

The hardware endpoint is `POST /api/hardware/ingest` with a multipart
`recording` field. Set `ARCA_INGEST_TOKEN` before exposing it beyond a trusted
local environment. The [route](app/api/hardware/ingest/route.ts) and
[ESP32-S3 example](examples/esp32-s3-upload/arca_esp32_s3_upload.ino) define the
request contract. The shared pipeline is in [lib/ingest.ts](lib/ingest.ts).

Local web checks:

```sh
npm run typecheck
npm run lint
npm run build
npm run test:brain
npm run test:transcription
```

[package.json](package.json) lists additional focused tests. Review integration
and smoke-test prerequisites before running them; do not assume they are
isolated from external services.

## Native Apple apps

The native apps use the generated Xcode project in `apps/arca/`. Edit
[project.yml](apps/arca/project.yml), including generated Info.plist properties,
then regenerate the project. From `apps/arca/`:

```sh
xcodegen generate
xcodebuild -project ARCA.xcodeproj -scheme ARCA \
  -destination "generic/platform=iOS" build CODE_SIGNING_ALLOWED=NO
cd Packages/ArcaVoiceKit
swift test
```

The shared Swift engine is in
[ArcaVoiceKit](apps/arca/Packages/ArcaVoiceKit/). See the
[native README](apps/arca/README.md) for distribution-specific GitHub setup.
The TestFlight bundle identifier is `com.thezone.arca.voice`; export manages
build numbers. Do not change them manually.

## Contributing and verification

Read [AGENTS.md](AGENTS.md) before making changes. Keep each product change in
its owning app, use isolated fixtures, and preserve secrets and local user data.
A successful unit test, build, or merged pull request does not prove that a
packaged app, sign-in flow, recording session, or external integration works.
Report the exact checks performed and the checks still needed.

## Licensing

Arca Intelligence, Inc. offers the [Arca Community License](LICENSE) for
personal, noncommercial use. Private changes may stay private. If you
distribute a modified version or offer it to others as a service, publish
its corresponding source. Commercial use requires a separate written license
from Arca Intelligence, Inc. See [licensing and exclusions](LICENSING.md)
and the [contributor agreement](CLA.md).
