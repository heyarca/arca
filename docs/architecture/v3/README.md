# Arca v3 아키텍처

> 2026년 11월 26일 기준 설계 기록입니다. 현재 구현 및 빌드 방법은 [저장소 README](../../../README.md)를 참고하세요.

이 문서는 대화와 회의에서 나온 약속을 사람별로 기록하고, 작업 진행 상황을 대화 안에서 보여 주며, 외부 작업 직전에 사용자 승인을 받는 흐름을 설명합니다.

전체 구조는 `arca-master-architecture.html`에서, 각 구성 요소의 동작은 아래 설계서에서 확인할 수 있습니다.

---

## 1. 파일 구성 & 읽는 순서

| 파일 | 대상 | 핵심 내용 |
| --- | --- | --- |
| [`arca-master-architecture.html`](./arca-master-architecture.html) | 준호님 (브라우저 오픈) | 외부 CDN 없는 단일 HTML 인터랙티브 다이어그램 — ① 7계층 스택 + 80/20 필터 ② 인간관계 OS 5대 엣지 ③ 긁고 반응하기 라이브 데모 |
| [`ARCHITECTURE.md`](./ARCHITECTURE.md) | 실행 코어 & 인프라 | **Arca Harness v3**: T3 Orchestrator V2(`EventSink`·`EffectOutbox`·Codex App Server) + 동적 비용 최적화 라우터(구독 풀, 추가 API 과금 0원 목표) + 멀티 서피스(Mac/iOS/Desktop/Telegram) + 11/27~12/1 일정 |
| [`MEMORY-ENGINE.md`](./MEMORY-ENGINE.md) | 메모리 & DB 엔진 | **컬렉션당 단일 SQLite WAL** (Bi-temporal Graph + FTS5 + `sqlite-vec`) + Local-First 기기 동기화 + 50ms Living Dossier + 골든셋 28문항 평가 기준 |
| [`PROACTIVITY-ENGINE.md`](./PROACTIVITY-ENGINE.md) | 자율 선제 루프("알잘딱") | 4대 무입력 트리거(`recording.finalized`/`calendar.t_minus_5m`/`inbound.arrived`/`heartbeat.tick`) · Tier 0/1/2 자율 경계 · Self-Healing · Attention Budget · 무의식 취향 학습 |
| [`BROWSER-ENGINE.md`](./BROWSER-ENGINE.md) | Aside급 브라우저 실행기 | Aside 역분석(MV3 확장 + CDP + 접근성 트리 `@eN`) 기반 Tier A(실제 로그인 Aside 프로필) + Tier B(WKWebView DOM ref) + 공통 1탭 승인 |
| [`RELATIONSHIP-OS.md`](./RELATIONSHIP-OS.md) | 제품 UX & 제스처 계약 | **인간관계 OS 5대 코어 엣지** (Zero-Entry 수집 · 양방향 약속 원장 · 50ms Living Dossier · 미팅 5분 전 3줄 브리프 · T3 선실행/1탭 승인) + **Highlight & Emoji-Action** (`UTF-8` 바이트 좌표 · 이모지 반응 · 상태 글리프) |

---

## 2. 설계 당시의 구현 범위

- **작업 실행:** T3 Orchestrator V2의 이벤트 처리와 작업 관리 기능을 활용한다. 당시에는 클라이언트 계약을 정의했고 로컬 Harness v3 데몬 연결은 남아 있었다.
- **대화:** 작업이 진행 중이어도 새 메시지를 보낼 수 있고, 대화 안에서 작업 카드로 진행 상황을 확인한다.
- **기억과 승인:** 당시에는 `one-ledger`가 실행 중이었다. 관계 기록, 회의 후속 작업 초안, 사용자 승인과 정기 브리핑은 아래 설계에서 구체화한다.

