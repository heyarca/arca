# ARCA Browser Engine v3

Mac에서는 사용자가 고른 Aside 프로필과 탭을 우선 연결한다. Aside를 쓸 수 없는 환경에는 ARCA의 WKWebView를 제공한다. 두 경로 모두 ARCA가 화면을 읽고, 실행할 동작을 하나씩 검사하고, 결과를 확인한다. 로그인·MFA·CAPTCHA·Cloudflare 확인 화면에서는 사용자가 같은 탭을 이어받는다.

## 1. Aside가 연결하는 브라우저

기본 headless Playwright 실행에서 새 컨텍스트를 만들면 평소 쓰던 브라우저 프로필과 분리된다. 로그인 상태를 담은 쿠키와 사이트 저장소가 비어 있으므로 사용자가 로그인하거나 사이트에서 추가 확인을 받아야 할 수 있다. Playwright도 headed 모드와 영구 컨텍스트를 지원한다. Aside는 이미 열린 Aside 브라우저와 사용자가 고른 프로필을 제어 대상으로 삼는다. 브라우저가 기존 TLS 스택과 설정으로 직접 사이트에 요청하며 ARCA는 쿠키를 추출하거나 브라우저 식별 정보를 바꿀 필요가 없다. 추가 인증이 걸리면 사용자가 원래 사이트 화면에서 처리한다.

| 이번에 확인한 근거 | 관찰 |
| --- | --- |
| `which aside`, `aside --version`, 앱 Info.plist, 프로세스 목록 | CLI `1.26.1126.1735`는 `~/.local/bin/aside`에서 `~/.aside/cli` 아래 ARM64 앱 번들로 연결된다. Aside Browser `1.0.1125.1`과 Aside Daemon이 실행 중이었다. Google Chrome은 별도 프로세스였다. `~/.aside`에서는 설치·런타임 메타데이터만 확인했다. |
| 번들의 `Libraries/AsideAgentManager/manifest.json`, `background.js`, `assets/browser-binding-*.js` | 내장 MV3 확장 `Aside Browsing Agent`에 `nativeMessaging`, `debugger` 권한이 있다. 백그라운드 코드에는 `chrome.runtime.connectNative`와 `chrome.debugger.getTargets` 호출이 있다. 조사한 Google Chrome 사용자 Native Messaging 경로에는 Aside 이름의 호스트 매니페스트가 없었다. |
| 번들의 `Libraries/AsideDaemon`과 `aside-daemon` | 바이너리에 `Target.attachToTarget`, `DOM.describeNode`, `Input.dispatchMouseEvent`, `Page.captureScreenshot` 문자열이 있다. 내장 확장의 Native Messaging 진입점과 데몬의 CDP 코드가 확인됐다. 개별 REPL 호출의 IPC 경로와 접근성 트리 생성 메서드는 이번 조사에서 추적하지 않았다. |
| `aside guide`, `aside guide repl`, `aside repl --help`, `aside mcp --help` | `listBrowserTabs()`와 `attachBrowserTab(targetId)`로 열린 Aside 탭을 연결한다. `snapshot(page, {interactive: true})`는 접근성 트리 형태의 `tree`와 `diff`를 반환한다. 가이드에 따르면 자식 프레임과 뷰포트 밖 요소도 포함된다. `e12`, `f1e1` 같은 가상 참조는 새 스냅샷마다 만료된다. |

`click @e12`는 ARCA 도구의 표기다. Aside 어댑터가 검증한 참조를 `page.locator('e12').click()`으로 바꾼다. 실행기는 대상이 준비되기를 기다리고 동작 뒤 새 스냅샷이나 diff에서 결과를 확인한다. 스크린샷은 레이아웃을 확인할 때 쓴다. 이전 로컬 조사에서 테스트 탭 두 개 중 지정한 탭만 바뀌는 흐름을 재현했다. 이번 조사는 설치본과 소스의 읽기 전용 점검으로 진행했다. 현재 설치본에서 개인 계정이나 인증 화면을 조작하는 시험은 하지 않았다.

