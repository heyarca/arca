#!/bin/bash
# On macOS: verify.sh /path/to/release/arca-harnessd
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
repo="$(cd "$here/../../../../.." && pwd)"
app="$repo/apps/arca"
tmp="$(mktemp -d)"
trap 'rm -rf "$tmp"' EXIT
# Run the iOS algorithm on the host's real, disk-backed SwiftData runtime.
# Only remove the app module/platform wrapper for standalone compilation.
sed -e '/^#if os(iOS)$/d' -e '/^#endif$/d' -e '/^import ArcaVoiceKit$/d' \
  "$app/ArcaVoice/Features/Chat/ChatLibrarySync.swift" > "$tmp/ChatLibrarySync.swift"
{ echo 'import Foundation'; echo 'import SwiftData'; sed -n '/^public final class ChatLogEntry {/,/^}/p' \
  "$app/Packages/ArcaVoiceKit/Sources/Store/TaskModels.swift" | sed '1i\
@Model
'; } > "$tmp/Model.swift"
xcrun swiftc -swift-version 6 -parse-as-library -o "$tmp/phone" "$tmp/"*.swift \
  "$app/ArcaVoice/Features/Chat/PhoneChatStorage.swift" "$here/PhoneFixture.swift"
python3 "$here/fixture.py" "$1" "$tmp/phone"