### 당시 남은 과제
1. **Harness v3 로컬 브리지 데몬 (`:4733` → T3 V2 `orchestration.dispatchCommand`):** 클라이언트(`HarnessV3Client.swift`)는 준비됐고, 서버 브리지 실가동이 11/27 1일차 핵심.
2. **Bi-Temporal SQLite Brain + Local-First Sync + 커넥터:** 현재 `one-ledger` HTTP 단일 원장은 라이브이나, `claims`/`promises`/`sqlite-vec` + Calendar/Gmail/Slack Zero-Entry 파이프라인 연결 필요.
3. **고신뢰 브라우저 실행기:** ARCA Cloud HTTP 400(OpenAI 프록시 호환)은 수정 완료했으나, 브라우저 자율 실행은 DOM 접근성 트리 + Playwright/구독 모델 라우팅 결합 필요.
4. **Proactive Wakeup 루프:** 미팅 5분 전 푸시 브리프·녹음 종료 즉시 선제작 초안·`TASTE.md` 자동 승격 크론.

---

## 3. Agent Context (준호님 에이전트용 빠른 컨텍스트)

```yaml
architecture_version: "arca-v3-2026-11-26"
execution_core:
  orchestrator: "T3 Orchestrator V2 (pinned commit 8bbdd3366783449884645243a5b77666cb00844b)"
  harness_api:
    - "POST /v3/runs"
    - "GET  /v3/runs/:id"
    - "GET  /v3/runs/:id/events (SSE + Last-Event-ID)"
    - "POST /v3/runs/:id/messages"
    - "POST /v3/runs/:id/stop"
    - "POST /v3/approvals/:id/respond"
    - "POST /v3/gestures (highlight UTF-8 byte-span | emoji reaction)"
    - "GET  /v3/threads/:id/annotations"
    - "GET  /v3/relationship/people/:id"
    - "GET  /v3/relationship/promises"
    - "POST /v3/relationship/commands"
    - "GET  /v3/relationship/briefs/:id"
memory_core:
  ssot: "Per-collection SQLite WAL (personal_min, personal_juno, team_shared) + FTS5 trigram + sqlite-vec"
  projection: "Obsidian Markdown wiki (read/edit via idempotent commandId) + TASTE.md in Git"
  live_unified_ledger: "one-ledger v1.1.1 HTTP service (boot / recall / remember + offline outbox)"
  latency_targets:
    living_dossier_p95_ms: 50
    turn_recall_p95_ms: 200
    event_to_dossier_p95_ms: 5000
native_app_v3_modules_reference:
  kit_core:
    - "ArcaVoiceCore/OneLedgerClient.swift"
    - "ArcaVoiceCore/HarnessV3Client.swift"
    - "ArcaVoiceCore/ProviderQuota.swift"
    - "Store/RelationshipModels.swift"
    - "Intelligence/RelationshipEngine.swift"
  swiftui_surfaces:
    - "Features/Shared/MacCommandPaletteView.swift (Cmd+K)"
    - "Features/Tasks/WorkflowGraphView.swift (Cmd+Opt+G right rail + iOS sheet)"
    - "Features/Brain/LivingDossierView.swift (50ms Dossier + 2-way Promises + 3-line Brief)"
    - "Features/Chat/ChatGestureViews.swift (bespoke Arca vector glyphs, highlight & status)"
    - "Features/Browser/BrowserAgent.swift (ARCA Cloud JSON-schema compat fix)"
design_invariants:
  product_name: "Arca (not ARCA in user-facing copy)"
  accent_color: "#FF6000 ember (zero system blue)"
  appearance: "Adaptive system light/dark"
  honesty_rule: "Never fabricate unknown facts, dates, or quota numbers; show Unverified"
  approval_boundary: "Local read/edit/test/draft auto; external push/PR/send/pay require 1-tap approval receipt"
```

---

## 4. 11/27 – 12/15 공동 실행 로드맵

1. **11/27 (Day 1):** 격리 T3 V2 + Harness `/v3/runs` 브리지 가동, 민성·준호 각자 Codex 로그인 경로·워크트리 검증
2. **11/28 (Day 2):** 동적 라우터 + 읽기 브레인(`find_meetings` / `find_people` / `list_promises`) + 데스크톱/앱 SSE 노드 그래프 실연결
3. **11/29–30 (Day 3–4):** Telegram DM + Mac/iOS 앱 동일 작업 ID 실기기 교차 검증 + 테스트 초안 PR 승인 영수증
4. **12/1:** 내부 실사용 개시 → **12/2–12/15:** 긁고 반응하기 · 5분 전 브리프 · 양방향 약속 원장 실기기 검증
