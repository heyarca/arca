#!/bin/sh
# Build on Apple Silicon. Embed the Metal library and statically link ggml so
# the installed app needs neither Homebrew nor a compiler.
set -eu
dest="$(cd "$(dirname "$0")/.." && pwd)/resources/whisper"
build="$(mktemp -d)"
trap 'rm -rf "$build"' EXIT
git clone --depth 1 --branch v1.9.0 https://github.com/ggml-org/whisper.cpp "$build/src"
test "$(git -C "$build/src" rev-parse HEAD)" = 86c40c3bd6fc86f1187fb751d111b49e0fc18e84
cmake -S "$build/src" -B "$build/out" -DBUILD_SHARED_LIBS=OFF -DGGML_METAL_EMBED_LIBRARY=ON -DWHISPER_BUILD_TESTS=OFF -DWHISPER_BUILD_SERVER=OFF -DCMAKE_OSX_DEPLOYMENT_TARGET=15.0
cmake --build "$build/out" --target whisper-cli --parallel 3
mkdir -p "$dest"
install -m755 "$build/out/bin/whisper-cli" "$dest/whisper-cli"
install -m644 "$build/src/LICENSE" "$dest/LICENSE"
