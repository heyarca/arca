# ARCA Harness v3

2026-11-26 KST · 12/1 내부 사용 설계

12월 1일에는 민성님과 준호님이 데스크톱, Telegram DM, iOS·맥 ARCA 앱에서 같은 작업을 시작하고 진행을 확인합니다. 맥에서 Codex App Server가 작업별 Git 워크트리를 열어 코드를 고치고 테스트합니다. 화면에는 Git diff, 테스트 결과, 중단·승인 상태가 남습니다. 데스크톱에는 고정된 작업 순서를 노드 그래프로 표시합니다.

T3 Orchestrator V2를 별도 로컬 프로세스로 띄우고 실행 상태를 맡깁니다. ARCA는 사용자·기기 인증, 모델 선택, 도구 권한, 브레인과 채널 연결을 관리합니다. Hermes와 OpenClaw는 검증할 구현 패턴을 제공합니다. v3는 기존 봇과 ARCA v2 관제 엔진 옆에서 별도 프로세스로 운영합니다.

## 1. Execution / State Core

```text
ARCA Desktop / iOS·Mac ── HTTPS / SSE ──┐
Telegram DM ──────────── Telegram adapter ├── Harness API (맥 호스트, loopback)
                                         │     권한 · 라우터 · 브레인 · 결과 전달
                                         └── T3 V2 (별도 포트·데이터 디렉터리)
                                               └── 사용자별 Codex App Server → 작업별 워크트리
```

T3 전체 소스의 커밋 `8bbdd3366783449884645243a5b77666cb00844b`을 고정해 내부 빌드를 띄웁니다. V2 파일만 떼어 ARCA에서 실행하는 안도 검토했습니다. `runtimeLayer.ts`가 T3 영속성 계층, 워크스페이스, 공급자 레지스트리를 함께 묶으므로 첫 주에는 기존 배선을 가져가는 편이 변경 범위를 줄입니다. 작업 생성·메시지·중단·승인 응답은 ARCA의 내부 어댑터가 V2 계약에 맞춰 넘깁니다. 내부 RPC `orchestration.dispatchCommand`와 `orchestration.subscribeThread`를 쓰고 ARCA 쪽에서 권한과 이벤트 재개 커서를 처리합니다. 첫날은 어댑터를 빌드하고 실제 턴까지 돌려야 마칩니다. 시험 인스턴스는 별도 홈·포트를 지정하고 기존 T3 DB를 복제하는 개발 서버 초기화도 끕니다. 요청에 적힌 `docs/orchestration-v2/`는 이 체크아웃에 없으며 실제 계약·구현과 사용자 문서를 확인했습니다. `t3code/packages/contracts/src/orchestrationV2.ts:4106` (V2 RPC 계약) · `t3code/docs/operations/00_development.md:39` (T3 개발 실행 문서) · `t3code/apps/server/src/orchestration-v2/runtimeLayer.ts:72` (runtimeLayer.ts) · `t3code/packages/contracts/src/orchestrationV2.ts:3611` (orchestrationV2.ts) · `t3code/apps/server/src/orchestration-v2/http.ts:59` (http.ts)

시범 호스트는 현재 게이트웨이가 가동 중인 맥북으로 잡습니다. ARCA API와 T3는 서로 다른 launchd 서비스와 로컬 포트를 쓰고 T3 데이터·작업 경로를 별도 디렉터리에 둡니다. T3 내부 API는 외부에 노출하지 않습니다. 두 사람의 네이티브 실행기는 각자 로그인한 macOS 사용자 권한에서 띄웁니다. 같은 운영체제 사용자 안에서 자격 증명 디렉터리만 나누는 방식은 채택하지 않습니다. 준호님 실행 호스트나 전용 macOS 계정 준비는 첫날 확인 항목입니다.

