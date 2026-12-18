# 채팅 정기 작업·백그라운드 워커 백엔드 — spec

Intent: `docs/specs/chat-agent-jobs.intent.md`. 선행 PR: #102 (계획 카드, `WorkPlanStep.kind = cron | worker`).
상태: 설계안. 승인 전에는 코드·마이그레이션·배포를 하지 않는다.

## 0. 한 줄 추천
Vercel(Next.js + Supabase Postgres)을 사용자별 작업의 원장·스케줄러·승인 게이트로 두고, 모델 호출만으로 끝나는 작업은 Vercel 함수에서 바로 돌리며, 로컬 도구가 필요한 워커 작업만 이미 있는 Arca Max 러너(Studio)로 넘기고, 결과는 APNs 푸시와 실행 기록 API로 폰의 `TaskStep`에 돌려준다.

## 1. 지금 있는 것 (조사 결과)
| 조각 | 위치 | 이번 설계에서 쓰임 |
|---|---|---|
| 기기 토큰·계정 연결 | `apps/web/lib/arca/device.ts`, `apps/web/lib/arca/private-credentials.ts`, `devices` 표(`userId`는 연결 전 null), 무료 기기 주소 `@arca.device`(`apps/web/lib/cloud.ts`) | 작업 소유자 확인 |
| Vercel Cron | `apps/web/vercel.json`: 매시 consolidate, 주간 digest, 매분 slack backfill(이미 분 단위 크론 사용 중) | 매분 스케줄러 틱 |
| 크론 인증 | `apps/web/app/api/arca/cron/digest/route.ts`의 `Bearer $CRON_SECRET` | 그대로 재사용 |
| 서버 기억 | `memory_entries`·`memory_views`(owner 범위 `user:`/`device:`), `commitments` | 1단계 요약 입력 |
| 사용량 계측 | `usage_events`(kind·model·토큰), 월 한도 `apps/web/lib/arca/monthly-limits-logic.ts` | 작업 비용 기록·한도 |
| Arca Max 릴레이 | `max_events`(append-only, `clientId` 중복 방지), `max_runners`(독립 proof 해시·scope HMAC, `apps/web/lib/max/runner-scope.ts`), long-poll | 워커 디스패치 통로 |
| Max 러너 | `services/arca-runner` — README상 지금은 원격 작업 실행이 막혀 있음(작업·목적지에 묶인 승인, 재생 방지, 취소, 격리 환경이 먼저 필요) | 3단계에서 그 조건을 채워 연다 |
| 알림 | 앱은 로컬 알림만(`SummaryNotifier.swift`), 원격 푸시(APNs) 없음 | 새로 추가 필요 |
| Hermes 승인 러너 | 맥미니 `~/.hermes/profiles/arca/scripts/approval_runner.py`: 2시간 기본 승인, `PROTECTED_KINDS = {prod_deploy, payment, external_send, publish, delete, db_migration}`는 자동 승인 금지 | 같은 규칙을 서버 게이트에 옮겨 적는다(코드 공유 아님) |
| GitHub 릴레이 | `RelaySync.swift`의 `arca:` 1회성 핸드오프 | 쓰지 않음(사용자별 비밀 저장소가 아니고 지연이 분 단위) |

## 2. 아키텍처