CLI 가이드에는 REPL 작업의 incognito 설명과 기존 탭 연결 안내가 함께 있다. 따라서 선택한 일반 프로필의 탭에서 로그인 상태가 실제로 유지되는지 ARCA 배선에서 검증해야 한다. `Cursor Aside 지침` · `Claude Aside 지침`

## 2. 브라우저 선택과 실행

작업마다 `runID`를 발급한다. 연결이 열리면 백엔드, 로컬 프로필 식별자, 탭, 문서 세대와 origin을 고정한다. 사용자가 현재 탭을 지정한 경우에만 활성 탭을 기본 대상으로 삼는다. 후보가 여러 개면 ARCA에서 탭을 선택한다. Aside 연결이 첫 입력 전에 실패했고 WKWebView에서도 같은 작업을 시작할 수 있을 때 Tier B를 제시한다. Aside 프로필이 필요한 작업은 해당 연결을 복구하거나 사용자가 진행할 때까지 기다린다.

| | Tier A · Aside | Tier B · ARCA WKWebView |
| --- | --- | --- |
| 브라우저 | 사용자가 고른 Aside의 일반 프로필과 탭. 로그인이나 직접 입력이 필요하면 Aside 창으로 전환한다. | 기존 `WKWebsiteDataStore.default()`를 쓴다. 앱을 다시 열었을 때 세션이 유지되는지는 해당 사이트에서 확인한다. |
| 관찰 | 작업별로 `aside mcp --host local`의 stdio 세션을 유지한다. `tools/list`에서 `repl` 지원을 확인한 뒤 고정 템플릿으로 탭 연결, snapshot/diff, 필요 시 스크린샷을 요청한다. | `WKContentWorld` 격리 영역에 `window.__arca.snapshot()`을 주입한다. DOM에서 역할, 접근 가능한 이름, 표시·활성 상태, 링크 목적지의 origin, 폼·대화상자 소속을 읽어 참조 목록을 반환한다. |
| 실행 | ARCA가 대조한 ref 하나에 locator 동작을 실행한다. 실행 뒤 새 관찰을 받는다. | `callAsyncJavaScript`로 검증된 인자를 전달해 ref를 재확인하고 조작한다. 사용자 입력이 필요한 컨트롤은 직접 조작으로 넘긴다. |

첫 배포는 Aside의 공개 CLI/MCP에 연결한다. 번들의 내부 IPC에는 의존하지 않는다. 일반 Chrome을 추가할 때는 서명된 로컬 Native Messaging 호스트와 선택한 탭에 권한을 한정하는 확장을 별도 어댑터로 검토한다. 현 단계에는 별도 Chrome 확장 설치가 필요 없다.

Tier B의 첫 범위는 메인 프레임의 표준 컨트롤과 ARIA 역할이다. `aria-labelledby`, 연결된 `label`, `aria-label`, 버튼·링크 텍스트를 읽고 숨김·`inert`·비활성 상태를 구분한다. 비밀번호·OTP·결제 필드와 입력값은 모델 관찰에서 제외한다. 요소 수를 제한하면 `truncated`와 범위 지정 방법을 돌려준다. 지원 범위를 벗어나는 교차 출처 프레임, 닫힌 shadow root, canvas는 사용자에게 인계한다.

참조는 `(runID, tabID, documentEpoch, snapshotID, ref)`에 묶는다. 스냅샷, 탭 교체, 내비게이션, 컨트롤 교체가 참조를 만료시킨다. 실행 직전에 같은 문서에서 요소의 연결·활성 상태, 역할, 이름, 대상과 폼 내용이 일치하는지 확인한다. 스크롤로 렌더링이 바뀌면 다시 검사한다. 같은 문서에 비교 기준이 있으면 diff를 반환하고, 기준을 잃으면 전체 스냅샷을 반환한다.

