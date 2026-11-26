# Arca Proactivity Engine

2026-11-27 KST · Core Autonomous Loop Specification

Arca는 사용자가 요청하기 전에 회의, 일정, 메시지에서 후속 작업을 찾는다. 허용된 범위 안에서 초안을 준비하고, 외부로 보내거나 결정이 필요한 단계에서 사용자에게 승인을 요청한다.

이 문서는 2단계로 밀려 있던 크론·선제 브리프·자동 선제작·자가 복구·취향 학습을 **Arca v3의 1급 코어 엔진(`ProactiveEngine`)**으로 끌어올리는 계약이다.

---

## 1. 4대 무입력 이벤트 트리거 (Event Bus + Heartbeat)

| 트리거 | 발동 시점 | Arca가 안 물어보고 먼저 끝내는 일 (Tier 0) | 사용자에게 보이는 결과 (Tier 1) |
| --- | --- | --- | --- |
| `recording.finalized` | 회의·통화 녹음 전사 확정 직후 | 화자·참석자 매칭 → 양방향 약속 후보 추출 → **`내가 할 일` 중 초안 가능한 항목을 T3 V2 / `TaskDesk`로 `draft_only` 선제작** | 채팅/우측 패널에 `"초안 2개 준비해 뒀어요 · 보낼까요?"` 1탭 카드 |
| `calendar.t_minus_5m` | 승인된 캘린더 일정 시작 5분 전 | 참석자 Dossier 조회 → 직전 회의 결정 + 열린 약속(내가 할 일/받을 일) 조회 → 3줄 브리프 합성 | 잠금화면엔 `"미팅 브리프 준비됨"`만, 앱 안엔 근거 링크 포함 3줄 카드 |
| `inbound.arrived` | 메일·슬랙·DM·공유 스크린샷 도착 | 노이즈·자동알림 필터 → 일정/마감/요청 추출 → 답장 초안·일정 후보 선제작 | 중요도 임계치 통과 건만 `"확인할 일"` 레일에 조용히 적재 |
| `heartbeat.tick` | 15분 주기 + 아침(08:30)/저녁(21:00) | ① 연체 임박 약속 감지 ② 5분 이상 멈춘 실행 노드 점검 ③ 오프라인 outbox(`one-ledger`) 플러시 ④ Give-First 기회 스캔 | **알릴 가치가 있을 때만** 요약 1장(없으면 완전 침묵) |

---

## 2. "할까요?" 금지 → 3단계 자율 경계 (Autonomy Tiers)

| 등급 | 원칙 | 허용 행동 | 승인/알림 규칙 |
| --- | --- | --- | --- |
| **Tier 0 · Silent Auto** | 되돌릴 수 있고 외부 부작용 0 | 수집·기억 저장·Dossier 재생성·브리프 생성·로컬 코드 수정/테스트·메일/메시지/문서 **초안 선제작**·오프라인 outbox 동기화 | **묻지 않고 자동 실행**, 시끄러운 알림 금지 |
| **Tier 1 · 1-Tap Ready** | 외부 세계에 흔적이 남지만 복구 가능 | 초안 메일/슬랙 발송, 승인된 Git push·초안 PR, 캘린더 초대 전송 | **다 준비된 상태**로 대상·본문·만료가 적힌 1탭 승인 카드만 제시 |
| **Tier 2 · Hard Stop** | 금전·삭제·대외 공개 | 결제·송금·주문·파일/계정 삭제·공개 배포·프로덕션 머지 | 무조건 중단 + 사람 명시적 결재 필수 |

---

## 3. Self-Healing 실행 루프 (실패 보고 전 자가 복구)

단순 1회 실패로 사용자에게 `"실패했어요"`를 던지지 않는다.

1. **Transient Retry (최대 2회):** 429/5xx/일시 네트워크 끊김은 지수 백오프로 조용히 재시도.
2. **Safe Fallback Escalation:**
   * API/MCP가 막히거나 400/권한 제약이 걸리면 → **Aside-grade 브라우저 경로** 또는 대체 허용 모델 경로로 1회 자동 전환(외부 전송 시작 전, 구독 전용 가드 유지).
   * T3 Harness 데몬(`:4733`)이 꺼져 있으면 → 로컬 `TaskDesk` + `one-ledger` outbox로 무중단 폴백.
3. **Structured Escalation (진짜 사람만 풀 수 있을 때):**
   * CAPTCHA/생체인증/2FA/결제/모호한 의사결정에서만 멈추고, **"어디서 막혔는지 1줄 + 바로 고를 선택지 1·2·3"**을 띄운다.

---

## 4. Attention Budget (시끄러운 봇 방지 엔진)

프로액티브 에이전트가 망하는 1순위 이유는 **알림 피로(Spam)**다. 모든 선제 노출은 `AttentionBudget` 게이트를 통과해야 한다.

* **일일 선제 푸시 상한:** 기본 **하루 최대 5건** (미팅 5분 전 브리프는 별도 버킷).
* **조용한 시간 (Quiet Hours):** 기본 `23:00–07:30` 로컬 시간대 — Tier 0 백그라운드 작업(수집·초안·동기화)은 계속 돌되 푸시/배너는 아침 브리프로 묶는다.
* **자동 침묵 강등 (Silent Downgrade):** 사용자가 **같은 유형(`category`)의 선제 카드를 2회 연속 무시/닫기**하면 해당 유형은 자동으로 `silent_only`로 강등되어 푸시하지 않고 인앱 레일에만 조용히 남는다.
* **중복 억제 (Dedupe Key):** `(triggerKind, entityKey, windowBucket)` 고유 키로 동일 미팅·동일 약속·동일 메일에 대한 중복 알림 0건을 보장한다.

---

## 5. 무의식 취향 학습 (`Implicit TASTE Loop`)

사용자가 매번 "이렇게 해줘"라고 가르치지 않아도, 행동 자체가 학습 신호가 된다.

1. **초안 수정 Diff:** Arca가 선제작한 초안을 사용자가 고쳐서 보냈다면 → 톤·길이·호칭 차이를 `TASTE` 관찰 로그에 1줄 기록.
2. **커스텀 반응 글리프 & 하이라이트:** `기억` / `좋음` / `반려` / `긁기` 제스처가 `one-ledger`에 즉시 누적.
3. **2회 누적 승격:** 같은 계열 신호가 2회 이상 쌓이면 `TASTE.md` 후보로 제안 → 소유자 확인 후 Git 커밋으로 고정, 다음 턴부터 시스템 프롬프트에 5~10줄만 발췌 주입.

---

## 6. 클라이언트 & 서버 구현 계약

* **Swift (`ArcaVoiceKit`):** `Intelligence/ProactiveLoop.swift`
  * `ProactiveLoop` (`@MainActor @Observable`): 15분 Heartbeat, `onRecordingFinalized(title:actionItems:)` 자동 선제작 트리거, `evaluatePreMeetingBrief(personName:startsAt:)` 5분 전 브리프 트리거, `AttentionBudget` (일일 상한·조용한 시간·2회 무시 자동 강등·중복 억제).
* **Harness v3 Server (`:4733`):** `HeartbeatScheduler`가 15분 주기로 커넥터 증분 수집 → `brain_db` 갱신 → `one-ledger` 동기화 → SSE 이벤트(`proactive.brief`, `proactive.draft_ready`)를 Mac/iOS/Telegram으로 브로드캐스트.