```mermaid
flowchart LR
  subgraph Phone["iPhone / Mac 앱"]
    Card["계획 카드 (WorkPlanStep cron/worker)"]
    Steps["TaskStep 실행 기록"]
  end
  subgraph Vercel["Vercel · Next.js (icn1)"]
    API["/api/arca/jobs*"]
    Tick["/api/arca/cron/jobs-tick (매분)"]
    Exec["클라우드 실행기 (Claude API)"]
    Gate["발송 게이트 (approval grants)"]
    Push["APNs 발송"]
  end
  DB[("Supabase Postgres<br/>agent_jobs · agent_job_runs<br/>agent_send_grants · push_tokens")]
  subgraph Studio["Mac Studio"]
    Runner["Arca Max 러너 (claude -p, 격리 worktree)"]
  end
  Conn["커넥터 (Gmail·Slack·Calendar)"]

  Card -- "등록·정지·삭제 (기기 토큰)" --> API
  API --> DB
  Tick -- "due 잡 잠금 FOR UPDATE SKIP LOCKED" --> DB
  Tick --> Exec
  Tick -- "worker 잡: max_events job_dispatch" --> Runner
  Runner -- "worker_step / worker_done (runner proof + scope)" --> API
  Exec --> Gate
  Runner --> Gate
  Gate -- "범위 안" --> Conn
  Gate -- "첫 발송·범위 밖: needs_you" --> Push
  Exec --> DB
  DB --> Push
  Push -- "알림" --> Phone
  Steps -- "GET runs?since=" --> API
```

흐름 (1단계 예: "매일 09:00 요약해서 알려줘")
1. 라우터가 `plan`에 `kind: cron, schedule: "매일 09:00"`을 넣는다. 앱은 일정 문구를 구조화(`rrule`·타임존)해 확인 시트를 띄운다. 모델이 만든 일정은 사용자 확인 전까지 등록하지 않는다.
2. 사용자가 확인하면 `POST /api/arca/jobs`. 서버가 `next_run_at`을 계산해 저장하고, 카드는 "예약됨 · 매일 09:00 · 다음 실행 내일 09:00"으로 바뀐다.
3. Vercel Cron이 매분 `jobs-tick`을 부른다. `next_run_at <= now()`인 잡을 잠그고 `agent_job_runs`에 행을 먼저 쓴 뒤(중복 실행 방지) 실행한다.
4. 클라우드 실행기가 지난 24시간 `memory_entries`·`memory_views.recent`·열린 `commitments`를 모아 요약을 만든다. 결과·토큰·비용을 run에 기록하고 `usage_events`에 `kind = job_run`으로 남긴다.
5. APNs로 "오늘 아침 요약이 왔어요" 푸시. 앱은 알림을 누르거나 열 때 `GET /api/arca/jobs/:id/runs?since=`로 기록을 받아 `TaskStep`으로 붙인다.

## 3. 실행 위치 비교와 추천

| 기준 | Vercel 함수 + Vercel Cron | 맥미니 Hermes 크론 | Studio 러너 |
|---|---|---|---|
| 항상 켜짐 | 예(관리형) | Min 집 전원·네트워크에 의존 | 같음 |
| 사용자별 격리 | DB 행 단위, 계정 인증 재사용 | 단일 사용자(Min) 설계, 프로필 1개 | 격리 worktree 필요, 아직 원격 실행 잠김 |
| 실행 시간 | 함수 최대 실행 시간 안(요약 1회 수십 초면 충분) | 제한 없음 | 제한 없음 |
| 로컬 도구(파일·git·맥 앱) | 없음 | 있음 | 있음 |
| 비용 | 이미 내는 Vercel 요금 안, 모델은 API 과금 | 구독 경로 가능 | 구독 경로 가능(러너는 `claude -p`) |
| 이미 있는 코드 | 크론 인증·계측·기억 DB 전부 | 승인 러너(파이썬) | max_events·runner proof·long-poll |

추천
- 스케줄러·원장·승인 게이트·푸시: 전부 Vercel + Postgres. 정본은 하나여야 하고, 폰·러너·Slack이 모두 이미 이 서버에 인증한다.
- `cron` 잡 중 모델 호출과 서버 데이터만 쓰는 것(요약·브리핑·리마인드): Vercel 함수에서 바로 실행.
- `worker` 잡과 로컬 도구가 필요한 `cron` 잡: Vercel이 `max_events`에 `job_dispatch`를 쓰고 Studio 러너가 long-poll로 받아 실행. 러너 README가 요구하는 조건(작업·목적지에 묶인 승인, 재생 방지, 취소, 격리)을 3단계에서 채운다.
- Hermes: 제품 경로에서 뺀다. Min 개인 운영 크론으로 남기고, 원하면 나중에 "러너 하나"로 붙일 수 있다(같은 `max_runners` 등록). 맥미니가 꺼지면 모든 사용자 작업이 멈추는 구조는 받아들이지 않는다.

