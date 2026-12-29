#!/bin/bash
# Run on Apple Silicon with Xcode, Cargo, pnpm and CMake.
set -euo pipefail
cd "$(dirname "$0")/.."
[[ "$(uname -sm)" == "Darwin arm64" ]]
if [[ -n "$(git status --porcelain)" ]]; then
  echo "Build the release from a clean checkout so the embedded commit identifies its source." >&2
  exit 1
fi
export PATH="$PATH:$HOME/.cargo/bin:/opt/homebrew/bin"
export CARGO_BUILD_JOBS="${CARGO_BUILD_JOBS:-4}"
workspace="$(cd ../.. && pwd)"
out="$workspace/../../out"
pnpm -C "$workspace" install --frozen-lockfile

if [[ -n "${ARCA_ENGINE_DIR:-}" ]]; then
  engine="$(cd "$ARCA_ENGINE_DIR" && pwd)"
  node scripts/engine-patch-set.mjs check "$engine"
elif node scripts/engine-patch-set.mjs check resources/engine 2>/dev/null; then
  engine="$PWD/resources/engine"
else
  # The upstream engine pins its own Node and pnpm versions.
  engine_builder="$PWD/scripts/build-engine.sh"
  (cd "${TMPDIR:-/tmp}" && npm exec --yes --package=node@26.13.1 --package=pnpm@12.14.0 -- bash "$engine_builder")
  engine="$PWD/resources/engine"
fi
export ARCA_ENGINE_DIR="$engine"
decoder=resources/whisper/talk-decoder
if [[ ! -x resources/whisper/whisper-cli || ! -x "$decoder" ||
      scripts/build-whisper.sh -nt "$decoder" || scripts/talk-decoder/CMakeLists.txt -nt "$decoder" ||
      scripts/talk-decoder/main.cpp -nt "$decoder" ]]; then
  sh scripts/build-whisper.sh
fi
cargo build --release --locked --manifest-path "$workspace/Cargo.toml" --target-dir "$workspace/target" -p arca-harnessd
install -m755 "$workspace/target/release/arca-harnessd" resources/harnessd/arca-harnessd
# Arca in the notch: the Swift helper and the character art it draws. electron-builder signs it with the app.
swift build -c release --package-path "$workspace/apps/notch"
# The proof-only button press is compiled out of release builds: its switch must not be in the binary.
if strings "$workspace/apps/notch/.build/release/arca-notch" | grep -q ARCA_NOTCH_PROOF; then
  echo "release arca-notch still contains the proof hook" >&2; exit 1
fi
mkdir -p resources/notch
install -m755 "$workspace/apps/notch/.build/release/arca-notch" resources/notch/arca-notch
install -m644 "$workspace/apps/desktop/src/assets/character/arca-character-body.png" resources/notch/arca-character-body.png
pnpm build:renderer
pnpm build:main

stage="$(mktemp -d)"
trap 'rm -rf "$stage"' EXIT
options=(-c.mac.type=distribution)
notarize=false
identities="$(security find-identity -v -p codesigning)"
if [[ "$identities" == *'"Developer ID Application:'* ]]; then
  options+=(-c.forceCodeSigning=true)
  if [[ -n "${APPLE_KEYCHAIN_PROFILE:-}" ]]; then
    options+=(-c.mac.notarize=true -c.dmg.sign=true)
    notarize=true
  fi
else
  options+=(-c.mac.identity=-)
  echo "No Developer ID Application identity found. Building an ad hoc package for local use only." >&2
fi
pnpm exec electron-builder --mac --arm64 --publish never "-c.directories.output=$stage" "${options[@]}"
dmgs=("$stage"/*.dmg)
zips=("$stage"/*.zip)
[[ "${#dmgs[@]}" -eq 1 && "${#zips[@]}" -eq 1 ]]
artifacts=("${dmgs[0]}" "${zips[0]}" "$stage/latest-mac.yml")
for artifact in "${artifacts[@]}"; do test -s "$artifact"; done
if "$notarize"; then
  # Builder notarizes the app before archiving it, not the disk image itself.
  xcrun notarytool submit "${dmgs[0]}" --keychain-profile "$APPLE_KEYCHAIN_PROFILE" --wait
  xcrun stapler staple "${dmgs[0]}"
else
  echo "Artifacts are not notarized and must not be distributed." >&2
fi
mkdir -p "$out"
mv -f "${artifacts[@]}" "$out/"
