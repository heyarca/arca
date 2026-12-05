#!/bin/bash
# Run on an arm64 Mac with the pinned Node/pnpm toolchain and Cargo.
set -euo pipefail
scripts="$(cd "$(dirname "$0")" && pwd)"
pin="$(node "$scripts/engine-patch-set.mjs" pin)"
fingerprint="$(node "$scripts/engine-patch-set.mjs" fingerprint)"
[[ "$(uname -sm)" == "Darwin arm64" ]]
[[ "$(node --version)" == "v26.13.1" && "$(pnpm --version)" == "12.14.0" ]]
resources="$(cd "$(dirname "$0")/../resources" && pwd)"
scratch="$(mktemp -d)"
staged="$(mktemp -d "$resources/.engine-XXXXXX")"
trap 'rm -rf "$scratch" "$staged"' EXIT
git -C "$scratch" init -q
git -C "$scratch" fetch -q --depth=1 https://github.com/pingdotgg/t3code.git "$pin"
git -C "$scratch" checkout -q --detach FETCH_HEAD
[[ "$(git -C "$scratch" rev-parse HEAD)" == "$pin" ]]
patches="$(node "$scripts/engine-patch-set.mjs" patches)"
while IFS= read -r patch; do
  git -C "$scratch" apply "$scripts/$patch"
done <<< "$patches"
cd "$scratch"
# cli.ts build-exe spawns bare `vp pack`; expose the workspace bin dir for direct node invocations.
export PATH="$PWD/node_modules/.bin:$PATH"
pnpm --config.engine-strict=false install --frozen-lockfile
pnpm -C apps/server test src/git/GitManager.test.ts -t "keeps unselected changes staged after a partial commit"
pnpm -C apps/server test src/textGeneration/ToollessTurn.test.ts
pnpm -C apps/server test src/provider/ProviderRegistry.test.ts -t "uses the effective CLI endpoint"
pnpm -C apps/server test src/orchestration-v2/Adapters/CodexAdapterV2.test.ts -t "keeps ordinary Arca implementation work"
pnpm -C packages/shared exec vp test run src/nodeSqliteClient.test.ts
pnpm -C apps/server test src/checkpointing/CheckpointStore.test.ts -t "retains changes made between chat turns"
pnpm exec vp run --filter t3 build
node apps/server/scripts/cli.ts build-exe
cargo build --locked --release --manifest-path native/resource-monitor/Cargo.toml
mkdir -p apps/server/dist/resource-monitor
cp native/resource-monitor/target/release/t3-resource-monitor apps/server/dist/resource-monitor/
node scripts/build-cli-archive.ts --platform mac --arch arm64 --version 0.1.12 --output-dir "$scratch/archive"
tar xzf "$scratch/archive/t3-0.1.12-darwin-arm64.tar.gz" --strip-components=1 -C "$staged"
cp apps/server/dist-exe/modules/*.mjs "$staged/"
cp LICENSE "$staged/"
[[ "$(node "$scripts/engine-patch-set.mjs" fingerprint)" == "$fingerprint" ]]
echo "$fingerprint" > "$staged/ARCA_PATCH_SET"
echo "$pin" > "$staged/REVISION"
printf '1\n' > "$staged/ARCA_GIT_CARD"
printf '2\n' > "$staged/ARCA_TOOLLESS"
printf '1\n' > "$staged/ARCA_CODEX_FOLLOW_THROUGH"
printf '1\n' > "$staged/ARCA_UNDO_TURN_START"
test -x "$staged/t3"
test -s "$staged/binMain.mjs"
test -f "$staged/node_modules/node-pty/package.json"
rm -rf "$resources/engine"
mv "$staged" "$resources/engine"
