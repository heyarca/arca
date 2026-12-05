#!/bin/bash
# Run on Apple Silicon with Xcode, Cargo, pnpm and CMake.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ "$(uname -sm)" == "Darwin arm64" ]]
export PATH="$PATH:$HOME/.cargo/bin:/opt/homebrew/bin"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"
workspace="$(cd ../.. && pwd)"
out="$workspace/../out"
pnpm -C "$workspace" install --frozen-lockfile

if [[ -n "${ARCA_ENGINE_DIR:-}" ]]; then
  engine="$(cd "$ARCA_ENGINE_DIR" && pwd)"
elif [[ -s resources/engine/binMain.mjs && -f resources/engine/ARCA_TOOLLESS && "$(cat resources/engine/ARCA_TOOLLESS)" == 2 &&
        -f resources/engine/ARCA_CODEX_FOLLOW_THROUGH && "$(cat resources/engine/ARCA_CODEX_FOLLOW_THROUGH)" == 1 ]]; then
  engine="$PWD/resources/engine"
else
  # The upstream engine pins its own Node and pnpm versions.
  engine_builder="$PWD/scripts/build-engine.sh"
  (cd "${TMPDIR:-/tmp}" && npm exec --yes --package=node@26.13.1 --package=pnpm@12.14.0 -- bash "$engine_builder")
  engine="$PWD/resources/engine"
fi
export ARCA_ENGINE_DIR="$engine"
if [[ ! -x resources/whisper/whisper-cli || ! -x resources/whisper/talk-decoder ]]; then
  sh scripts/build-whisper.sh
fi
cargo build --release --locked --manifest-path "$workspace/Cargo.toml" --target-dir "$workspace/target" -p arca-harnessd
install -m755 "$workspace/target/release/arca-harnessd" resources/harnessd/arca-harnessd
# Arca in the notch: the Swift helper and the character art it draws. electron-builder signs it with the app.
swift build -c release --package-path "$workspace/apps/notch"
mkdir -p resources/notch
install -m755 "$workspace/apps/notch/.build/release/arca-notch" resources/notch/arca-notch
install -m644 "$workspace/apps/desktop/src/assets/character/arca-character-body.png" resources/notch/arca-character-body.png
pnpm build:renderer
pnpm build:main

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
options=(-c.mac.type=distribution)
if security find-identity -v -p codesigning | grep -q '"Developer ID Application:'; then
  options+=(-c.forceCodeSigning=true)
  if [[ -n "${APPLE_KEYCHAIN_PROFILE:-}" ]]; then
    options+=(-c.mac.notarize=true)
  fi
else
  options+=(-c.mac.identity=-)
fi
pnpm exec electron-builder --mac --arm64 --publish never "-c.directories.output=$stage" "${options[@]}"
mkdir -p "$out"
artifacts=("$stage"/*.dmg "$stage"/*.zip "$stage/latest-mac.yml")
for artifact in "${artifacts[@]}"; do test -s "$artifact"; done
mv -f "${artifacts[@]}" "$out/"