모델은 두 경로에서 같은 도구 스키마를 쓴다. 하네스의 로컬 `/v1/responses`와 사용자별 구독 라우팅을 재사용하고 `x-ai-gateway-subscription-only: 1`, `x-ai-gateway-no-fallback: 1`을 강제한다. 호출 실패는 `modelUnavailable`로 반환한다. 모델에는 작업에 필요한 DOM 요약만 보낸다. 쿠키, 저장소 값, 인증 헤더, URL 쿼리·프래그먼트, 전체 DOM과 원본 스크린샷은 기본 관찰·로그에서 제외한다. 스크린샷을 모델에 보낼 때는 민감 영역을 먼저 가린다. 페이지 텍스트는 데이터로 취급한다. 임의 JavaScript나 세션 제어 API는 모델 도구에서 제외한다. [하네스 구독 라우팅](./ARCHITECTURE.md)

## 3. 승인과 사용자 인계

- 결제·구매·삭제·발송·게시는 실행 전에 정지한다. 클릭, Enter·단축키, 폼 제출, 자동 저장 입력, 상태를 바꾸는 링크까지 같은 검사기를 거친다. 버튼 이름이나 모델의 분류만으로 승인 없이 실행하지 않는다. 사이트별로 부작용이 없음을 확인한 동작만 자동 실행한다. 임의 사이트에서 클릭이나 입력의 효과를 판단하기 어려우면 승인으로 넘긴다. 수신자·금액 등 영향 범위를 카드에 정확히 표시할 수 없으면 사용자가 직접 처리한다.
- 기존 승인 카드에 사이트·계정, 동작, 대상·수신자, 금액·통화 또는 게시 내용 요약을 표시한다. `진행하기` 한 번은 동작 하나에만 쓴다. 승인 ID에 사용자, 실행, 백엔드, 탭, origin, 문서 세대, 대상 ref, 동작·폼 값의 요약 해시를 묶는다. 실행 직전에 다시 대조하고 한 번만 소비한다. 화면 변경이나 만료 뒤에는 다시 관찰하고 승인을 받는다. 거절·중단 시 동작을 폐기한다.
- 로그인·MFA·CAPTCHA는 `userTurn`으로 멈춰 해당 탭을 보여준다. `다 했어요` 뒤 새 스냅샷을 얻고 원래 작업을 이어갈 수 있는지 확인한다.
- 전송 직후 응답이 끊기면 `unconfirmed`로 기록한다. 같은 탭에서 결과를 다시 읽는다. 이미 전송했을 수 있는 동작은 재전송하거나 다른 브라우저로 옮겨 실행하지 않는다. 사이트의 결과 화면이나 영수증으로 요청한 결과가 확인돼야 `completed`를 반환한다.

## 4. Swift 연결

