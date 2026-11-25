---
name: verify
description: arca-app의 Apple 앱(apps/arca)을 실제로 빌드·실행해 PR 변경을 증명한다. 스위프트 테스트, macOS/iOS 빌드, 핵심 화면 스샷이 필요할 때 사용.
---

# verify — arca-app

대상은 `apps/arca/` (Swift 6 / SwiftUI). 루트 Next.js 대시보드는 `npm run lint && npm run build`로 따로 본다. 모든 명령은 저장소 루트 기준.

## Launch (순서대로, 하나라도 실패하면 거기서 멈추고 보고)
1. 프로젝트 생성: `cd apps/arca && xcodegen generate` (`project.yml`이 원본. xcodeproj 차이가 생기면 같이 커밋)
2. 단위 테스트: `cd apps/arca/Packages/ArcaVoiceKit && swift test` 그리고 `cd ../ArcaMaxKit && swift test` (`.mq.toml`의 test와 동일)
3. macOS 빌드: `cd apps/arca && xcodebuild -project ARCA.xcodeproj -scheme ARCA -destination 'platform=macOS,arch=arm64' -derivedDataPath /tmp/arca-verify/dd-mac CODE_SIGNING_ALLOWED=NO build`
4. iOS 빌드: `xcodebuild -project ARCA.xcodeproj -scheme ARCA -destination 'generic/platform=iOS' -derivedDataPath /tmp/arca-verify/dd-ios CODE_SIGNING_ALLOWED=NO build`
5. UI를 건드렸다면 아래 Drive로 스샷.

## Doctor (읽기 전용)
- `xcodebuild -version`, `xcodegen --version`, `xcrun simctl list devices booted` — 이미 켜진 시뮬레이터가 있으면 그것을 재사용하고 새로 만들지 않는다.
- `git status --short apps/arca` — 의도하지 않은 생성물 변경이 없는지.

## Drive (핵심 화면 스샷)
- **시뮬레이터는 1대만.** 기존 `scripts/sim-proof.sh`는 UDID가 고정(iPhone 17 Pro)이다. 없으면 `xcrun simctl list devices available`에서 1대를 골라 쓴다.
- iOS: 빌드한 `ARCA.app`을 `xcrun simctl install <udid> …/Build/Products/Debug-iphonesimulator/ARCA.app` → `xcrun simctl launch <udid> com.thezone.arca.voice` → 화면이 뜰 때까지 대기 → `xcrun simctl io <udid> screenshot <경로>`.
- macOS: `…/dd-mac/Build/Products/Debug/ARCA.app`을 `open -n`으로 실행 → `screencapture -x -l <windowid> <경로>`.
- 변경된 화면과 인접한 핵심 화면(홈/녹음 목록, 전사 상세)을 최소 각 1장. 전사 화면이면 화자 Me/Other 중복이 없는지 눈으로 확인한다.
- 자동 UI 테스트가 있으면 우선: `xcodebuild test -project ARCA.xcodeproj -scheme ArcaSidebarUITests -destination 'platform=macOS'`.

## Evidence
- 스샷·로그는 `/tmp/arca-verify/<브랜치>/` 아래에 저장하고 PR 본문에 경로(가능하면 첨부)와 실행한 명령·결과를 적는다. 실행하지 않은 단계는 "미실행"으로 쓴다.
- 실제 앱 경로로 검증한다. 내부 setter나 테스트 전용 진입점으로 화면을 만들지 않는다.
- 스샷에 개인 전사·토큰·이메일이 보이면 안 된다 (REVIEW.md 4번).

## Cleanup
- 이 작업이 부팅한 시뮬레이터만 `xcrun simctl shutdown <udid>`. 이름이나 프로세스명으로 일괄 kill 금지.
- 띄운 macOS 앱은 시작한 PID만 종료. 스샷/로그(Evidence)는 지우지 않는다.