| 소유자 | 저장·실행 책임 |
| --- | --- |
| T3 V2 | 스레드·실행·도구 이벤트의 원본. 명령 영수증, 이벤트 기록, 화면용 projection, 효과 outbox를 같은 트랜잭션에 기록합니다. 커밋 뒤 이벤트가 발행되면 lease를 얻은 워커가 효과를 처리합니다. 프로세스 종료 뒤 재처리할 수 있는 효과는 제한합니다. `t3code/apps/server/src/orchestration-v2/EventSink.ts:788` (EventSink.ts) · `t3code/apps/server/src/orchestration-v2/EffectOutbox.ts:147` (EffectOutbox.ts) · `t3code/apps/server/src/orchestration-v2/EffectWorker.ts:828` (EffectWorker.ts) |
| ARCA Harness | 별도 SQLite WAL에 사용자·기기·프로젝트 권한, 채널과 스레드 연결, 접수 키, 모델 선택 영수증, ARCA 승인과 채널 전달 결과를 저장합니다. T3 실행 상태는 ID와 커서로 참조합니다. 브레인 기록은 원본 서비스가 소유합니다. |
| ARCA v2 관제 | 기존 `~/.arca/v2/arca.db`의 보고·피드백·봇 상태는 기존 엔진과 앱이 관리합니다. v3 화면에서 필요할 때만 읽습니다. `arca-next/SPEC.md:57` (SPEC.md) · `arca-next/engine/schema.sql:1` (schema.sql) · `arca-next/lib/control.ts:43` (control.ts) |

API는 `POST /v3/runs`, `GET /v3/runs/:id`, `GET /v3/runs/:id/events`, `POST /v3/runs/:id/messages`, `POST /v3/runs/:id/stop`, `POST /v3/approvals/:id/respond`로 시작합니다. 접수는 `projectId`, `text`, `idempotencyKey`를 받고 서버가 인증 정보에서 `userId`를 정합니다. 실행 결과는 `runId`, `threadId`, 상태, 마지막 이벤트 번호를 돌려줍니다. 기기·Telegram 양쪽에서 같은 작업을 다시 열 수 있도록 API가 요청마다 스레드 접근권을 확인해야 합니다. 이벤트는 번호순으로 보냅니다. 재접속은 `Last-Event-ID` 다음 번호부터 이어집니다. 보존 범위를 벗어난 커서는 스냅샷과 새 커서로 복구합니다.

접수와 실행 상태를 다음처럼 연결합니다. T3 상태는 조회할 때 변환하고 채널이 다시 붙어도 같은 결과를 읽습니다.

```text
accepted → queued → running → succeeded | failed | stopped
                        ├── awaiting_approval → running | stopped
                        └── needs_reconciliation
```

접수 테이블의 고유 키는 `(userId, idempotencyKey)`이며 본문 해시와 T3 명령 ID를 함께 저장합니다. 채널 전달의 고유 키는 `(channel, destination, runId, eventSequence)`입니다. 승인 실행기는 `pending → approved → executing → succeeded | failed | needs_reconciliation`에서 한 번에 한 상태만 바꿉니다. 승인 만료·거절은 외부 동작을 종료하고 코딩 작업의 기존 diff는 계속 읽을 수 있습니다.

ARCA가 접수를 저장한 뒤 T3로 넘길 때 같은 키에서 같은 T3 `commandId`를 만듭니다. 저장 직후 프로세스가 끝나도 미전달 명령을 같은 ID로 보내고 T3 영수증을 조회합니다. 같은 키의 본문이 바뀌면 409를 반환합니다. 작업별 워크트리의 저장소·기준 SHA를 고정하고 진행 중인 스레드에는 한 턴씩 실행합니다. 후속 메시지는 MVP에서 다음 턴에 넣습니다. 중단 시 네이티브 런타임에 취소를 전달한 뒤 종료 증거를 기록합니다. 실행 여부를 알 수 없는 시점에서 프로세스가 끝나면 자동 반복을 멈추고 상태를 확인할 수 있도록 표시합니다. `t3code/apps/server/src/orchestration-v2/Orchestrator.ts:16547` (Orchestrator.ts) · `t3code/apps/server/src/orchestration-v2/ThreadLaunchService.ts:437` (ThreadLaunchService.ts) · `t3code/apps/server/src/orchestration-v2/RestartContinuation.ts:45` (RestartContinuation.ts)

Codex App Server 어댑터의 이벤트·중단·권한 경로를 먼저 씁니다. `arca-next`의 기존 Codex 작업 경로는 읽기 전용 세션과 자체 파일 도구를 쓰므로 화면 연결의 참조로 삼습니다. 해당 구현은 임시 홈에 refresh token도 복사합니다. v3는 사용자별 로그인 저장소에 단일 갱신 주체를 두고 이 복사 방식은 제외합니다. ARCA 앱의 구형 `CodexBridge` 역시 새 작업 경로에서 호출하지 않습니다. `t3code/apps/server/src/orchestration-v2/Adapters/CodexAdapterV2.ts:1837` (CodexAdapterV2.ts) · `arca-next/lib/codex-work.ts:107` (codex-work.ts) · `arca-next/lib/codex-runtime.ts:10` (codex-runtime.ts) · `apps/arca/ArcaVoice/Features/Chat/CodexBridge.swift:22` (CodexBridge.swift)