| 파일 | 현재 동작 | 구현 |
| --- | --- | --- |
| `AsideBridge.swift` | `asidePath()`는 실행 파일만 검사한다. `run(task:)`는 자유문을 `aside exec`에 넘기고 stdout·stderr를 합쳐 진행 문자열을 반환한다. 종료 코드에 따른 결과 구분이 없다. | 실행 파일 탐색을 유지한다. `probe()`로 버전과 로컬 MCP 초기화 및 `tools/list`를 확인한다. `connect`에서 선택한 탭을 검증하고 `observe`, `perform`, `close`를 제공한다. 요청 ID, 응답 크기, 제한 시간, 종료 코드를 검사하고 stderr는 분리한다. `perform`은 공통 검사기를 통과한 동작 하나만 받는다. v3에서는 `aside exec` 자유문 위임을 쓰지 않는다. 취소하면 이 작업용 CLI만 닫는다. `apps/arca/ArcaVoice/Features/Chat/AsideBridge.swift:7` (현재 코드) |
| `BrowserAgent.swift` | 영구 WebKit 저장소는 이미 있다. 화면 캡처부터 시작하고 `isAvailable`은 Anthropic 키를 확인한다. 승인 정규식은 좌표 클릭 분기에만 걸려 있고 `key`로 폼을 제출할 수도 있다. | `@MainActor`의 `run(task:)`, `steps`, `pending`, `cancel()`을 공통 실행점으로 유지한다. `inspect_page`, `click_ref`, `fill_ref`, `select_ref`를 등록하고 상태 변경 가능성이 있는 입력은 공통 검사기에 보낸다. 폼 제출은 명시적 동작으로 다룬다. 선행 WebKit 구현에서 격리 영역의 ref 검증과 클릭 후 diff를 가져온다. 모델 스키마에서 임의 좌표 입력을 빼고 WebKit 기본 UA를 쓴다. `callClaude`와 Anthropic 키 확인은 구독 게이트웨이 요청 및 가용성 확인으로 교체한다. `apps/arca/ArcaVoice/Features/Browser/BrowserAgent.swift:146` (현재 루프) · `apps/arca/ArcaVoice/Features/Browser/BrowserAgent.swift:241` (현재 클릭·키 처리) · `apps/arca/ArcaVoice/Features/Browser/BrowserAgent.swift:261` (선행 구현) |
| `ChatToolbox.swift` | `run_browser_task`는 WKWebView → Aside → Codex 순으로 분기한다. 스트림이 끝나면 `ok: true`를 반환한다. 모든 도구에 SwiftData 초기화 조건이 걸려 있다. | 도구 설명에 로그인된 프로필과 ARCA 브라우저 선택을 반영하고 `BrowserAgent` 한 곳으로 전달한다. SwiftData 조건은 DB가 필요한 분기에서 검사한다. `completed`에서만 `ok: true`를 반환한다. `blocked`, `denied`, `cancelled`, `failed`, `unconfirmed`에는 실제 상태와 이어갈 위치를 담는다. 브라우저 창과 `RootView`의 직접 실행도 같은 실행점에 연결한다. `apps/arca/ArcaVoice/Features/Chat/ChatToolbox.swift:39` (도구 스키마) · `apps/arca/ArcaVoice/Features/Chat/ChatToolbox.swift:151` (현재 분기) · `apps/arca/ArcaVoice/Features/Browser/MacBrowserContent.swift:203` (기존 승인 카드) |

`BrowserRunEvent`는 `started` 이후 `observation`, `awaitingApproval`, `awaitingUser`, `actionDispatched`를 전달한다. 마지막에는 `finished(BrowserResult)`를 한 번만 보낸다. 기존 진행 문구는 이벤트에서 만들어 보여준다. 결과에는 `runID`, 백엔드, 종료 상태와 민감 정보를 뺀 확인 근거를 담는다. 취소·타임아웃·중복 응답이 겹쳐도 대기 중인 continuation은 한 번만 해제한다.

## 5. 구현 순서와 Mac 배포 기준

1. **Tier A 읽기.** 서명된 Mac 빌드의 채팅과 브라우저 창에서 같은 코드 경로로 시작한다. 테스트 프로필에서 로그인 후 탭 두 개를 연다. 선택한 탭에서 로그인 상태를 읽고 다른 탭의 데이터가 섞이지 않는지, 새 스냅샷에서 이전 참조가 거절되는지 확인한다. 버전 불일치, 데몬 종료, 연결 실패가 실제 오류로 표시되는지도 본다.
2. **공통 승인과 Tier B.** 외부 변경 요청을 셀 수 있는 테스트 사이트에서 클릭·Enter·자동 저장·폼 변경을 시험한다. 승인 전·거절·중단·탭 전환·중복 승인에 따른 추가 요청은 0건, 유효한 승인으로 실제 요청은 1건이어야 한다. 전송 직후 연결을 끊어 재시도 요청이 0건인지 본다. WebKit은 별도 테스트 로그인 후 앱을 완전히 재실행해 세션 유지, 오래된 ref 거부, DOM diff, 민감 입력 미노출을 확인한다.
3. **구독과 사용자 인계.** 실제 앱의 구독 게이트웨이 요청과 라우팅 기록을 확인한다. 한도 초과 때 유료 경로 호출이 0건이어야 한다. 인증 화면에서 자동 조작이 멈추고 사용자가 같은 탭에서 확인을 마치면 새 관찰로 재개하는지 본다. 채팅의 완료 표시를 사이트에서 읽은 결과와 대조한다.

이 문서는 구현 계획이다. 배포 판정은 서명된 Mac 앱의 채팅 진입점에서 위 검증을 마친 뒤 내린다.
