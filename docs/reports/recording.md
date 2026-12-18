# 녹음이 사용자 정지 전에 끊기지 않게 (fix/never-stop-recording)

## 결론
- 사용자가 멈추기 전에 녹음 세션이 끝나는 코드 경로를 막았다. 남은 종료 경로는 사용자의 정지(버튼, 다이나믹 아일랜드, Shortcuts `arca://stop`)뿐이다.
- 마이크 복구를 포기해도(`.stopped`) 세션을 닫지 않는다. 지금까지 녹음한 파일을 닫아 보관하고, 같은 세션 폴더의 `part-N/`에 새 캡처를 연다. 재시도에는 횟수 제한이 없다. 백오프는 0.5초에서 시작해 최대 30초이고, 앱 활성화·인터럽션 종료·라우트 변경·미디어 서비스 리셋 때는 바로 다시 시도한다. 정지하면 파트들을 한 파일로 합친다.
- 앱이 죽어도 다음 실행 때 같은 세션을 바로 이어서 녹음한다. 묻지 않는다.
- 패키지 단위 테스트 177개가 전부 통과했다(새 테스트 5개 포함). iOS·macOS 컴파일은 맥미니에서 통과했다.
- **TestFlight 업로드는 하지 못했다.** 맥미니에서는 iOS 아카이브를 만들 수 없다(아래 "안 된 것"). 맥북은 오프라인이다.

## 녹음이 스스로 끝나던 경로와 막은 방법

| # | 경로 | 이전 동작 | 지금 |
|---|---|---|---|
| 1 | `MicCapture.retryRecovery`: 복구 20회 실패 → `.stopped` → `RecordingCoordinator.applyHealth` → `onCaptureLost` → `AppServices.stopRecording()` | 녹음 종료, 회의록 처리 시작 | `onCaptureLost`를 삭제했다. 새 `ContinuousCapture`가 `.stopped`를 받으면 해당 파트만 닫고 새 파트로 무기한 재시작한다. 앱에는 `.interrupted("녹음이 잠깐 멈췄어요 — 다시 붙이는 중…")`만 전달된다. |
| 2 | 복구 예산이 백그라운드에서 다 소진됨(전화 20분 이상, `.ended` 인터럽션이 오지 않음) | 위 1번과 같다 | 위와 같다. `didBecomeActive`, 인터럽션 종료, 라우트 변경, `mediaServicesWereReset` 때 즉시 재시도한다. |
| 3 | 다른 앱의 오디오 재생(영상, 음성메시지, 음악) | non-mixable 세션이라 인터럽트되어 녹음이 조용히 멈춤 → 복구 실패 시 1번으로 이어짐 | `AVAudioSession` 옵션에 `.mixWithOthers`를 추가했다. 전화는 여전히 인터럽트하지만 종료 후 자동으로 재개한다. |
| 4 | 앱 강제종료·크래시·jetsam | 다음 실행 때 OrphanRecovery가 `.recording` 행을 `.ready`로 바꿔 녹음 종료 | 시작할 때 `recordingInProgressDirectory`(UserDefaults)를 기록하고, 다음 실행 때 `AppServices.resumeKilledRecording`이 같은 행과 같은 폴더로 `coordinator.resume`을 바로 호출한다. 시계는 원래 시작 시각부터 이어지고, 실시간 받아쓰기 타임스탬프는 이미 녹음된 길이만큼 밀어 붙인다. 이 처리가 OrphanRecovery보다 먼저 실행돼서 그 행을 닫지 않는다. |
| 5 | Live Activity 만료(약 8시간, iOS가 종료) | 녹음은 계속되지만 아일랜드가 죽은 Activity를 계속 업데이트 | 종료되거나 해제된 Activity를 놓고 다음 업데이트나 포그라운드 때 새로 요청한다. 녹음 중이면 녹음 상태로 다시 띄운다. 녹음 자체는 이와 무관하다. |
| 6 | 정지 처리 중 타임아웃(`stop` 20초, 감시 40초 → `forceReset`) | 사용자가 정지한 뒤에만 실행되지만, 파트 병합이 길면 강제 리셋될 수 있음 | 각각 60초와 90초로 늘렸다. 사용자 정지 경로에만 해당한다. |
| 7 | 시간·용량 상한 | 코드에 없다(확인함) | 해당 없음. 디스크가 가득 차도 녹음을 끝내지 않고 경고만 한다(기존 동작). |
| 8 | 메모리 경고 | 녹음 관련 핸들러 없음(확인함) | 해당 없음. jetsam으로 죽으면 4번으로 이어 녹음한다. |
| 9 | 백그라운드 만료 | `UIBackgroundModes: [audio, fetch]` 유지(확인함). 오디오 엔진이 돌면 중단되지 않음 | 엔진이 멈춘 동안 iOS가 앱을 정지시킬 수 있다. 이때는 2번(앱 활성화 시 즉시 재시도)과 아래 알림으로 대응한다. |

사용자 정지 경로(유일하게 남은 종료): `RootView`의 `arca://stop`, `HomeView` 녹음 버튼, `NotchView`/`FloatingCompanion`(mac), 다이나믹 아일랜드 `ArcaToggleRecordingIntent`, `RecordView`의 정지 버튼.