서버가 사용자별 허용 저장소에서만 워크트리를 만듭니다. 실행 프로세스에는 Codex `workspaceWrite`와 사용자 승인 상한을 적용합니다. 워크트리 밖 경로·심볼릭 링크, 외부 네트워크, 셸 환경·Git 자격 증명은 별도 경계에서 차단합니다. 실행 요청은 사용자당 1개씩, 턴당 15분을 초기 상한으로 잡고 상한에 닿으면 중단 영수증을 남깁니다. 모델 연결은 런타임의 제공자 경로에서만 허용합니다. 두 사람의 프로젝트와 로그인 자격 증명은 사용자별 런타임 홈·권한으로 격리합니다. 샌드박스 바깥으로 나가는 네이티브 권한 요청은 기본 거절합니다. 저장소 읽기·수정, 지정된 빌드·테스트는 승인 카드 없이 진행합니다. MVP에서 외부 동작은 승인된 Git push·초안 PR로 좁힙니다. 셸 바깥의 전용 실행기가 처리합니다. 승인 당시의 커밋 SHA·리모트·브랜치·제목이 모두 일치해야 실행합니다. 승인 키는 요청자·동작 해시·만료에 묶고 한 번만 소비합니다. push 성공 후 PR 생성이 불명확하면 같은 head의 PR을 조회해 결과를 대사합니다. 머지·배포·삭제·발송·결제는 MVP 도구 목록에서 뺍니다. `t3code/apps/server/src/orchestration-v2/Adapters/CodexAdapterV2.ts:852` (Codex 런타임 매핑) · `CORE/intent/arca-coding-agent.intent.md:18` (기존 코딩 의도) · `t3code/apps/server/src/orchestration-v2/RuntimePolicy.ts:113` (RuntimePolicy.ts) · `t3code/apps/server/src/orchestration-v2/RuntimeRequestService.ts:51` (RuntimeRequestService.ts)

## 2. Cost-Optimizing Dynamic Router

라우터는 기존 Python `classify()`를 한 번 호출해 분류 결과를 받습니다. 이 함수는 별도 모델 호출 없이 입력과 최근 8개 메시지를 살핍니다. 인사와 원문이 붙은 짧은 교정에만 낮은 티어를 적용합니다. 코딩·분석·민감한 요청과 그 뒤의 짧은 후속은 높은 티어로 보냅니다. ARCA에서는 이 분류 결과에 도구 필요 여부, 사용자 지정 모델, 공급자·계정 권한, 확인된 모델 목록을 적용해 새 턴의 경로를 결정합니다. 한 턴 동안 모델과 effort를 고정합니다. 인증과 도구 권한은 서버에서 결정하므로 모델 분류와 무관하게 적용됩니다. `CORE/projects/hermes-auto-router/__init__.py:97` (classify·wire_decision) · `CORE/projects/hermes-auto-router/README.md:3` (기존 라우터 계약)

| 입력 | 기본 선택 | 공급자 선택 |
| --- | --- | --- |
| 명령 접수, 상태 조회, 중단 접수 | 모델 호출 0회 | 저장 결과나 명령 영수증으로 응답 |
| 인사·지정 문구, 원문 포함 짧은 교정 | `low` 또는 `medium` | 허용된 경로에서 Codex의 검증된 빠른 모델을 기본으로 사용. Anthropic 경로를 켠 경우에만 각각 Haiku 5.5·Sonnet 5.5 |
| 범위가 분명한 코드 수정·테스트 | Codex `medium` | 사용자별 Codex App Server와 작업 권한에서 실행 |
| 설계·다중 파일 디버깅·모호하거나 민감한 작업 | Codex `high`, 명시적 심층 요청은 모델이 지원할 때 `xhigh` | Codex 기본. Claude CLI 경로의 계정·과금 검증을 통과하면 새 턴에 Opus 5.5 후보. 민감 작업에는 같은 승인 규칙 적용 |

