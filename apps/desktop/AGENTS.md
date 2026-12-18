# Arca desktop

The desktop workspace contains the Electron host, shared React UI, and Rust
services. Paths in this guide are relative to this directory unless noted. Electron is the only target for new desktop features and release
packaging. The Tauri host in `apps/desktop/src-tauri/` is retained but frozen.
The React source in `apps/desktop/src/` remains active.

Read the [root instructions](../../AGENTS.md) first. Do not change the Swift app or
web dashboard to implement an ordinary desktop feature.

## Ownership and runtime

| Path | Responsibility |
| --- | --- |
| `apps/electron/` | Electron main process, preload, runtime adapters, and packaging |
| `apps/desktop/src/` | Shared React screens, components, contracts, and UI tests |
| `crates/` | Rust services, local storage, capture, Brain, and harness implementations |
| `packages/markdown/` | Markdown parser, source maps, projections, and React renderer |
| `fixtures/` | Isolated contract inputs and expected results |

The default packaged app starts private `arca-harnessd --desktop-chat` with
the bundled T3 engine. It scopes chat state to the account owner and proxies
requests through the Electron main process. The optional configured general
daemon is a separate path. A default configuration can coexist with private
chat; an explicit `ARCA_HARNESSD_CONFIG` selects the configured path.
Development startup uses the configured path. Keep these distinctions when
changing [main.ts](apps/electron/src/main.ts),
[bundledChat.ts](apps/electron/src/bundledChat.ts), or the
[daemon adapter](apps/electron/src/data/adapter.ts).

The [general daemon README](crates/arca-harnessd/README.md) documents its
configuration contract. It does not describe the default packaged private-chat
runtime. Older phase plans in [docs/rust-rewrite](../../docs/rust-rewrite/) provide
historical context; their Tauri release instructions do not override the
Electron-only product decision.

## Product contracts

- The [app shell](apps/desktop/src/App.tsx) defines Chat, Memory, Insights,
  Connect, and World as primary navigation. Library opens from Memory or
  Record. Profile and Settings open from the account row.
- [MemoryWiki](apps/desktop/src/screens/MemoryWiki.tsx) reads the local Brain
  and opens Dossier read-only. General fact editing with Undo is not
  complete. Do not enable a mock editing path as a substitute.
- [Provider setup](apps/desktop/src/components/ProviderSetup.tsx) and the
  [provider catalog adapter](apps/electron/src/data/providerCatalog.ts) use
  engine-reported installation, authentication, model, and capability state.
  Do not hardcode provider counts, model lists, or supported controls.
- [GitCard](apps/desktop/src/components/GitCard.tsx) and the
  [Git backend](crates/arca-harnessd/src/desktop_chat/git.rs) implement status,
  selected-file commits, push, pull, local branch switching, and pull-request actions.
  Pull and switch call the engine's `vcs.pull` and `vcs.switchRef`; they never stash or force. Use temporary
  repositories and fake services in tests; do not push to a real remote as
  a smoke check.
- [Talk](apps/desktop/src/components/talk/useTalk.ts) uses local speech
  recognition and system speech synthesis. Conversational replies use the
  [native Codex helper](apps/talk-model/src/main.rs) or a warm
  [Claude CLI session](crates/arca-harnessd/src/desktop_chat/talk/claude.rs)
  with verified first-party subscription OAuth. Both run without tools.
  Project-work requests use ordinary project chat. Response generation remains remote; do not claim fully offline operation.
- Use the existing typography and design assets. Use persisted product
  settings for switchable behavior, not environment flags.

## Development and focused checks

Run commands from `apps/desktop/`. Use the pins in
[package.json](package.json), [.node-version](.node-version), and
[rust-toolchain.toml](rust-toolchain.toml). The separate upstream engine build
has different toolchain requirements; read its script before running it.

```sh
pnpm install --frozen-lockfile
pnpm --filter @arca/electron dev
```

The development command starts Vite and Electron. Backend operations require
an isolated configured daemon. It does not build or stage bundled resources.

For shared UI and Electron changes:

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

For Rust changes, run the affected crate tests first. The workspace checks are:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
cargo build --locked -p arca-harnessd
```

The relay continuity test is separate from the Rust workspace checks. From
`apps/desktop/relay/`, run `npm ci`, `npm run pretest` to build the daemon with
`relay-e2e`, then `node --test continuity.test.mjs`. It uses a synthetic engine,
identity service, and push delivery on loopback.

The [Talk model helper](apps/talk-model/Cargo.toml) has its own Cargo workspace
and is not covered by `cargo test --workspace` above. For helper changes, run:

```sh
cargo test --locked --manifest-path apps/talk-model/Cargo.toml
```

The shared Markdown package has focused checks:

```sh
pnpm --filter @arca/markdown typecheck
pnpm --filter @arca/markdown lint
pnpm --filter @arca/markdown test
```

Never edit `apps/desktop/src/bindings.ts` by hand. If a change affects a
retained Tauri binding, `pnpm --filter @arca/desktop bindings` regenerates it.
`bindings:check` compares the generated file with `HEAD`, so commit the
regenerated output with signature changes before running that check.

## Electron packaging constraints

The package scripts are defined in [apps/electron/package.json](apps/electron/package.json).
`pnpm --filter @arca/electron build` builds the renderer and main process and
then invokes Electron Builder. It requires staged native resources; it is not
a clean-checkout release recipe.

- [build-engine.sh](apps/electron/scripts/build-engine.sh) builds the pinned
  upstream T3 engine and applies the Git-card and tool-free text patches.
  Use its revision and toolchain checks as the source of truth.
- [build-whisper.sh](apps/electron/scripts/build-whisper.sh) builds the local
  speech executables.
- [electron-builder.yml](apps/electron/electron-builder.yml) expects the
  daemon in `apps/electron/resources/harnessd/arca-harnessd`.
  [copy-engine.mjs](apps/electron/scripts/copy-engine.mjs) checks staged
  engine and speech resources, compiles the system-voice helper, and builds
  and stages `arca-talk-model` beside the daemon.
- Both release targets and the native staging hook require macOS arm64.
  Use [release-mac.sh](apps/electron/scripts/release-mac.sh) through
  `pnpm --filter @arca/electron dist` for a full release build.
- Follow the [signed release qualification runbook](docs/macos-release-qualification.md).
  A local ad hoc package does not establish distribution signing, notarization,
  runtime readiness, or Swift retirement readiness.

The existing [gate.sh](scripts/gate.sh), invoked by `pnpm gate`, still builds
Tauri e2e and release bundles. Do not use it as the Electron release gate or
extend Tauri packaging. The retained checks are historical verification tools.

## Verification boundaries

Workers use separate worktrees, stay within assigned paths, and run focused
checks. The integrator runs relevant cross-product checks on the combined
changes. Report failures with the exact command and log location.

Use temporary directories, fake services, and synthetic recordings. Do not
copy credentials, personal recordings, calendar data, or product state into
test inputs. Do not run real account, provider, recording, or external-write
operations without explicit authorization.

Separate automated results from packaged-app checks. A build or merged change
does not prove sign-in, Talk, capture, provider setup, Git actions, or account
isolation works in a packaged app. Record what was actually exercised and
what remains unverified.

Drive the installed app with `apps/electron/scripts/installed-app.mjs`, not
with screen-level tools that click, type, or activate Arca. It relaunches Arca
in the background with a loopback DevTools port and acts through the Chrome
DevTools Protocol, so the person at the Mac keeps their focus and front app.
Run `stop` afterwards to relaunch Arca without the port.
