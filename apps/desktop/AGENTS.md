# Arca desktop

Run commands from `apps/desktop`. Paths below are relative to this workspace. See the [repository guide](../../AGENTS.md) for shared rules.

## Where changes belong

- [apps/electron](apps/electron/) owns the Mac host, preload, native adapters, and packaging. [apps/desktop/src](apps/desktop/src/) is the active React UI. The Tauri host is frozen.
- [crates](crates/) contains the Rust services. Keep native access behind the existing host and daemon interfaces. Read provider capabilities from the [catalog adapter](apps/electron/src/data/providerCatalog.ts).
- [packages/markdown](packages/markdown/) is shared. Its [contract tests](packages/markdown/tests/contract.test.ts) use checked-in fixtures. Preserve the original input when correcting a rendering bug.
- Regenerate [bindings.ts](apps/desktop/src/bindings.ts) with `pnpm --filter @arca/desktop bindings` when a binding changes. Do not edit it by hand.

## Development and checks

Use the versions in [package.json](package.json), [.node-version](.node-version), and [rust-toolchain.toml](rust-toolchain.toml). Run `pnpm install --frozen-lockfile` here.

`pnpm --filter @arca/electron dev` uses a [configured daemon](crates/arca-harnessd/README.md). The packaged app normally starts private chat with bundled T3. An explicit `ARCA_HARNESSD_CONFIG` selects the configured path. Test features such as Agent Sessions in the [packaged runtime](apps/electron/src/main.ts) that provides them.

Choose the checks for your change:

| Area | Commands |
| --- | --- |
| React UI | `pnpm --filter @arca/desktop typecheck`, `pnpm --filter @arca/desktop lint`, `pnpm --filter @arca/desktop test` |
| Electron | `pnpm --filter @arca/electron typecheck`, `pnpm --filter @arca/electron lint`, `pnpm --filter @arca/electron test` |
| Markdown | `pnpm --filter @arca/markdown test` |
| Rust | `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets --locked -- -D warnings`, then test the affected crate, e.g. `cargo test --locked -p arca-harnessd` |
| Talk helper (separate workspace) | `cargo test --locked --manifest-path apps/talk-model/Cargo.toml` |
| Phone relay | `npm --prefix relay ci`, then `npm --prefix relay test` |

Run `pnpm --filter @arca/electron build:renderer` and `pnpm --filter @arca/electron build:main` to check both sides of the Electron build. For installed-app checks, use the [background driver](apps/electron/scripts/installed-app.mjs) and run its `stop` command afterward.

## Packaging

The [Mac release script](apps/electron/scripts/release-mac.sh) stages the native resources, including the daemon, speech tools, and bundled engine. It can sign and submit artifacts for notarization. Follow the [release guide](docs/macos-release-qualification.md) for distribution. `pnpm gate` builds the legacy Tauri app and cannot qualify an Electron release.