Codex 모델 ID와 지원 effort는 App Server의 모델 목록과 두 계정의 실제 턴에서 확인해 설정합니다. 게이트웨이 전용 별칭을 네이티브 모델 ID로 넣으면 출시 검사가 실패해야 합니다. 공급자 간 전환은 응답·도구 실행이 시작되지 않았다는 증거가 있고 해당 사용자가 승인된 대체 경로를 갖는 경우에만 최대 한 번 허용합니다. 요청 전 연결 실패나 명시적인 쿼터 거절이 여기에 해당합니다. 스트리밍 또는 실행 여부가 불명확하면 작업을 보류합니다. Codex 체인과 Claude 체인 사이를 오갈 때는 기존 세션을 넘기지 않고 새 턴에 요약과 필요한 파일만 전달합니다. `t3code/docs/user/providers-codex.md:5` (Codex 제공자 문서) · `CORE/projects/orca-claude-choice/choice.py:184` (기존 연결 전 재시도)

게이트웨이는 로컬 `127.0.0.1:8787`을 씁니다. 11/26에 `/health`와 `/api/routing`은 각각 200이었고 운영 응답에서 OpenAI 3개·Anthropic 5개 순서 항목이 모두 configured 상태였습니다. 이는 등록 수이며 사용할 수 있는 잔여량, 개별 로그인 유효성, 두 사용자의 이용 권한은 11/27에 확인합니다. 요청 경로의 Rust 체크아웃은 `a0ee5a4`입니다. 운영 빌드는 아래 리스너에서 확인했습니다. 운영 실행 파일은 `~/.ai-gateway/releases/oauth-slot-refresh-20261120-ff709ab/ai-gateway`이며 로컬 Git의 `ff709ab:src/gateway/subscription_routing.rs:174,247–270`, `ff709ab:src/gateway.rs:1412–1467`, `ff709ab:src/gateway/fallback.rs:305–321`에서 OAuth 슬롯 선택·순서·사용자 지정 폴백 차단을 확인했습니다. 해당 릴리스 소스는 `git -C ~/.ai-gateway/source show ff709ab:src/gateway/subscription_routing.rs`로 읽을 수 있습니다. `ai-gateway/src/gateway.rs:602` (공개 소스의 대시보드 배선) · `ai-gateway/src/gateway/codex.rs:407` (공개 소스의 Codex effort 변환)

통과한 풀은 서버에서만 호출합니다. 기존 Codex 구독 CLI 설정에서 구독 공급자 블록만 가져옵니다. 내부 인증 헤더와 `x-ai-gateway-subscription-only: 1`, `x-ai-gateway-no-fallback: 1`을 함께 강제하고 유료 공급자 블록을 등록하지 않습니다. 운영 게이트웨이의 공용 순서는 사용자별 권한 경계를 대신할 수 없습니다. MVP에서는 본인 Codex 로그인 경로를 기본으로 제공하고 공용 풀의 순서에 든 슬롯 전체가 해당 사용자에게 허용됐다는 근거가 있을 때만 풀 호출을 켭니다. 범위가 다르면 해당 계정만 고정하고 검증된 고정 경로가 없으면 본인 로그인으로 실행합니다. API 키·유료 예약 계정·Anthropic extra usage가 꺼진 경로만 연 뒤 실제 제공자와 인증 종류를 영수증에 적습니다. 게이트웨이 헤더 하나로 upstream 추가 과금까지 증명할 수 없으므로 제공자 사용 내역도 확인합니다. `CORE/projects/orca-openai-choice/choice.py:279` (구독 CLI 설정) · `ai-gateway/oauth_single_owner.py:121` (OAuth 갱신·미러 코드) · `hermes-agent/website/docs/integrations/providers.md:160` (Hermes Anthropic 인증 문서)

기존 twopass는 별도 Haiku 호출 뒤 Telegram에 접수 문구를 보냅니다. 단일 소유자 기준이며 코드상 `no-fallback` 헤더만 자체 강제합니다. v3는 상태가 저장되면 접수 문구를 바로 보냅니다. 모델로 만든 선응답은 2단계에서 채널 중복 제거, 사용자 권한, 구독 전용 검사를 통과한 경우에만 실험합니다. Hermes의 `pre_gateway_dispatch`는 기본 인증보다 먼저 실행되므로 이 훅을 쓸 때도 ARCA 어댑터가 발신자를 먼저 확인합니다. `CORE/projects/hermes-auto-router/twopass/__init__.py:48` (twopass 구현) · `hermes-agent/gateway/run.py:5126` (Hermes 훅 호출 순서)

### 비용과 사용량

