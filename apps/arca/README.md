# ARCA

THE ZONE의 메인 앱. macOS + iOS + watchOS (SwiftUI 멀티플랫폼).
노트테이킹(Plaud/Granola 대항)에서 시작해 노치 상주 컴패니언·투두 위임(Toss)·ZONE 집중 모드까지.
(구 ArcaVoice — 내부 타깃명/번들ID는 호환성 위해 ArcaVoice/com.thezone.arca.voice 유지)

- **채널 분리 캡처**: 마이크(나) + 시스템 오디오(상대방) 분리 녹음 → 구조적 화자분리, 봇 없음
- **하이브리드 전사**: 녹음 중 온디바이스 실시간 자막 → 종료 후 고품질 최종 패스(무제한 화자분리)
- **Voice-print**: 회의를 거듭할수록 목소리로 사람을 알아봄
- **BYOK**: 내 Anthropic/OpenAI 키, 서버 없음, 로컬+iCloud

## Dev

```sh
brew install xcodegen        # 최초 1회
cd apps/arca
xcodegen generate            # ARCA.xcodeproj 생성
open ARCA.xcodeproj          # 또는 아래 CLI 빌드
xcodebuild -project ARCA.xcodeproj -scheme ArcaVoice -destination 'platform=macOS,arch=arm64' build
cd Packages/ArcaVoiceKit && swift test   # 코어 패키지 테스트
```

요구사항: Xcode 26+, macOS 26+.

설계 문서: [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md)

## GitHub sync in distribution builds

GitHub setup is optional. A build without the public GitHub App Client ID can
still run, but it cannot authorize or reconnect a GitHub account.

For a release intended to support GitHub sync, the release operator must:

1. Use the intended GitHub App with device flow enabled. Copy its public
   **Client ID**, not the numeric App ID, client secret, private key, or a token.
   The app needs repository Contents read/write access and must be installed
   for the selected private repository.
2. Pass `ARCA_GITHUB_APP_CLIENT_ID="$PUBLIC_CLIENT_ID"` as an `xcodebuild`
   build-setting argument when building or archiving, with `PUBLIC_CLIENT_ID`
   set to the exact public value. The same build setting can be supplied by
   the release Xcode configuration.
   The tracked [`autoship` build](scripts/autoship/build.sh) does not set this
   value or check it before uploading. Supply it through the operator's release
   configuration; do not assume a successful archive or upload means it was set.
3. Before uploading a GitHub-ready release, check the processed `Info.plist`
   of the **main app**, not the XcodeGen source, the archive's outer plist, or
   an extension. Set `APP_INFO` to one of these files:

   - iOS `.xcarchive`: `Products/Applications/ARCA.app/Info.plist` inside the archive.
   - macOS `.app`: `Contents/Info.plist` inside the app.
   - Exported `.ipa`: extract only `Payload/ARCA.app/Info.plist`, for example
     with `unzip -p "$IPA" 'Payload/ARCA.app/Info.plist' > "$APP_INFO"` into a
     temporary file. If the main app has a different name, use its actual path.

   ```sh
   /usr/bin/python3 - "$APP_INFO" "$PUBLIC_CLIENT_ID" <<'PY'
   import plistlib
   import sys

   path, expected = sys.argv[1:]
   if not expected or expected != expected.strip() or expected.startswith("$("):
       sys.exit("Set PUBLIC_CLIENT_ID to the expected public GitHub App Client ID.")
   with open(path, "rb") as source:
       actual = plistlib.load(source).get("ArcaGitHubAppClientID")
   if actual != expected:
       sys.exit("Missing or different ArcaGitHubAppClientID in the main app.")
   print("The main app has the expected GitHub App Client ID.")
   PY
   ```

   Run the archive check before export/upload for TestFlight workflows that
   upload directly. This check verifies packaging only. It does not verify
   GitHub App installation, device authorization, or two-device sync.
