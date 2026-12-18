# Agent notes for this repository

The active repository is `heyarca/arca` (GitHub repository ID `1501409302`).
Base new work on its main branch. Open issues and PRs here only.
The private repositories `heyarca/arca-internal` and `heyarca/arca-archived`
have different commit IDs. Use a fresh clone for development.
Do not merge old branches, push old refs or import the old Git history.
Reapply reviewed changes to fresh branches if needed.

Read [CONTRIBUTING.md](CONTRIBUTING.md) for review rules. Each app has its own
build tools. Run commands from the app directory unless noted otherwise.
The link site lives in [apps/link-site](apps/link-site/). Standalone services
live in [services](services/).

## Contributing

- Never create Git commits using <arca@xui-MacStudio.local> or any other default, placeholder, or system-generated identity. Before your first commit in a repository or session, inspect the user's configured user.name and user.email, memorize them for the remainder of the session, and use only that verified identity for all subsequent commits.
- Use a feature branch and a dedicated worktree for substantial changes.
  Other sessions may be working in the same checkout. Preserve their edits.
- Write plain, professional American English. Avoid middle dots, em dashes,
  en dashes, formulaic contrasts, and marketing metaphors. Preserve exact
  command, code, and identifier syntax.
- Use persisted product settings for switchable behavior. Do not add
  environment-variable feature flags or kill switches.

## Native Apple apps: `apps/mobile/`

- Swift 6 and SwiftUI. Targets include `ARCA` for iOS,
  `ArcaVoiceWatch`, `ArcaVoiceShare`, `ArcaVoiceWidgets`, and `ArcaClip`.
- Edit `apps/mobile/project.yml`, then run `xcodegen generate` from
  `apps/mobile/`. The committed `ARCA.xcodeproj` and Info.plist files are
  generated outputs. Put plist properties in `project.yml`.
- From `apps/mobile/`, run:

  ```sh
  xcodebuild -project ARCA.xcodeproj -scheme ARCA \
    -destination "generic/platform=iOS" build CODE_SIGNING_ALLOWED=NO
  cd Packages/ArcaVoiceKit
  swift test
  ```

- The TestFlight bundle identifier is `com.thezone.arca.voice`. Export manages
  build numbers through `manageAppVersionAndBuildNumber`; do not bump
  `CFBundleVersion` by hand.
- The shared engine is in `apps/mobile/Packages/ArcaVoiceKit`.
- When a model changes existing text in a file or stored document, use
  `Packages/ArcaVoiceKit/Sources/Intelligence/Hashline.swift`. It accepts tagged
  `N#ID|text` lines and `N#ID`-anchored edits. A stale tag rejects the entire
  edit. Do not substitute find/replace or whole-text rewriting for that path.
- The iPhone app uses `RelaySync.swift` for GitHub-repository
  sync of tasks and session transcripts. Audio stays local per device.

## Web dashboard and API: `apps/web/`

- Next.js and TypeScript. From [apps/web](apps/web/), run `npm ci`, then `npm run dev` for port 4174.
- Use `npm run typecheck`, `npm run lint`, and `npm run build`.
  [package.json](apps/web/package.json) defines focused tests, including
  `npm run test:brain` and `npm run test:transcription`.
- Demo recording transcription and analysis work without provider keys.
  Do not confuse demo output with a successful live provider call.
- Review [lib/config.ts](apps/web/lib/config.ts) and the relevant route before changing
  server behavior. Integration and smoke tests may require external services;
  do not run them against real accounts without explicit authorization.

## Desktop: `apps/desktop/`

- Electron is the only target for new desktop features and release packaging.
  The retained Tauri host is frozen. Do not add Tauri features, extend its
  release packaging, or use its release checks as evidence for Electron.
- `apps/desktop/apps/electron/` owns the Electron host and adapters.
  `apps/desktop/apps/desktop/src/` owns the shared React UI and remains active.
  Rust services live in `apps/desktop/crates/`. Ordinary desktop work does not
  belong in the Swift app or web dashboard.
- The default packaged app uses private `--desktop-chat` with bundled T3.
  The optional configured general daemon is a separate runtime path.
  Development startup does not automatically use packaged private chat.
- Preserve Chat, Memory, Insights, Connect, and World as the primary
  navigation. Library opens through Memory and Record. Memory reads the
  live Brain; its Dossier is read-only. General fact editing with Undo
  remains incomplete. Do not describe Talk as fully offline: speech runs
  locally, while response generation uses a remote provider.
- Follow [apps/desktop/AGENTS.md](apps/desktop/AGENTS.md) for ownership, commands, and
  packaging constraints. The existing `pnpm gate` still builds Tauri and
  is not the Electron release gate.

## Safety and verification

- Never commit `BundledKeys.plist`, `~/.arca/*`, App Store Connect keys,
  provider credentials, recordings, or local product databases.
- Use isolated fixtures for account, provider, calendar, recording, and Git
  tests. Do not run real sign-in, provider setup, recording, or external
  write operations merely to verify documentation or UI code.
- Distinguish source implementation, passing automated tests, packaged
  runtime checks, and release readiness. Report the exact command, result,
  and remaining gaps. A merged pull request alone is not runtime evidence.
- Prefer links to source contracts and build scripts over copied module
  inventories, test counts, revision pins, or temporary pull-request status.

## Data-backed docs: Replication Appendix

Reports, PDFs, analyses, test or benchmark results, and PR descriptions with
numbers end with the six-section Replication Appendix in
[.agents/skills/methodology-appendix/SKILL.md](.agents/skills/methodology-appendix/SKILL.md).
Lead with findings and put reproducibility details in the appendix. Add it by
default; exclude external sales and marketing documents.