목표는 기존 구독료 외 유료 API·추가 사용료 0원입니다. 구독 쿼터는 계속 소모됩니다. 우선 선응답 호출을 없애고 모델 입력을 줄입니다. 티어별 effort는 별도로 조정합니다. 최근 대화, 브레인 검색 결과 최대 3건, 도구 결과 요약만 새 턴에 넣고 원문·긴 테스트 로그는 요청할 때 읽습니다. 큰 로그는 산출물로 저장하고 코드 작업에서 실제로 필요한 컨텍스트까지 일률적으로 잘라내지 않습니다. 캐시 입력·비캐시 입력·출력·추론 토큰은 구분해 집계하며 제공자가 내주지 않은 항목은 미확인으로 둡니다.

100턴 중 30턴이 접수·상태 조회라고 가정합니다. 기존 흐름이 매번 모델을 불렀다면 첫 본 호출은 100회에서 70회로 줄어듭니다. 남은 턴당 평균 모델 입력을 20,000에서 12,000토큰으로 줄일 수 있다면 첫 본 호출의 입력 합계는 200만에서 84만으로 58% 줄어듭니다. 58%는 그 입력 조건에서 계산한 수치입니다. 별도 선응답이 100턴 중 40턴에서 실제로 돌았다면 그 40회도 사라집니다. 여기에는 후속 도구 호출·캐시 할인·추론 토큰을 넣지 않았습니다. 기존 실측은 격리된 합성 과제 1회씩이며 Opus low와 xhigh 출력 116 대 154토큰, 일부 장기 대화 입력 11만~40만 토큰을 보고합니다. v3 수치는 같은 내부 과제 12개를 고정 모델·기존 맥락과 새 경로로 비교해 성공률·재작업·토큰·첫 응답 시간·쿼터 변화로 판단합니다. `CORE/projects/hermes-auto-router/SPEED-20261027.md:21` (10/27 기존 측정)

## 3. Autonomous Runtime & Memory

| 기능 | 로컬에서 확인한 구현 | v3 적용 |
| --- | --- | --- |
| 도구 루프 | Hermes `AIAgent`가 대화와 도구 호출을 반복합니다. OpenClaw는 세션·전역 큐를 거쳐 임베디드 런과 도구 정책을 실행합니다. `hermes-agent/run_agent.py:9799` (run_agent.py) · `openclaw/src/agents/pi-embedded-runner/run.ts:342` (run.ts) · `openclaw/src/agents/pi-embedded-runner/run/attempt.ts:840` (attempt.ts) | MVP 코드 실행은 T3의 Codex 어댑터 한 경로로 처리합니다. 실행 횟수·시간 예산과 중단을 적용합니다. 2단계에 읽기·정리 중심 Hermes 런타임을 같은 실행 계약 아래에서 검토합니다. |
| 스킬 학습 | Hermes는 턴 뒤 리뷰와 `skill_manage`를 지원하고 에이전트가 만든 스킬의 보관 상태를 관리합니다. OpenClaw에는 스킬 작성·검증 도구와 워크스페이스별 로더가 있습니다. `hermes-agent/run_agent.py:3792` (background review) · `hermes-agent/tools/skill_manager_tool.py:713` (skill_manage) · `hermes-agent/agent/curator.py:255` (curator.py) · `openclaw/skills/skill-creator/SKILL.md:201` (OpenClaw Skill Creator) · `openclaw/src/agents/skills/workspace.ts:908` (workspace.ts) | MVP는 사람이 고른 작업 스킬만 읽습니다. 2단계에서 완료 영수증으로 `draft → approved → active → archived` 후보를 만듭니다. 테넌트 외 승격에는 메타데이터 검토, 일반화, 합성 예시 및 2인 검수를 적용합니다. `CORE/intent/arca-tenant-harness.intent.md:29` (테넌트 의도) |
| 메모리 | Hermes 메모리 도구는 `MEMORY.md`와 `USER.md`를 읽고 씁니다. OpenClaw 메모리 매니저는 키워드와 벡터 검색을 합칩니다. `hermes-agent/tools/memory_tool.py:127` (memory_tool.py) · `openclaw/extensions/memory-core/src/memory/manager.ts:304` (manager.ts) | ARCA Brain 원본을 읽기 도구로 연결합니다. 요약과 출처를 사용하며 원문을 모델에 보내려면 사용자·기록별 외부 전송 권한을 확인합니다. |
| 크론 | Hermes는 파일 잠금 아래 예정 시각을 갱신하고 OpenClaw는 재시작 뒤 놓친 작업을 수습합니다. `hermes-agent/cron/scheduler.py:1656` (Hermes scheduler.py) · `openclaw/src/cron/service/timer.ts:1130` (OpenClaw timer.ts) | 2단계에서 하나의 스케줄러가 `(scheduleId, scheduledAtUTC)`로 같은 접수 API를 부릅니다. 재가동 시 보낼 요약과 놓친 외부 동작의 처리 조건을 구분합니다. |
| Telegram | Hermes는 polling과 callback 권한 검사, OpenClaw는 DM 허용 목록과 계정별 offset 파일을 갖췄습니다. `hermes-agent/gateway/platforms/telegram.py:309` (Hermes telegram.py) · `openclaw/extensions/telegram/src/update-offset-store.ts:29` (OpenClaw update-offset-store.ts) · `openclaw/extensions/telegram/src/bot-handlers.runtime.ts:848` (bot-handlers.runtime.ts) | 내부 봇에는 polling 소비자를 하나만 둡니다. update ID로 재수신을 제거하고 ARCA에 접수한 뒤 offset을 전진시킵니다. 같은 메시지를 계속 갱신하고 완료 링크를 돌려줍니다. |