## 끊긴 동안 보이는 표시
- 다이나믹 아일랜드와 잠금화면: "잠깐 멈춤 — 다시 붙이는 중", 확장하면 "녹음이 잠깐 멈췄어요 — 다시 붙이는 중"(`isPaused`). 다시 붙으면 "듣고 있어요"로 돌아온다.
- 알림: 끊김이 8초 이상 이어지면 "녹음이 잠깐 멈췄어요 / 다시 붙이는 중이에요. 지금까지 녹음은 저장돼 있어요." 앱 안 타이머가 아니라 시스템 트리거로 예약하므로 앱이 정지돼도 뜬다. 다시 붙거나 사용자가 정지하면 취소·삭제된다.
- 앱 안 녹음 화면: 기존 `captureHealth` 배너가 같은 문구를 보여준다.

## 원인 추적
- 녹음을 정지할 때 해당 녹음 시간대의 `capture:`·`record` 트레이스 줄만 골라 arca-brain `traces/<iphone|mac>/<세션ID>.log`로 올린다(RelaySync 릴레이를 쓰고, 릴레이가 설정되지 않은 기기에서는 건너뛴다).
- 개인정보: 트레이스에는 받아쓴 내용이 들어가지 않는다. 장치 이름처럼 따옴표로 감싼 값(예: "OO의 AirPods")은 업로드 전에 `'…'`로 가린다.
- 새 트레이스 줄: `continuous: part N capturing…`, `part N lost (...) — closing it, restarting`, `restart attempt N failed — <error>`, `reattached after N failed attempt(s)`, `parts: consolidated…`, `record: resuming killed recording…`.

## 테스트
`xcodebuild test -scheme ArcaVoiceKit -destination platform=macOS` 결과: **177 tests / 38 suites 통과**.

새로 추가한 `ContinuousCaptureTests`:
- `givingUpOnTheMicRestartsIntoTheSameRecording`: `.stopped`가 두 번 와도 세션이 살아 있고 `part-1`과 `part-2`로 재시작한다. 정지하면 `microphone.caf` 한 파일에 3초가 순서대로 합쳐지고 파트 폴더는 지워진다.
- `healthNeverReportsStoppedAndOnlyFinishesOnUserStop`: 앱에 `.stopped`가 전달되지 않는다. health 스트림은 사용자 `stop()`에서만 끝난다.
- `keepsRetryingFarPastTheOldBudget`: 60번 연속 실패(예전 예산 20회의 3배) 뒤에도 재시도해서 붙는다. 실패한 시도는 빈 파트 폴더를 남기지 않는다.
- `resumeAfterAKillAppendsToTheSameSession`: 죽은 실행이 남긴 2초 뒤에 같은 세션의 `part-1`로 이어 붙는다. 첫 버퍼 타임스탬프는 2초이고, 합친 파일은 3초다.
- `retryDelayBacksOffToThirtySeconds`: 백오프가 0.5초, 1초, … 30초에서 멈춘다.

빌드:
- macOS 앱: BUILD SUCCEEDED.
- iOS 앱(`-sdk iphoneos`): Swift 133개 파일 컴파일과 링크까지 BUILD SUCCEEDED. 단, 아래 이유로 에셋 카탈로그를 빼고 검증용으로만 빌드했다.

## 안 된 것
- **TestFlight 빌드 없음.** 맥미니의 Xcode 26.6은 `generic/platform=iOS`를 "iOS 26.5 is not installed"라며 거부한다. `-sdk iphoneos`로 우회해도 actool(에셋 카탈로그)이 "No available simulator runtimes for platform iphonesimulator"로 실패한다. 이걸 풀려면 iOS 플랫폼이나 런타임을 받아야 하는데, 브리프에서 금지했으므로 받지 않았다. 맥북(`the-zone-pro-16`, 100.75.0.125)은 Tailscale에서 오프라인이다(마지막 접속 14:10경). 맥북이 켜지면 `ios-app-testflight-release` 스킬 5단계(맥북 rsync → xcodegen → archive → export upload)로 이 브랜치를 그대로 올리면 된다.
- 실기기 검증 없음. 확인할 항목: ① 녹음 중 전화를 받고 끊었을 때 이어지는지, ② 녹음 중 다른 앱에서 영상을 재생해도 계속되는지, ③ 녹음 중 앱을 강제종료하고 다시 열면 같은 세션으로 이어지는지, ④ 정지 후 회의록에 파트가 하나로 합쳐졌는지.
- 앱 타깃(RecordingCoordinator/AppServices)에는 테스트 타깃이 없다. "사용자 정지만 세션을 닫는다"는 캡처 계층(`ContinuousCapture`)에서 테스트했고, 앱 계층은 코드에서 `onCaptureLost` 경로를 삭제한 것으로 보장한다.
- 알려진 한계(코드에 `ponytail:`로 표시):
  - 죽은 녹음은 24시간 안에 다시 열 때만 자동으로 이어 녹음한다. 그보다 오래되면 기존처럼 회의록 처리로 넘어간다.
  - 파트 병합 도중 "교체 직후·파트 삭제 직전"에 죽으면 다음 병합에서 그 파트가 한 번 더 붙을 수 있다.
- Watch 타깃은 빌드에서 뺐다. 맥미니에 watchOS 빌드 환경이 없고, 임베드 충돌("Multiple commands produce ARCA.app")도 있다. 커밋된 `project.yml`은 건드리지 않았고, `/tmp` 사본에서만 뺐다.