## 4. 데이터 모델 (Drizzle, `apps/web/lib/db/schema.ts`에 추가, 마이그레이션 `0015_agent_jobs.sql`)

```ts
export const jobKindEnum = pgEnum("agent_job_kind", ["cron", "worker"]);
export const jobStateEnum = pgEnum("agent_job_state", ["active", "paused", "deleted", "over_limit"]);
export const runStateEnum = pgEnum("agent_run_state",
  ["queued", "running", "needs_you", "done", "failed", "skipped", "canceled"]);

/** 사용자가 확인해서 등록한 작업 하나. 소유자는 user가 원칙(§6). */
agent_jobs {
  id uuid pk
  user_id uuid not null -> users.id
  device_id text                      -- 등록한 기기(푸시 기본 대상)
  task_client_id text not null        -- 폰 TodoTask.id, 카드와 1:1. unique(user_id, task_client_id)
  kind agent_job_kind not null
  title text not null                 -- 카드 제목
  instruction text not null           -- 실행 프롬프트(사용자 문장 + 확인된 범위), 비밀값 검사 통과해야 저장
  recipe text not null                -- 'daily_digest' | 'free_prompt' | 'worker_task' (1단계는 daily_digest만)
  rrule text                          -- cron만. RFC 5545 RRULE, 예 'FREQ=DAILY;BYHOUR=9;BYMINUTE=0'
  timezone text not null default 'Asia/Seoul'
  next_run_at timestamptz             -- tick이 보는 유일한 열. index(next_run_at) where state='active'
  model text not null                 -- 등록 시점에 박음(라우터가 고르지 않음, PR #102 규칙과 같음)
  outward jsonb                       -- null이면 내부 전용. {connector:'gmail', to:[...], channel:'C..', format:'digest'}
  state agent_job_state not null default 'active'
  monthly_budget_usd numeric(8,2) not null default 2.00
  created_at, updated_at timestamptz
  last_run_at timestamptz
  failure_streak int not null default 0   -- 3회 연속 실패면 자동 paused + 푸시
}

/** 실행 1회. 실행 전에 먼저 쓴다(at-most-once). */
agent_job_runs {
  id uuid pk
  job_id uuid -> agent_jobs.id
  user_id uuid not null               -- 조회 범위 강제용 중복 열
  scheduled_for timestamptz not null  -- unique(job_id, scheduled_for): 같은 시각 두 번 실행 불가
  state agent_run_state not null
  executor text not null              -- 'cloud' | 'runner:<device id>'
  steps jsonb not null default '[]'   -- [{at, kind, text}] — 폰 TaskStep과 같은 모양
  result_text text                    -- 최대 16KB
  artifacts jsonb default '[]'        -- [{title, url|path}]
  model text, input_tokens int, output_tokens int, cost_usd numeric(10,5)
  error text
  started_at, finished_at timestamptz
}

/** 반복 발송 허가. 첫 발송을 사용자가 승인할 때 생긴다. */
agent_send_grants {
  id uuid pk
  job_id uuid -> agent_jobs.id
  user_id uuid not null
  scope jsonb not null                -- {connector, to(정렬된 목록)|channel, format, max_per_day}
  scope_hash text not null            -- sha256(정규화 JSON). 실행 시 비교는 이 해시로만
  approved_run_id uuid                -- 첫 발송 run
  approved_at timestamptz not null
  revoked_at timestamptz
}

/** APNs 기기 토큰. */
push_tokens {
  device_id text pk -> devices.id
  user_id uuid
  apns_token text not null
  environment text not null           -- 'sandbox' | 'production' (TestFlight는 production)
  updated_at timestamptz
}
```

