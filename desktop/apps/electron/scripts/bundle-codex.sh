#!/bin/bash
# Use the official Apple Silicon release pinned by the bundled engine.
set -euo pipefail
destination="$1"
scratch="$(mktemp -d)"
trap 'rm -rf "$scratch"' EXIT
version=rust-v0.166.0
archive=codex-package-aarch64-apple-darwin.tar.gz
download() {
  /usr/bin/curl --fail --location --silent --show-error --retry 2 --max-time 180 "$1" -o "$scratch/$2"
  printf '%s  %s\n' "$3" "$scratch/$2" | /usr/bin/shasum -a 256 -c -
}

download "https://github.com/openai/codex/releases/download/$version/$archive" "$archive" \
  55a440cb579f970abe7c79ab181e54b0ea4c419be99f333bbd868eebac9c21f0
for license in LICENSE NOTICE; do
  case "$license" in
    LICENSE) sha=d17f227e4df5da1600391338865ce0f3055211760a36688f816941d58232d8dc ;;
    NOTICE) sha=9d71575ecfd9a843fc1677b0efb08053c6ba9fd686a0de1a6f5382fd3c220915 ;;
  esac
  download "https://raw.githubusercontent.com/openai/codex/$version/$license" "$license" "$sha"
done

mkdir -p "$destination"
# Include the adjacent process hosts and ripgrep used by Codex project tools.
tar -xzf "$scratch/$archive" -C "$destination" bin codex-path codex-package.json
install -m644 "$scratch/LICENSE" "$scratch/NOTICE" "$destination"