브레인 도구 세 가지는 `find_meetings`, `find_people`, `list_promises`입니다. 회의는 기존 팀 GET의 요약·기록 ID를 읽고 ARCA 내부 링크를 붙입니다. 그 GET은 조직원 모두에게 회의 요약을 반환하므로 Harness가 내부 시범에 허용한 기록만 한 번 더 거릅니다. 사람은 이 기록의 할 일 담당자(`counterpart`)와 개인 메모의 명시적 이름을 출처와 함께 찾습니다. 확인한 소스에는 독립 `/api/brain/people` 구현이 없었습니다. 앱의 참가자 필드는 로컬 원본을 연결할 때 씁니다. 약속은 사용자 세션의 `userId`로 조회하는 기존 GET을 연결합니다. 세 도구는 동일한 `kind`, `sourceId`, `summary`, `sourceLink` 형태의 결과를 내고 사용자나 테넌트가 다른 경우 캐시를 나누어 씁니다. 개인 메모 검색은 owner 조건을 사용하는 기존 서버 구현을 연결합니다. 로컬 전용 녹음은 확인된 원본 권한과 전달 경로가 있을 때 추가합니다. `lib/commitments/meetings.ts:16` (회의 쿼리와 반환 필드) · `app/api/arca/team/meetings/route.ts:18` (회의 GET) · `apps/arca/Packages/ArcaVoiceKit/Sources/Store/Models.swift:45` (참가자 모델) · `app/api/arca/commitments/route.ts:9` (약속 GET) · `app/api/brain/search/route.ts:14` (기억 검색 GET) · `apps/arca/ArcaVoice/Features/Chat/ChatToolbox.swift:81` (앱 내 회의 도구)

## 4. Surfaces

| 화면 | 12/1 사용자 경로 |
| --- | --- |
| 데스크톱 | ARCA Next의 스레드·SSE·활동 카드에 v3 접수와 재접속을 붙입니다. `접수 → 워크트리 → 수정 → 테스트 → 검토` 그래프는 실행 이벤트에서 상태를 읽습니다. PR 요청이 생기면 검토 뒤에 승인과 PR 노드가 표시됩니다. 노드에서 로그·diff·승인 카드를 엽니다. 편집 가능한 DAG와 워크플로우 버전 관리는 2단계입니다. T3의 고정 커밋은 TypeScript 워크플로우 정의·단계·신호를 제공합니다. 확인 도중 별도 작업자의 미추적 `threadWorkflowGraph.ts`도 나타났습니다. 이 코드는 스레드·포크·서브에이전트의 관계를 그리며 고정 커밋에는 들어 있지 않습니다. MVP 화면은 작업 단계 그래프를 표시하고 관계 그래프는 출처 커밋이 생긴 뒤 연동을 검토합니다. `t3code/packages/client-runtime/src/state/threadWorkflowGraph.ts:122` (미추적 관계 그래프 소스) · `arca-next/app/api/chat/route.ts:42` (ARCA chat route) · `t3code/docs/user/workflows.md:3` (T3 Workflows) · `t3code/apps/web/src/components/workflows/WorkflowDefinitionEditor.tsx:345` (WorkflowDefinitionEditor.tsx) |
| Telegram | 두 사람의 개인 DM을 숫자 ID로 등록합니다. 작업 접수·진행·결과 링크·중단을 지원합니다. 승인 버튼은 인증된 ARCA 승인 화면으로 이동합니다. DM에는 녹음·비공개 코드·긴 로그를 싣지 않습니다. 11/27에 내부 시범 봇 토큰을 확보한 뒤 단독 polling을 시작합니다. 기존 봇은 현재 소비자가 계속 받습니다. |
| iOS·맥 ARCA 앱 | 첫 구현은 iOS와 맥 앱의 작업 탭에서 인증된 내부 v3 화면을 엽니다. 두 앱에서 같은 작업 카드로 접수·중단·승인을 처리합니다. iOS는 요청과 화면을 맡고 셸은 맥 호스트에서만 실행합니다. 앱 내부 화면에서 시작하고 상태가 남는 것을 실기기로 확인합니다. ARCA Max 중계 재사용은 기존 스펙의 선택지입니다. 실행된 서비스가 확인되기 전까지 MVP 통신은 ARCA Next가 명시한 테일넷 HTTPS를 씁니다. `arca-next/SPEC.md:34` (ARCA Next 통신 방식) · `CORE/intent/arca-max.spec.md:75` (ARCA Max 러너 스펙) · `apps/arca/ArcaVoice/App/RelaySync.swift:174` (기존 앱 릴레이) |