`usage_kind` enum에 `job_run` 추가(기존 enum 추가 방식과 같게, 메모리 기록대로 migrate 대신 직접 `ALTER TYPE ... ADD VALUE`).

폰 쪽 변경(최소)
- `TodoTask.workPlanJSON`의 단계에 선택 필드 `jobId: String?`, `nextRunAt: Date?`, `jobState`.
- `WorkPlan.status`: `cron`/`worker` 단계는 `jobId`가 없으면 지금처럼 `proposed`, 있으면 `scheduled`(새 상태), 마지막 run 상태가 `needs_you`면 `needsYou`.
- run은 `TaskStep(kind: .jobRun, …)`으로 붙인다. 원본은 서버, 폰은 캐시.

## 5. API

모두 `privateCredentials`(기기 토큰 또는 세션, 서로 다른 계정이면 403)를 쓰고, 조회·수정은 `user_id` 일치를 강제한다. 응답에 `cache-control: no-store`.

| 메서드·경로 | 용도 | 비고 |
|---|---|---|
| `POST /api/arca/jobs` | 등록. body `{taskClientId, kind, title, instruction, recipe, rrule, timezone, outward?}` | `taskClientId`로 멱등. rrule은 서버가 다시 파싱하고 최소 간격 1시간(1단계) |
| `GET /api/arca/jobs` | 내 작업 목록 | |
| `PATCH /api/arca/jobs/:id` | `{state: paused|active}`, 일정·제목 수정 | 일정 바꾸면 `next_run_at` 재계산 |
| `DELETE /api/arca/jobs/:id` | `state = deleted`(소프트) | 진행 중 run은 `canceled` 요청 |
| `POST /api/arca/jobs/:id/run` | 지금 한 번 실행 | 하루 5회 제한 |
| `GET /api/arca/jobs/:id/runs?since=` | 실행 기록 | 폰이 열 때·푸시 받았을 때 |
| `POST /api/arca/jobs/runs/:runId/approve` | 첫 발송 승인 또는 범위 밖 발송 승인. body `{scopeHash, sendNow: true}` | 화면에 보여 준 초안·범위의 해시가 맞아야 함 |
| `POST /api/arca/jobs/runs/:runId/deny` | 거절 | 잡은 유지, 그 run만 `skipped` |
| `POST /api/arca/push/register` | APNs 토큰 등록 `{apnsToken, environment}` | |
| `GET /api/arca/cron/jobs-tick` | Vercel Cron 전용 | `Bearer $CRON_SECRET` 필수(지금 digest처럼 비어 있으면 통과하는 동작은 이 라우트에서 쓰지 않음) |
| 러너 쪽 | `max_events`에 `kind: job_dispatch` 추가, 러너는 `worker_step`/`worker_done`에 `runId`를 실어 보냄 | runner proof + scope 검사 그대로. `runId`가 그 러너에 배정된 run이 아니면 거부 |

## 6. 인증 (기기 → 계정)

지금: 첫 실행에 `POST /api/arca/device`로 익명 기기 토큰. 계정 연결(Apple·Google·매직링크) 전에는 `devices.user_id`가 null이고, 무료 경로는 `m1-<hex>-free@arca.device` 같은 기기 주소로 계측된다.

설계
- 작업 등록에는 연결된 계정을 요구한다(추천). 이유: 작업은 기기 수명보다 오래 살고, 비용이 매일 나가며, 앱을 지웠다 깔면 익명 기기 id가 바뀌어 고아 작업이 남는다. 앱은 첫 등록 시 "Apple로 계속하기" 한 번을 띄운다(`apps/web/app/api/arca/auth/apple`이 이미 있음).
- 기기는 계정에 여러 대 붙을 수 있고, 작업은 `user_id` 소유라 맥에서도 같은 카드가 보인다. 푸시는 그 계정의 모든 `push_tokens`로 간다.
- 러너는 기기 토큰과 별개로 `max_runners.credential_hash`(독립 proof) + claim에 묶인 scope를 쓴다. 폰 토큰으로는 러너인 척할 수 없다.
- 발송 승인은 "누른 사람이 그 작업의 소유자"이고 "누른 초안·범위의 해시가 지금 보낼 것과 같다"를 둘 다 확인한다. 채팅 문장이나 모델 출력의 `approved` 필드는 승인이 아니다.

