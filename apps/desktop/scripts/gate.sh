#!/bin/sh
set -eu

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