테일넷 접속과 앱 인증을 함께 확인합니다. 두 사람에게 사용자·기기별 세션을 발급합니다. 게이트웨이 토큰과 브레인 서비스 키는 호스트에만 둡니다. 데스크톱과 앱이 요청을 재전송해도 DB에 한 번만 접수됩니다. Telegram은 봇·채팅·update ID를 구분하고 네트워크 오류로 첫 발송의 성공 여부가 불명확하면 전달 상태를 확인할 수 있도록 기록합니다.

## 11/26~11/30 일정과 12/1 통과 기준

11/26 저녁은 소스·권한·일정 확인으로 잡고, 구현은 11/27~11/30 KST 네 날에 배치합니다. 한 사람이 코어와 출시 검증의 책임을 맡고 채널·앱 연결은 계약이 고정된 뒤 별도 체크아웃에서 진행할 수 있습니다. 아래 산출물과 일정은 구현 계획입니다.

| 날짜 | 그날 끝낼 작업 | 그날 확인할 증거 |
| --- | --- | --- |
| 11/26 준비 | T3 커밋과 운영 게이트웨이 빌드 파악. 대상 저장소, 사용자별 로그인·기기, Telegram 토큰 소유자와 테스트 앱 설치 경로 확인. | 현재 검증은 로컬 소스, 게이트웨이 두 GET의 200과 구성 슬롯 수, 로컬 Hermes 라우터·twopass 58개 테스트 통과까지입니다. |
| 11/27 · 1일차 | 격리 T3 V2 빌드, 사용자별 Codex 연결, 정책과 접수 키, 한 저장소의 작업별 워크트리. | 저장소 파일 수정과 실제 테스트 완료. 같은 키 두 번에 실행 한 건. 중단·재시작 후 동일 기록을 읽고 워크트리 밖 쓰기 및 비인가 전송이 막히는지 확인. 두 계정의 모델 ID·effort·과금 출처 증빙. |
| 11/28 · 2일차 | 라우터·읽기 브레인, 데스크톱 SSE와 고정 노드 그래프, 결과·승인 영수증. | 출처가 있는 회의·사람·약속 읽기. 다른 사용자의 자료 접근 거절. 모델 쿼터 소진과 승인 거절 재현, 후속 실행·유료 API 호출 0건 확인. |
| 11/29 · 3일차 | Telegram DM과 iOS·맥 앱 내부 작업 화면 연결. 테스트 브랜치에만 승인 실행기 연결. | 세 화면에서 한 작업 ID 확인. 앱에서 중단·승인, Telegram 재수신과 재접속 시 중복 시작 0건. 앱 세션 만료·기기 폐기 동작 확인. |
| 11/30 · 4일차 | 민성님·준호님 양쪽 실제 작업, 격리 장애 재현, 내부 설치·복구 안내. | 두 사람 각각 코드 수정·테스트 1건과 브레인 조회 1건. 세 화면마다 각자가 작업을 한 번 이상 접수하고 같은 작업을 다른 화면에서 재조회. 별도로 승인된 테스트용 초안 PR 한 건과 거절 시 외부 동작 0건을 확인. |