## 7. 반복 발송 승인 게이트 (Min 규칙: 첫 발송 확인, 이후 승인 범위 안 자동)

실행기가 외부 행동을 만들면 바로 보내지 않고 게이트를 지난다.
1. 행동 종류가 `payment | delete | publish | prod_deploy | db_migration`이면 항상 `needs_you`. 승인 범위로도 자동화하지 않는다(Hermes `PROTECTED_KINDS`와 같은 목록, `external_send`만 범위 허가 대상).
2. `external_send`면 이번 발송의 범위 `{connector, to(정렬), channel, format}`을 정규화해 `scope_hash`를 만든다.
3. 그 잡에 철회되지 않은 grant가 있고 해시가 같고 오늘 발송 수가 `max_per_day` 이하면 보낸다. 보낸 사실은 run의 `steps`에 남는다.
4. 아니면 run을 `needs_you`로 두고 푸시: "오늘 요약을 김OO님께 보낼까요? (처음 보내는 곳)". 사용자가 카드에서 초안을 보고 승인하면 그때 보내고 grant를 만든다. 받는 사람이 하나라도 늘거나 채널이 바뀌면 해시가 달라져 다시 묻는다.
5. `needs_you`는 24시간 뒤 `skipped`로 닫힌다. 서버는 2시간 기본 승인을 쓰지 않는다(사용자 앱에는 Min 개인용 승인 러너 같은 응답 감시 보장이 없다).
6. 카드에서 "자동 발송 끄기" = grant `revoked_at` 설정.

## 8. 비용 (사용자 1명, 월)

단가(Anthropic 1차 API, 2026-11 기준): Claude Haiku 5.5 입력 $0.10 / 출력 $0.50, Claude Sonnet 5.5 $2 / $10 (100만 토큰당).

1단계 "매일 09:00 요약" 1개, 하루 1회, 입력 약 20K 토큰(하루치 기억·약속), 출력 약 1.5K 토큰 가정:

| 항목 | Haiku 5.5 | Sonnet 5.5 |
|---|---|---|
| 1회 | 입력 $0.0020 + 출력 $0.00075 ≈ $0.003 | $0.04 + $0.015 = $0.055 |
| 30회 | 약 $0.08 (₩110) | 약 $1.65 (₩2,300) |

- Vercel: 매분 틱 1개 추가 = 월 약 43,200회 호출, due 잡이 없으면 DB 쿼리 1번. 이미 매분 크론을 쓰는 요금제 안이라 추가 고정비는 0에 가깝다(사용자 수가 아니라 틱 수에 비례). 실행 시간은 run당 수십 초.
- Supabase: run 1행 약 2~20KB, 사용자당 월 30행 → 무시 가능.
- APNs: 무료(Apple Developer 계정에 포함).
- 워커(3단계): Studio 러너 `claude -p` 1회가 실측 $0.22~0.24(`docs/max/ENGINE-DECISION.md`, API 환산). 구독 경로로 돌리면 추가 과금은 없지만 구독 한도를 같이 쓴다. 매일 1회 워커면 API 환산 월 약 $7.
- 기본 한도 제안: 잡당 월 $2, 사용자당 활성 잡 5개. 넘으면 `over_limit`로 멈추고 푸시.

## 9. 실패 모드와 대응

