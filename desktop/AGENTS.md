# Arca desktop

`desktop/` is the Rust and pnpm workspace for Arca, a Tauri v2 desktop app
with a React UI. Do not change Swift or the root web dashboard to implement
an ordinary desktop feature. The [porting plan](../docs/rust-rewrite/porting-plan.md)
defines the phase gates and the contracts carried over from the Swift app.

## Toolchain and decisions taken for P0

- Rust 1.98.0 with rustfmt and Clippy, Node 26.5.0, pnpm 9.15.9, and
  Xcode 26.5. Run Cargo from `desktop/` so rustup uses the workspace pin.
  Use the workspace's Tauri CLI through pnpm, not a global `cargo tauri`.
- Product and main window title: "Arca". Release bundle identifier:
  `com.thezone.arca.desktop`. Minimum macOS: 15.0.
- E2E bundle identifier: `com.thezone.arca.desktop.e2e`. It lives under
  `target/e2e`, enables the compiled `e2e` Cargo feature, and is never shipped.
  Its explicit config overlay selects a separate window capability and front end.
- `arca-desktop` is reserved as a URL scheme but is not registered in P0.
- Use the shipping tokens from
  `apps/arca/ArcaVoice/DesignSystem/ArcaTheme.swift`. Use the existing OFL
  Plus Jakarta Sans and Pretendard assets, with Pretendard for Hangul.
- P1 sign-in uses the existing browser flow `flow=device`. It makes no server
  changes. Do not use real accounts, recordings, or credentials in tests.
- Use product settings for switchable product behavior, not environment flags.

## Ownership

| Path | Responsibility |
| --- | --- |
| `crates/arca-core` | Core application rules and service clients |
| `crates/arca-store` | Device-local storage and SQLite migrations |
| `crates/arca-audio` | Device-local capture and audio processing |
| `packages/markdown` | Markdown parser, source maps and projections, and React renderer |
| `tools/markdown-golden` | Swift baseline exporter using the unmodified shipping parser |
| `fixtures/markdown` | Markdown contract inputs, outputs, and baseline |
| `apps/desktop` | React UI, generated IPC bindings, Tauri host, and e2e tests |

Workers make changes in separate worktrees, stay within their assigned paths,
and run only the focused checks assigned to them. The integrator runs the
workspace-wide and packaged gates, plus the unchanged root web and Swift gates.
Report the exact failing command and log to the worker who owns that slice.
Run full Tauri builds under `/usr/bin/lockf -k /tmp/arca-desktop-build.lock`.
Never copy secrets, real recordings, or product state into build or test inputs.

## P0 desktop gates

Run `pnpm gate` from `desktop/` on the integrated branch on macOS. It runs:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets --locked -- -D warnings
cargo test --workspace --locked
pnpm install --frozen-lockfile
pnpm -r typecheck
pnpm -r lint
pnpm -r test
pnpm --filter @arca/desktop bindings:check

CARGO_TARGET_DIR="$PWD/target/e2e" /usr/bin/lockf -k /tmp/arca-desktop-build.lock \
  pnpm --filter @arca/desktop tauri build --features e2e --config src-tauri/tauri.e2e.conf.json --bundles app
pnpm --filter @arca/desktop e2e

/usr/bin/lockf -k /tmp/arca-desktop-build.lock pnpm --filter @arca/desktop tauri build --bundles app
pnpm --filter @arca/desktop check:release
pnpm --filter @arca/desktop check:release:leak-test
```

`pnpm --filter @arca/desktop bindings` regenerates `apps/desktop/src/bindings.ts`.
Never edit it by hand. The bindings check compares the regenerated file to
`HEAD`. Commit the regenerated file with signature changes before running it.

WebdriverIO uses `@wdio/tauri-service` 1.5.1 with the embedded macOS provider.
Use an absolute `CARGO_TARGET_DIR`, since Tauri invokes Cargo from `src-tauri`.
The instrumented binary requires the WebdriverIO runner's local port to start.
The release check fails on findings and errors. The leak test requires specific
failures when a copied release capability grants WDIO and when `e2e` activates
test dependencies. It does not edit the release inputs or bundle.

## Other phase gates

The integrator runs the root web and Swift commands in the porting plan's
[local gates](../docs/rust-rewrite/porting-plan.md#34-local-gates). Manual Korean
IME checks must use the packaged WebView, not WebDriver's synthetic keys.

From `desktop/` for the P1 Markdown contract:

```sh
swiftc -O ../apps/arca/ArcaVoice/Features/Shared/MarkdownParsing.swift tools/markdown-golden/main.swift -o target/markdown-golden
target/markdown-golden --dump fixtures/markdown/baseline
git diff --exit-code -- fixtures/markdown/baseline
pnpm --filter @arca/markdown test
```