12/1에는 위 작업 이력과 두 사용자 실기기 증거가 모두 있어야 내부 사용을 시작합니다. 연결 검사에는 iPhone과 맥 ARCA 앱, 두 사람의 Telegram DM, 데스크톱, 코드 diff·테스트 산출물, 승인·거절 기록이 포함됩니다. 증거는 작업을 만든 사람과 별도로 상대 사용자가 자신의 기기에서 재현합니다. 장애 검사에서는 재접속·재전송·런타임 중단·쿼터 초과·계정 간 접근을 확인합니다. 로컬 접수는 p95 300ms 목표를 두며 첫 모델 응답 시간은 별도로 기록합니다. 내역에는 사용자·화면별 실행 ID, 버전·모델·인증 유형, 전후 사용량, 외부 동작 영수증을 남깁니다. 내부 사용 전에는 기존 서비스와 별개로 v3를 비활성화하고 미종료 작업을 읽을 수 있는지 검증합니다. 앱이나 로그인 증거가 빠진 화면은 해당 사용자에게 출시를 보류합니다. `CORE/intent/arca-coding-agent.intent.md:35` (기존 앱 작업 기준) · `arca-next/SPEC.md:51` (ARCA Next 실사용 검증)

2단계에서는 편집 가능한 DAG에 버전과 재개를 붙이고 병렬 워커·실시간 작업 지시를 엽니다. ARCA Brain 사람·녹음 연동의 범위를 늘리고 스킬 자동 생성·검수·승격, 브리핑 크론, APNs를 연결합니다. 사내 두 사람을 넘는 계정·테넌트·배포는 아래 정책 검증을 먼저 통과해야 합니다.

## 라이선스와 구독 로그인

- T3 코드나 상당 부분을 복사할 때 MIT 저작권·허가문을 소스와 배포물에 보존하고 가져온 커밋을 적습니다. ARCA 이름·도메인·아이콘을 쓰고 배포 시 출처와 비공식 파생임을 표시합니다. T3의 이름·로고·아이콘·외관을 제품에 가져오지 않습니다. 번들에 들어가는 의존성의 개별 고지도 별도로 확인합니다. `t3code/LICENSE:1` (T3 LICENSE) · `t3code/TRADEMARK.md:3` (TRADEMARK.md) · `hermes-agent/LICENSE:1` (Hermes LICENSE) · `openclaw/LICENSE:1` (OpenClaw LICENSE)
- OpenAI는 두 사용자가 공식 Codex 로그인으로 자신의 인증을 연결하는 경로부터 검증합니다. OpenClaw 문서는 외부 도구의 Codex 구독 OAuth 지원을 설명합니다. 중앙 공유 풀은 제공자의 플랜·계정별 약관이 따로 적용됩니다. 게이트웨이 풀은 현재 공식 약관과 플랜별 허용 범위를 확인하고 계정 소유자와 쓰는 사람이 일치하거나 공식 좌석 권한으로 커버되는 범위에서만 엽니다. 키·토큰은 기기로 전달하지 않으며 만료나 쿼터 소진 시 보류합니다. `openclaw/docs/providers/openai.md:18` (OpenClaw의 OpenAI 인증 설명) · `t3code/docs/user/providers-codex.md:5` (T3의 Codex 연결 설명)
- Anthropic은 본인이 로그인한 공식 Claude Code CLI의 지원 범위를 먼저 확인합니다. OpenClaw의 로컬 문서는 CLI 재사용을 다룹니다. 확인한 Hermes 문서는 직접 Anthropic OAuth에 Max extra usage가 필요하다고 적습니다. v3에서는 직접 OAuth 중계와 SDK·상시 봇·공유 풀 각각의 최신 약관·추가 과금 여부를 확인하기 전까지 해당 경로를 닫아 둡니다. 계정 소유자 본인의 로그인도 서드파티 OAuth 재배포 허가로 간주하지 않습니다. 준호님이 쓸 수 있는 코딩 경로는 11/27 실제 로그인과 턴 영수증으로 확인합니다. 이번 설계의 정책 근거는 로컬 문서이며 제공자 공식 최신 약관과 실제 청구는 별도 확인 항목입니다. `openclaw/docs/providers/anthropic.md:13` (OpenClaw의 Anthropic 안내) · `hermes-agent/website/docs/integrations/providers.md:160` (Hermes의 직접 OAuth 제한)

<!-- HUMANIZE-SUMMARY -->
<!-- report / 원문 20,303자 / 최종 20,668자 / 링크 경로를 뺀 본문 변경률 5.1% / 등급 A / 자체검증 6항 / 수치·인용·서법 검사 통과 / 링크 속 줄 번호는 별도 대조 -->