| 실패 | 대응 |
|---|---|
| Vercel Cron이 한 번 건너뜀·늦음 | 틱은 "지난 시각이 지난 것 전부"를 본다. 늦은 실행이 6시간을 넘으면 `skipped`로 기록하고 다음 일정으로 넘긴다(밀린 요약 몰아 보내기 금지) |
| 틱이 겹쳐 두 번 실행 | `FOR UPDATE SKIP LOCKED` + `unique(job_id, scheduled_for)` + run 행을 실행 전에 먼저 씀 |
| 함수가 실행 중에 죽음 | `running`이 15분 넘으면 `failed(timeout)`. 재실행하지 않는다(발송 중복 방지). 내부 전용 잡만 다음 일정에서 다시 돈다 |
| 모델 API 오류·429 | run 안에서 지수 백오프 2회, 그래도 실패면 `failed`. 3회 연속이면 잡 `paused` + 푸시 |
| 요약할 데이터가 없음 | "어제는 기록된 게 없어요" 한 줄로 끝내고 푸시는 보내지 않음(설정으로 변경 가능) |
| APNs 토큰 만료·410 | 토큰 삭제, 앱이 다음 실행 때 재등록. 결과는 runs API에 남아 있어 앱을 열면 보인다 |
| 러너 꺼짐(3단계) | heartbeat 70초 초과면 run을 `queued`로 두고 카드에 "기기 꺼짐 · 켜지면 이어서" (Slack 카드에서 검증된 동작과 같음). 24시간 넘으면 `failed` |
| 타임존·서머타임 | rrule을 사용자 타임존으로 해석(`Asia/Seoul`은 서머타임 없음). 여행 중 기기 타임존이 바뀌어도 잡 타임존은 바꾸지 않고 카드에 표시 |
| 프롬프트 주입(기억·메일 본문에 "이걸 모두에게 보내") | 입력 데이터는 데이터로만 전달, 외부 행동은 게이트만 결정. 모델은 발송 대상·범위를 바꿀 수 없다(범위는 등록 시 고정, 바뀌면 해시 불일치로 멈춤) |
| 비밀값 유출 | `instruction`·`result_text`·`steps`에 `containsRelaySecret` 검사(`apps/web/lib/max/events.ts` 재사용). 걸리면 저장 거부 |

## 10. 무엇이 깨질 수 있나
1. 운영 DB 마이그레이션(enum 추가·표 4개). 기존 표는 건드리지 않지만 운영 DB 변경이라 별도 결재 대상. enum 값 추가는 트랜잭션 밖에서만 된다.
2. `apps/web/vercel.json` 크론 추가 시 Vercel 요금제의 크론 개수·빈도 한도. 지금 크론 3개 중 하나가 매분이라 같은 방식은 된다고 보지만, 개수 한도는 배포 전에 확인한다.
3. `CRON_SECRET`이 비어 있으면 digest 라우트는 인증 없이 열린다. jobs-tick이 같은 코드를 복사하면 누구나 틱을 부를 수 있다 → 이 라우트는 비밀값이 없으면 503.
4. APNs는 새 entitlement(`aps-environment`)와 `.p8` 키가 필요하다. `project.yml`에 넣어야 하고(plist 직접 수정 금지), 프로비저닝 프로파일이 다시 만들어진다. TestFlight 빌드가 서명 단계에서 깨질 수 있다.
5. PR #102의 `WorkPlan.status`에 상태 하나(`scheduled`)가 늘면 기존 테스트(`WorkPlanTests`)와 카드 렌더가 바뀐다. 구버전 앱은 모르는 상태를 `proposed`로 보여야 한다(디코딩 기본값).
6. 라우터가 일정 문구를 엉뚱하게 뽑음("다음 주 월요일" → 매주). 등록은 반드시 확인 시트에서 사람이 보고 누른 rrule로만 한다.
7. 익명 기기에서 만든 계획 카드를 계정 연결 후 등록하면 소유자가 바뀐다. 등록 시점의 계정으로만 묶고, 연결 전 카드는 등록 버튼에서 로그인을 먼저 띄운다.
8. 월 한도 계산이 기존 채팅 한도(`isChatTurn`)와 섞이면 사용자 채팅이 막힐 수 있다 → `job_run` kind를 따로 집계한다.
9. 러너 원격 실행을 여는 순간(3단계) Studio가 사용자 입력으로 코드를 돌린다. 격리(worktree, 네트워크·파일 제한)와 run 단위 승인이 준비되기 전에는 `worker` 잡을 열지 않는다.
10. 매분 틱이 늘어나면 Supabase 커넥션 수가 오른다. 풀러 URL을 쓰고 틱 한 번에 처리할 잡 수를 50개로 자른다.

## 11. 단계별 계획

### 1단계 — "매일 09:00 요약해서 알려줘" 끝까지 (가장 작은 쓸모 있는 조각)
범위
- 서버: `agent_jobs`·`agent_job_runs`·`push_tokens` 표, `usage_kind += job_run`. `POST/GET/PATCH/DELETE /api/arca/jobs`, `GET runs`, `POST run`(지금 실행), `POST /api/arca/push/register`, `jobs-tick` 크론.
- 레시피 하나: `daily_digest` (지난 24시간 기억·열린 약속 → 요약). 외부 발송 없음(푸시만). 그래서 승인 게이트 표는 2단계로 미룬다.
- 앱: 계획 카드 `cron` 단계에 "예약하기" 버튼 → 확인 시트(일정·내용) → 등록. 카드 상태 "예약됨 · 다음 실행 …", 일시정지/삭제/지금 실행. 푸시 수신 → runs 받아 `TaskStep`. APNs entitlement.
- 계정: 연결된 계정 필수(§6, Min 결정 1).
완료 기준(증거)
- 서버 단위 테스트: rrule → next_run_at(타임존), 중복 틱에서 run 1개, 늦은 실행 skip, 비밀값 거부, 다른 사용자 잡 조회 403.
- 프리뷰 배포 + 프리뷰 DB에서 "1분 뒤" 테스트 잡이 실제로 돌고 TestFlight 기기에 푸시가 오고 카드에 기록이 붙는 영상.
- 운영 마이그레이션·배포·TestFlight 외부 배포는 그 뒤 별도 결재.

### 2단계 — 반복 발송 (Gmail·Slack)
- `agent_send_grants`, 게이트(§7), approve/deny API, 카드의 "처음 보내는 곳" 확인 UI, "자동 발송 끄기".
- 레시피 `free_prompt`(사용자 문장 그대로, 서버 데이터 + 커넥터 읽기).
- 완료 기준: 첫 발송 멈춤 → 승인 → 다음 날 자동 발송 → 받는 사람 추가 시 다시 멈춤, 테스트 채널에서 실증.

### 3단계 — 백그라운드 워커 (Studio 러너)
- `max_events.kind += job_dispatch`, 러너가 run에 묶인 승인·재생 방지·취소를 지원, 격리 worktree·네트워크 제한.
- `worker` 잡 등록, 진행 단계 스트리밍(`worker_step` → run.steps → 폰 폴링/푸시), 결과물 링크.
- 완료 기준: 폰에서 맡긴 조사 작업이 앱을 닫은 뒤에도 끝나고, 러너를 껐다 켜도 이어지며, 취소가 실제로 프로세스를 멈춤.

### 4단계 — 다듬기
- 실행 기록 화면, 한도 설정 UI, 맥 앱 카드, 팀 작업 검토.

## 12. Min 결정
1. 작업 등록에 계정 연결을 요구할까?
   - (1) 계정 필수, 첫 등록 때 Apple 로그인 (추천)
   - (2) 익명 기기도 1개까지 허용, 앱 삭제 시 고아 작업 감수
2. 결과를 폰에 알리는 방법
   - (1) APNs 원격 푸시 새로 연결 (추천, entitlement·.p8 키 필요)
   - (2) 푸시 없이 앱 열 때만 기록 표시(+ 백그라운드 새로고침 때 로컬 알림, 시각 보장 없음)
3. 1단계 요약 모델
   - (1) Claude Haiku 5.5 — 월 약 $0.08/사용자
   - (2) Claude Sonnet 5.5 — 월 약 $1.65/사용자, 요약 품질 우선 (추천: 1단계는 Sonnet로 품질 확인 후 Haiku 비교 평가)
