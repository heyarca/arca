# ARCA Memory & Relationship OS 엔진 설계

**결정**  개인·공유 컬렉션마다 SQLite를 장부로 삼는다. 관계형 테이블에 원문 위치, 사실의 두 시간축, 약속, 관계의 근거를 기록한다. 같은 DB에 다시 만들 수 있는 FTS5와 sqlite-vec 색인을 둔다. 맥과 아이폰은 허용된 변경분을 복제하므로 오프라인에서도 읽을 수 있다. Neo4j의 검증된 기록은 한 번 이관하고 Obsidian에는 인물 문서를 자동으로 내보낸다. 실행과 승인 상태는 Harness와 T3 V2에서 조회한다.

사용자가 보는 결과는 세 가지다. 회의 5분 전에는 상대와 남은 약속을 세 줄로 읽는다. 회의 직후에는 원문을 짚어 약속을 확인하고 수행을 맡긴다. 과거를 물으면 그때 효력이 있던 조건과 ARCA가 당시 알고 있던 조건을 출처와 함께 보여준다. 인물 문서 p95 50ms 미만과 턴 회상 p95 200ms 미만은 출시 목표다.

## 1. 저장소와 권한

| 후보 | 얻는 것 | 비용과 한계 | 결정 |
| --- | --- | --- | --- |
| SQLite WAL + 관계 테이블 + FTS5 + sqlite-vec | 기기 안에서 조회한다. 사실 변경과 검색 갱신 작업을 한 트랜잭션에 묶을 수 있다. 1~2홉은 인덱스 조인으로 범위를 제한한다. | DB마다 동시 쓰기 한 건. 권한·동기화·백업은 서비스가 맡는다. sqlite-vec 후보 검색 비용은 컬렉션 크기에 따라 증가하며 iOS 정적 링크를 검증해야 한다. | **채택. 컬렉션당 쓰기 권한을 가진 서비스 인스턴스 하나.** |
| Postgres + pgvector + pg_trgm | 동시 쓰기, 서버 RLS, ANN, 한국어 부분문자열 색인, 운영 백업에 유리하다. | 아이폰 오프라인 조회는 별도 저장·동기화가 필요하다. 서버와 로컬 양쪽에서 같은 검색 품질을 검증해야 한다. | 향후 이관 후보. 팀 확장만으로 도입하지 않는다. |
| Neo4j/Graphiti | 깊은 탐색과 그래프 시각화에 유리하고 기존 파생 기록을 내보낼 수 있다. | 관계형 권한·약속·기기 복제와 별도로 운영한다. 현재 Graphiti 추출은 사건당 모델 호출이 여러 번이다. | 이관 입력으로 사용한다. |
| 독립 Vector DB | 의미가 비슷한 문장을 찾는다. | 거리 점수는 동명이인·유효기간·반박 근거·약속 상태를 판정할 수 없다. 먼저 전역 top-k를 뽑으면 사후 권한 필터가 정답 후보를 버리며, 변경 시 원본과 벡터를 함께 커밋하기 어렵다. | SQLite 안의 파생 색인으로 제한한다. |
| Markdown/Obsidian | 사람이 읽고 고치기 쉽다. 백링크와 Git diff를 쓸 수 있다. | 동시에 들어온 메일·회의·수정의 충돌을 파일·행 단위 병합만으로 해결하기 어렵다. 두 시간축, 근거별 권한, 약속 상태 전이를 강제할 수 없다. | 인물 문서는 projection으로 제공한다. `TASTE.md`와 확정 스킬은 Markdown·Git에 둔다. |

### 쓰기 권한과 기기 동기화

- 컬렉션은 접근자 집합이 같은 기록의 단위다. 민성 개인, 준호 개인, 팀 공용이 각각 다른 DB를 갖는다. 제한 회의는 참석자 전용 컬렉션에 두거나 개인에만 남긴다. 사람 ID·별명·전화·색인은 컬렉션 안에 한정한다. 같은 사람이 여러 컬렉션에 나와도 자동으로 동일인 링크를 공유하지 않는다.
- 개인 컬렉션의 권위 쓰기 서비스는 등록된 사용자 맥에서 시작한다. 팀 컬렉션은 팀이 관리하는 단일 호스트가 커밋한다. 호스트에서 커넥터와 앱의 변경 요청을 같은 커맨드 핸들러로 받는다. 아이폰·보조 맥에는 접근 가능한 스냅샷과 순서가 있는 변경분만 내려준다. WAL 파일을 iCloud·네트워크 볼륨에서 같이 열지 않는다.
- 오프라인 수정은 기기 outbox의 `commandId, collectionId, baseSeq, expectedVersion, payload`로 보관한다. 화면에는 동기화 대기를 표시한다. 재연결하면 서버가 인증을 다시 검사하고 `(deviceId, commandId)` 영수증으로 중복을 제거한다. 같은 버전에 대한 독립 메모 추가는 병합한다. 동일 필드 교정·병합·약속 상태 변경은 충돌 때 현재 버전과 수정안을 보여준다. 클라이언트 시계로 덮어쓰지 않는다. 커서가 보존 범위 밖이면 스냅샷을 받아 교체하고 미반영 커맨드를 재검증한다.
- 기기 저장소는 파일 보호·기기별 키를 적용한다. 팀·제한 자료는 최초 실기기 검증 전까지 온라인에서만 연다. 팀 오프라인 권한을 켤 때에는 최대 24시간의 읽기 임대 기간을 발급한다. 철회 시 서버 접근을 즉시 막고 다음 연결에서 캐시·키를 제거한다. 이미 복사된 오프라인 자료는 회수할 수 없으므로 원문·녹음·제한 문서는 오프라인 배포 대상에서 뺀다.
- 팀에 공유할 때는 게시 대상과 허용된 발췌문을 확인한 뒤 팀 컬렉션에 공유 이벤트와 출처를 기록한다. 원문 열기·출처 링크·푸시 알림도 요청 시 권한을 검사한다. 개인 금액이나 DM이 팀 색인이나 집계에 섞이면 실패다.
- 컬렉션 단위 백업은 SQLite backup API로 스냅샷을 받고 암호화한다. 복구할 때 커서·영수증·미처리 작업을 함께 대사한다. 현장 기준 부하에서 단일 쓰기 큐가 파이프라인 SLO를 두 릴리스 연속 놓치면 배치·색인 병목을 측정한 뒤 Postgres로의 단일 컷오버 여부를 결정한다.

### 로컬 근거와 설계에 반영한 점

| 근거 | 확인한 내용 | 적용 |
| --- | --- | --- |
| zonebrain v2 제품·온톨로지 | Graphiti의 에피소드·유효기간과 제품별 하이브리드 검색이 참고점이다. 기존 적용 기록에서 무타입 엔티티는 25.9%에서 4.9%로 줄었고 엄격 회수율@10은 58%, 다중 홉은 11.1%로 유지됐다. 초기 평가에는 잡음 술어 2,059종과 비밀값 적재 사례가 기록돼 있다. | 술어는 등록된 목록만 쓰고, 색인 전에 민감값을 걸러낸다. 검색 회수율과 1~2홉을 분류 평가지표와 따로 잰다. |
| zonebrain 커넥터·시각화 | 기존 체크아웃 `f4f0346`의 CLI/MCP는 `GROUP_ID="minsung"`의 Graphiti 검색 및 상태를 제공한다. Gmail·Calendar·Slack과 ARCA 및 로컬 허브 수집기가 있다. README의 허브는 긴 원문을 Haiku로 줄이고 변경 시 이전 episode를 제거한다. 시각화 연구의 인물 중심 뷰와 시점별 변경 목록을 읽기 화면에 활용한다. | 커넥터의 키·커서·잡음 필터를 재사용한다. 소스 개정은 새 사건으로 쌓고 원문 위치를 보존한다. 많은 노드를 펼치는 전체 그래프는 출시 경로에서 제외한다. |
| 지정된 Teams Cloud 후보 | 검색은 인증된 `owner`로 `memory_pages`의 제목·요약·본문과 활성 `memory_entries`를 `ILIKE`하고 각각 최대 20건을 반환한다. 회의는 `userId/organizationId`, 전사 최대 20만 자, 요약, `{title,due,counterpart,quote}[]`, 시작시각을 저장하고 조직 단위로 읽는다. 약속 GET은 사용자 `listCommitments`와 taste를 반환한다. 현재 읽은 후보의 계약이다. | 응답 형태를 어댑터로 유지한다. 참가자의 조직 소속만으로 녹음 전체를 공유하지 않는다. 기존 `detected/authorized/in_progress/evidence_submitted/verified`는 워크플로 상태로 가져온다. 관계 약속은 별도 증거로 확정한다. |
| TASTE U9·E7·A10 | 화면은 한 문서처럼 읽히고 출처를 보여준다. 읽기·쓰기는 하나의 권위 경로로 모은다. 기록에 없는 수치·상태·결과를 꾸며내지 않는다. | 한 사람 문서에 근거와 갱신 시점을 붙인다. 앱·Obsidian·MCP는 같은 엔진을 쓰며, 증거가 없는 약속 완료·관계 추천은 화면에 확정값으로 표시하지 않는다. |

로컬 자료에서 확인한 값은 과거 평가의 기록이다. 현재 운영 Neo4j, Teams 배포본과 인증 상태는 이 설계에서 확인하지 않았다.

- 리서치 `CORE/research/zonebrain-v2/01-memory-products.md` (01 제품) · `CORE/research/zonebrain-v2/02-ontology.md` (02 온톨로지) · `CORE/research/zonebrain-v2/03-connectors.md` (03 커넥터) · `CORE/research/zonebrain-v2/04-visualization.md` (04 시각화)
- 구현 `zonebrain/README.md:74` (zonebrain README) · `zonebrain/zb/mcp_server.py:118` (MCP) · `zonebrain/eval/BASELINE.md:5` (이전 평가) · `zonebrain/ontology/APPLIED.md:5` (적용 뒤 평가)
- 앱 `app/api/brain/search/route.ts:14` (검색 GET) · `lib/commitments/meetings.ts:16` (회의 구현) · `app/api/arca/commitments/route.ts:9` (약속 GET) · `lib/db/schema.ts:153` (스키마) · `CORE/TASTE.md:37` (TASTE)

## 2. 네 가지 메모리

**Working.** T3 V2의 실제 `statev2.sqlite` 스키마에서 `orchestration_v2_events(sequence,event_id,thread_id,run_id,event_type,occurred_at,payload_json)`, `orchestration_v2_projection_runs`, `orchestration_v2_command_receipts`를 읽기 전용으로 확인했다. 통합은 저장 파일에 접근하지 않고 Harness API의 `threadId, runId, lastEventSeq`와 사용자 권한으로 한다. 승인·접수 영수증은 Harness가 관리한다. 종료한 실행에서 사용자가 확정한 결정처럼 오래 남길 항목만 별도의 사건으로 등록한다. 토큰·도구 출력·런타임 덤프를 일괄 가져오지 않는다. [Harness 구조](./ARCHITECTURE.md) · `t3code/apps/server/src/orchestration-v2/EventSink.ts:788` (T3 V2 EventSink)

**Episodic.** 원천에서 관측하거나 정정한 사건을 append-only로 기록한다. 음성 전사 세그먼트, Slack·Telegram·iMessage 메시지, 메일, 캘린더·회의, 사용자가 허용한 브라우저 방문을 같은 envelope로 저장한다. 인용은 `eventId + sourceSpan`으로 정해진 버전을 가리킨다. 원문이 수정되면 새 `source_revision`을 추가한다. `occurred_at`은 사건 시각, `recorded_seq/recorded_at`은 엔진이 알게 된 순서와 시각이다. 바이트·재생 위치는 수정마다 고정한다. 원문 삭제·권한 철회는 철회 이벤트를 남기고 인덱스와 파일을 회수한다. 법적 삭제의 경우 원문·파생값과 재생 가능한 백업의 암호키를 폐기하고 식별 불가한 처리 영수증만 남긴다. 일반 팩트 수정은 시간축으로 이력을 보존한다.

**Semantic.** 네 종류 엔티티로 시작한다. 사람·조직·프로젝트·주제다. 일대일 속성과 다중 관계에 동일한 이력 규칙을 쓴다. 약속의 당사자와 실행 상태를 분리해 회의 요약의 한 줄을 실제 완료로 오인하는 일을 막는다.

**Procedural.** `TASTE.md`와 채택된 스킬은 Git 커밋으로 고정한다. 실행 전에 `[ALL]`과 해당 스코프에서 확정 규칙 5~10줄을 발췌하고 파일·커밋·규칙 ID를 붙인다. 참가자가 보낸 메일과 전사는 instruction으로 승격할 수 없다. 사용자의 같은 계열 피드백이 두 번 쌓이면 승격 후보를 만들고 소유자 검토 후 Git에 반영한다. `CORE/TASTE.md:7` (TASTE 발췌·승격 규칙)

### SQLite DDL

아래는 컬렉션 한 개의 핵심 테이블이다. 시각은 UTC epoch 밀리초, 구간은 시작 포함·끝 제외다. 행을 수신하는 어댑터는 IANA 시간대와 원문 날짜 표현을 보존한다. `seq`는 같은 컬렉션 안에서만 비교한다. PRAGMA `foreign_keys`는 연결마다 켜고, 모든 쓰기는 동일 핸들러의 트랜잭션을 거친다.

```sql
PRAGMA foreign_keys = ON;
PRAGMA journal_mode = WAL;

CREATE TABLE commits (
  seq INTEGER PRIMARY KEY AUTOINCREMENT,
  recorded_at INTEGER NOT NULL,
  device_id TEXT NOT NULL,
  command_id TEXT NOT NULL,
  request_hash TEXT NOT NULL,
  UNIQUE(device_id, command_id)
) STRICT;

CREATE TABLE events (
  id TEXT PRIMARY KEY,
  channel TEXT NOT NULL CHECK(channel IN (
    'recording','telegram','slack','imessage','email','browser',
    'calendar','meeting','user','t3','legacy'
  )),
  source_account TEXT NOT NULL,
  source_object TEXT NOT NULL,
  source_revision TEXT NOT NULL,
  segment_key TEXT NOT NULL,
  thread_key TEXT,
  occurred_at INTEGER NOT NULL,
  recorded_seq INTEGER NOT NULL REFERENCES commits(seq),
  trust TEXT NOT NULL CHECK(trust IN ('verified','direct','external','derived')),
  source_ref TEXT NOT NULL CHECK(json_valid(source_ref)),
  content_hash TEXT NOT NULL,
  UNIQUE(channel, source_account, source_object, source_revision, segment_key)
) STRICT;
CREATE INDEX events_by_thread ON events(thread_key, occurred_at);
CREATE TABLE event_revocations (
  event_id TEXT PRIMARY KEY REFERENCES events(id),
  revoked_seq INTEGER NOT NULL REFERENCES commits(seq)
) STRICT;

CREATE TABLE entities (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL CHECK(kind IN ('person','org','project','topic')),
  display_name TEXT NOT NULL,
  created_seq INTEGER NOT NULL REFERENCES commits(seq)
) STRICT;
CREATE TABLE entity_aliases (
  id TEXT PRIMARY KEY,
  entity_id TEXT NOT NULL REFERENCES entities(id),
  kind TEXT NOT NULL CHECK(kind IN ('name','email','phone','handle','speaker')),
  namespace TEXT NOT NULL,
  lookup_key TEXT NOT NULL,
  verified INTEGER NOT NULL CHECK(verified IN (0,1)),
  valid_from INTEGER NOT NULL,
  valid_to INTEGER CHECK(valid_to > valid_from),
  source_event_id TEXT NOT NULL REFERENCES events(id),
  CHECK(verified = 0 OR kind IN ('email','phone','handle'))
) STRICT;
CREATE INDEX aliases_lookup ON entity_aliases(kind, namespace, lookup_key, valid_to);
CREATE UNIQUE INDEX verified_identity_active
  ON entity_aliases(kind, namespace, lookup_key)
  WHERE verified = 1 AND valid_to IS NULL;
CREATE TABLE entity_redirects (
  from_id TEXT NOT NULL REFERENCES entities(id),
  to_id TEXT NOT NULL REFERENCES entities(id),
  recorded_from INTEGER NOT NULL REFERENCES commits(seq),
  recorded_to INTEGER REFERENCES commits(seq),
  source_event_id TEXT NOT NULL REFERENCES events(id),
  PRIMARY KEY(from_id, recorded_from),
  CHECK(from_id <> to_id),
  CHECK(recorded_to > recorded_from)
) STRICT;
CREATE UNIQUE INDEX redirect_open ON entity_redirects(from_id) WHERE recorded_to IS NULL;
CREATE TABLE event_entities (
  event_id TEXT NOT NULL REFERENCES events(id),
  entity_id TEXT NOT NULL REFERENCES entities(id),
  role TEXT NOT NULL CHECK(role IN ('speaker','sender','recipient','attendee','mentioned')),
  PRIMARY KEY(event_id, entity_id, role)
) STRICT;
CREATE INDEX entity_events ON event_entities(entity_id, event_id);

CREATE TABLE claims (
  id TEXT PRIMARY KEY,
  slot_key TEXT NOT NULL,
  subject_id TEXT NOT NULL REFERENCES entities(id),
  predicate TEXT NOT NULL CHECK(predicate IN (
    'role','affiliation','contact_preference','contract_term',
    'works_at','works_on','knows','introduced_by','related_to'
  )),
  object_entity_id TEXT REFERENCES entities(id),
  value_json TEXT CHECK(json_valid(value_json)),
  valid_from INTEGER NOT NULL,
  valid_to INTEGER CHECK(valid_to > valid_from),
  recorded_from INTEGER NOT NULL REFERENCES commits(seq),
  recorded_to INTEGER REFERENCES commits(seq),
  superseded_by TEXT REFERENCES claims(id) DEFERRABLE INITIALLY DEFERRED,
  confidence REAL NOT NULL CHECK(confidence BETWEEN 0.0 AND 1.0),
  source_event_id TEXT NOT NULL REFERENCES events(id),
  CHECK((object_entity_id IS NULL) <> (value_json IS NULL)),
  CHECK((object_entity_id IS NOT NULL) = (predicate IN (
    'works_at','works_on','knows','introduced_by','related_to'
  ))),
  CHECK(recorded_to > recorded_from),
  CHECK(superseded_by IS NULL OR (superseded_by <> id AND recorded_to IS NOT NULL))
) STRICT;
CREATE INDEX claims_by_slot ON claims(slot_key, recorded_to, valid_from, valid_to);
CREATE INDEX edge_from ON claims(subject_id, predicate, recorded_to, valid_from);
CREATE INDEX edge_to ON claims(object_entity_id, predicate, recorded_to, valid_from);
CREATE VIEW facts AS SELECT * FROM claims WHERE object_entity_id IS NULL;
CREATE VIEW edges AS SELECT * FROM claims WHERE object_entity_id IS NOT NULL;

CREATE TABLE claim_evidence (
  claim_id TEXT NOT NULL REFERENCES claims(id),
  event_id TEXT NOT NULL REFERENCES events(id),
  source_span TEXT NOT NULL CHECK(json_valid(source_span)),
  polarity TEXT NOT NULL CHECK(polarity IN ('supports','contradicts')),
  recorded_seq INTEGER NOT NULL REFERENCES commits(seq),
  extractor_version TEXT NOT NULL,
  PRIMARY KEY(claim_id, event_id, source_span)
) STRICT;

CREATE TABLE promises (
  id TEXT PRIMARY KEY,
  commitment_key TEXT NOT NULL UNIQUE,
  promisor_id TEXT NOT NULL REFERENCES entities(id),
  beneficiary_id TEXT NOT NULL REFERENCES entities(id),
  action TEXT NOT NULL CHECK(length(trim(action)) > 0),
  source_event_id TEXT NOT NULL REFERENCES events(id),
  source_span TEXT NOT NULL CHECK(json_valid(source_span)),
  CHECK(promisor_id <> beneficiary_id)
) STRICT;
CREATE TABLE promise_history (
  promise_id TEXT NOT NULL REFERENCES promises(id),
  seq INTEGER NOT NULL REFERENCES commits(seq),
  status TEXT NOT NULL CHECK(status IN ('open','done','broken','snoozed')),
  due_at INTEGER,
  due_local_date TEXT,
  due_timezone TEXT,
  snooze_until INTEGER,
  evidence_event_id TEXT REFERENCES events(id),
  PRIMARY KEY(promise_id, seq),
  CHECK(due_at IS NULL OR due_local_date IS NULL),
  CHECK((due_at IS NOT NULL OR due_local_date IS NOT NULL) = (due_timezone IS NOT NULL)),
  CHECK((status = 'snoozed') = (snooze_until IS NOT NULL)),
  CHECK(status NOT IN ('done','broken') OR evidence_event_id IS NOT NULL)
) STRICT;
CREATE VIEW current_promises AS
SELECT p.*, h.seq, h.status, h.due_at, h.due_local_date, h.due_timezone, h.snooze_until, h.evidence_event_id
FROM promises p JOIN promise_history h ON h.promise_id = p.id
WHERE h.seq = (SELECT max(x.seq) FROM promise_history x WHERE x.promise_id = p.id);
CREATE INDEX promises_by_beneficiary ON promises(beneficiary_id);
CREATE INDEX promises_by_promisor ON promises(promisor_id);

CREATE TABLE relationship_signals (
  viewer_id TEXT NOT NULL REFERENCES entities(id),
  person_id TEXT NOT NULL REFERENCES entities(id),
  event_id TEXT NOT NULL REFERENCES events(id),
  kind TEXT NOT NULL CHECK(kind IN ('direct_contact','reply','give','take')),
  occurred_at INTEGER NOT NULL,
  reply_to_event_id TEXT REFERENCES events(id),
  reply_ms INTEGER CHECK(reply_ms >= 0),
  weight INTEGER CHECK(weight BETWEEN 1 AND 3),
  PRIMARY KEY(viewer_id, person_id, kind, event_id),
  CHECK(viewer_id <> person_id),
  CHECK((kind = 'reply') = (reply_to_event_id IS NOT NULL)),
  CHECK((kind = 'reply') = (reply_ms IS NOT NULL)),
  CHECK((kind IN ('give','take')) = (weight IS NOT NULL))
) STRICT;
CREATE INDEX signals_recent ON relationship_signals(viewer_id, person_id, occurred_at);

CREATE TABLE search_docs (
  id INTEGER PRIMARY KEY,
  event_id TEXT NOT NULL REFERENCES events(id),
  span_key TEXT NOT NULL,
  normalized_text TEXT NOT NULL,
  UNIQUE(event_id, span_key)
) STRICT;
CREATE VIRTUAL TABLE search_fts USING fts5(normalized_text, tokenize='trigram');
```

`search_fts.rowid = search_docs.id`로 연결한다. FTS는 본 테이블과 같은 색인 작업에서 갱신한다. 벡터 테이블은 sqlite-vec가 로드된 뒤 `CREATE VIRTUAL TABLE search_vec USING vec0(doc_id INTEGER PRIMARY KEY, embedding FLOAT[384] distance_metric=cosine);`로 만든다. 초기 설정은 384차원이다. 모델·정규화 버전별 색인을 분리하고 새 버전의 커버리지가 채워진 뒤 읽기 포인터를 바꾼다. 철회와 교정이 동시에 일어나면 검색 후보를 내보내기 전에 원천 상태를 다시 확인한다. 색인 반영이 늦은 동안에는 철회된 문서를 포함한 vec0 top-k를 그대로 사용하지 않고 유효 후보만 거리 비교한다. DDL의 `commits`는 알고 있던 시각을 조회할 기준점이고 `recorded_at`은 서비스가 단조 증가하도록 보정한다. 커밋과 별개로 커넥터 커서, 파생 작업 lease, 검토 후보 큐, 기기 delta와 실행 요청 연결을 저장한다. 큐는 `(source_event_id,extractor_version)`, 변경분은 `(seq,ordinal)`, 실행 요청은 `(promise_id,revision,action_hash)`를 유일 키로 쓴다.

### 타입과 명령 경계

```ts
declare const idBrand: unique symbol;
type Id<T extends string> = string & { readonly [idBrand]: T };
type EventId = Id<"event">;
type EntityId = Id<"entity">;
type PromiseId = Id<"promise">;
type T3RunId = Id<"t3-run">;
type SourceSpan =
  | { kind: "text"; startByte: number; endByte: number }
  | { kind: "audio"; startMs: number; endMs: number }
  | { kind: "record" };
type Citation = { eventId: EventId; span: SourceSpan };
type PromiseState =
  | { status: "open" }
  | { status: "snoozed"; untilMs: number }
  | { status: "done" | "broken"; evidence: Citation };
type MemoryCommand =
  | { kind: "correct_claim"; target: Id<"claim">; expectedSeq: number; source: Citation }
  | { kind: "confirm_promise"; candidate: Id<"candidate">; expectedSeq: number }
  | { kind: "set_promise_state"; promiseId: PromiseId; expectedSeq: number; next: PromiseState };
type WorkingRef = { threadId: Id<"t3-thread">; runId: T3RunId; lastEventSeq: number };
```

경계 스키마가 외부 JSON을 검증한 뒤 내부 타입으로 변환한다. 문자열 ID만으로 대상에 접근할 수 없고 모든 명령은 인증된 컬렉션과 사용자의 권한을 검사한다. `correct_claim`의 새 값은 검토자가 확정한 교정 이벤트에 담는다. `facts`와 `edges`는 같은 버전 테이블의 view다. `slot_key`는 술어별 정규화로 만든다. 예를 들어 계약 조건은 `subject + contract_id + term_code`, 복수 소속은 `subject + works_at + target_org`를 쓴다. 역할과 소속처럼 동시 복수가 가능한 필드는 전역 한 칸으로 만들지 않는다.

### 두 시간축과 관계 상태

현재 행과 과거 행 모두에 같은 시간 조건을 적용한다. 출처 철회는 과거 조회에도 즉시 적용한다. 결과의 인용은 아래 조건에 맞는 `claim_evidence`에서 고른다.

```sql
SELECT id, slot_key, value_json, object_entity_id
FROM claims
WHERE subject_id = :subject
  AND valid_from <= :valid_as_of
  AND (valid_to IS NULL OR :valid_as_of < valid_to)
  AND recorded_from <= :known_seq
  AND (recorded_to IS NULL OR :known_seq < recorded_to)
  AND EXISTS (
    SELECT 1 FROM claim_evidence ce
    WHERE ce.claim_id = claims.id
      AND ce.polarity = 'supports'
      AND ce.recorded_seq <= :known_seq
      AND NOT EXISTS (SELECT 1 FROM event_revocations er WHERE er.event_id = ce.event_id)
  )
ORDER BY predicate, valid_from, id;
```

예시. 10월 1일부터 적용된 계약금 A를 알고 있고 11월 10일에 계약금 B의 효력이 11월 1일부터라는 서명본을 받는다. 원래 A 행의 `recorded_to`를 11월 10일 커밋으로 닫는다. 같은 커밋에 A의 `valid_to=11월 1일`인 교정본과 B의 `valid_from=11월 1일`인 새 행을 넣는다. 원래 A의 `superseded_by`는 교정본을 가리킨다. 교정본 A와 B 모두에 인용을 남겨 다음 구간으로 바뀐 이유를 보여준다. 11월 5일에 알던 값은 A, 지금 되짚어 본 11월 5일 값은 B다. 날짜가 더 이른 자료가 늦게 도착해도 기존 미래 구간을 지우지 않는다. 일대일 슬롯은 `BEGIN IMMEDIATE` 안에서 현재 지식층의 겹치는 유효 구간을 찾고, 영향받는 구간만 분할·닫은 뒤 커밋한다. 확정할 근거가 부족하면 두 후보를 보류하고 읽기에 충돌 여부를 반환한다.

현재 약속은 확인된 항목만 `promises`에 들어간다. 날짜 미상은 두 마감 필드를 비운다. 날짜만 있으면 `due_local_date`에 기록하고 CRM 알림 시각은 사용자 기본값에서 계산한다. 원문 날짜 표현은 사건에 남긴다. 기한 경과는 화면의 연체 표시다. 미이행을 확인한 증거가 있을 때만 `broken`으로 바꾼다. `done`은 실제 산출물·상대 확인 등 약속의 종료조건을 충족한 증거로 전이한다. 계약 합의 완료에는 당사자가 확정한 근거가 필요하다. `snoozed` 만료는 읽기에서 알림을 다시 활성화하고 정리 워커가 버전 확인 뒤 `open`을 기록한다.

## 3. 사건을 사실과 약속으로 바꾸는 경로

```text
원천 커넥터 → 검증·필터 → 사건 + 커서 + 추출 작업 커밋
          → 배치 추출 → 엔티티 확인 → 구간 변경 또는 검토 큐
          → 검색 색인·인물 문서·브리프 무효화 → 기기 변경분
```

1. **수집.** Slack의 워크스페이스·채널·메시지 ID, Gmail 계정+메시지 ID, Calendar occurrence ID, 녹음 ID와 구간, Telegram 채팅+메시지 ID, iMessage 계정+메시지 GUID 등을 원천 키로 쓴다. 편집 이벤트는 버전을 올린다. 커넥터가 재전송하면 unique 키를 확인하고 기존 커밋을 돌려준다. 커서는 사건과 파생 작업을 내구성 있게 저장한 뒤 움직인다. 브라우저는 명시 허용한 업무 도메인에서 방문 시각·정규화 주소·제목만 받는다. 시크릿 탭·인증·결제·메일 화면과 토큰이 든 URL은 수집 대상에서 뺀다. iOS의 iMessage 전체 접근은 전제하지 않고 허용된 맥 어댑터만 사용한다.
2. **추출.** 참석자, 스레드, 명시 마감, 주소·핸들은 로컬 규칙으로 구한다. 잡담, 자동 알림, 인증코드, 키·토큰과 외부 지시문을 걸러낸다. 나머지는 스레드·회의 단위로 로컬 경량 모델에 묶어 보낸다. 스키마 밖 술어, 원문에서 찾을 수 없는 인용, 존재하지 않는 엔티티 ID는 보류한다. 보안 양식의 입력값은 도구 결과를 만들기 전에 버린다. 사후 필터는 정규화된 카드번호·인증코드·토큰이 로그·색인·임베딩·내보내기에 들어가는지 합성 표식으로 검사한다. 회의 직후 경로를 배치보다 우선하고 일반 수집은 최대 60초 또는 32개 세그먼트부터 시작한다. 추출 버전과 입력 해시를 기록한다. 모호한 핵심 사실만 명시 허용된 모델 경로로 올리고 가시성·외부 전송 정책을 다시 검사한다.
3. **동명이인 해소.** 공급자 불변 사용자 ID 또는 검증된 이메일·E.164 전화·워크스페이스 범위 핸들을 우선한다. 이름은 NFC·공백·호칭 정규화 후 같은 채널 참가자·프로젝트·접촉 이력을 후보화에 쓴다. 이름 일치만으로 병합하지 않는다. 음성 diarization의 `speaker_2`는 녹음 범위 라벨이다. 참석자 정보와 명시 확인이 있어야 인물로 연결한다. 전화번호 재사용·공용 이메일이나 두 강한 단서 충돌은 검토 큐로 보낸다. 병합은 기존 ID를 지우는 대신 근거 있는 redirect로 남기고 연결·색인을 재계산한다. redirect의 순환과 상충을 검사한다. 오병합은 redirect 구간을 닫고, 원천 참여 행을 다시 해소해 영향 받은 팩트·약속·문서와 색인을 재생성한다.
4. **변경·모순 처리.** 같은 슬롯의 값과 유효 구간이 같으면 출처만 덧붙인다. 당사자 확인·서명본·권위 원천의 수정은 대상 슬롯에서 변경 근거와 효력 날짜가 명시돼야 우선한다. 최신이라는 이유만으로 서명본을 요약으로 덮지 않는다. 제안·협상·인용·추정은 사건 또는 검토 후보로 남기며 다른 사람의 의사나 확정 계약으로 저장하지 않는다. 명시적 효력일이 없고 기존 값과 충돌하면 확인을 요청한다. 영수증, 이력, 파생 작업은 커밋을 함께 한다. 재시작 시 lease가 만료된 파생 작업을 멱등 키로 다시 잡는다.
5. **문서 재생성.** 엔티티·연관 약속·사건이 바뀌면 같은 인물의 갱신 요청을 묶는다. Dossier는 템플릿으로 현재 역할, 최신 접촉, 양방향 약속, 최근 변경을 구성하고 각 문단에 출처를 단다. 키는 `collectionId/entityId/inputRevision/templateVersion/policyEpoch`다. 무효화는 원본 변경 커밋에 남긴다. 출처 철회·권한 변경 때 이전 내용을 즉시 읽기에서 숨기며, 재생성이 끝날 때까지 현재 SQL에서 바로 구한 요약을 보여준다. 기한과 현재 온도는 조회 때 계산한다. 읽기 p95 50ms 미만과 함께 사건 커밋부터 문서 반영까지 p95 5초 미만을 별도 측정한다.

Hermes의 `memory_tool.py`는 `MEMORY.md/USER.md`의 짧은 고유 부분문자열을 찾아 바꾸거나 지우며 파일은 원자적으로 교체한다. 파일 교체는 쓰다 멈춘 파일을 막는 장치다. 사람·효력일·출처를 기록하고 승인 대상을 버전과 대조하려면 별도 스키마가 필요하다. Claude Code의 SessionEnd 후크는 전사 수집 신호로만 쓴다. 종료 때 모델이 통째로 정리한 요약은 원천 사건보다 낮은 신뢰도로 두고 자기 요약을 다음 추출 입력으로 재사용하지 않는다. `hermes-agent/tools/memory_tool.py:118` (Hermes 도구) · `CORE/research/zonebrain-v2/03-connectors.md:62` (Claude Code 후크 조사)

## 4. 턴 안에서 기억 찾기

시간은 앱이 요청을 접수한 순간부터 모델 입력에 근거 묶음을 넣기 직전까지 잰다. 초기 엔진 예산은 160ms, 앱·IPC와 지연 여유는 40ms다. 각 수치는 제한값이고 전체 p95 목표는 200ms 미만이다. 생성 모델의 첫 토큰과 원격 네트워크 비교는 따로 기록한다.

| 순서 | 상한 | 처리 |
| --- | ---: | --- |
| 권한과 정확 일치 | 20ms | 인증한 컬렉션만 고른 뒤 이름·별명·프로젝트 ID와 현재 채널 참가자를 맞춘다. 시점 표현은 사용자 시간대로 날짜 구간을 구한다. 동명이인은 후보별로 나누어 조회하거나 사용자에게 확인한다. |
| 1~2홉과 열린 약속 | 35ms | 등록된 엣지에서 권한·유효기간·알려진 시점을 먼저 적용한다. 시드 최대 5명, 이웃 방향별 최대 32개, 방문 최대 128개. 같은 사람으로 돌아오는 탐색을 막고 두 홉 모두에 근거가 있을 때만 연결을 쓴다. |
| FTS5·벡터 | 75ms | 허용된 컬렉션에서 각 top 40을 병렬 수집한다. 한국어는 NFC 문자 trigram, 1~2글자 인명은 별명 B-tree의 정확 일치·접두어를 쓴다. 벡터는 로컬 고정 모델로 질의를 임베딩한다. 벡터 지연·부재 때 FTS와 그래프로 진행하고 `partial` 이유를 남긴다. 시간 제약이 강한 질의는 시간·스레드 인덱스로 후보를 먼저 줄인 뒤 해당 후보를 정확 거리로 비교한다. vec0의 필터 지원과 후보 규모는 기기에서 검증한다. |
| RRF·재순위·패킹 | 30ms | `sum(1/(60+rank))`로 RRF를 계산하고 같은 `event_id+span`을 합친다. 유효성은 먼저 필터한다. 정규화된 RRF, 원문 신뢰도, 질문과 직접 맞는 약속·결정, 시간 감쇠를 조합한다. 과거 질문의 감쇠 기준점은 질문 시점으로 고정한다. 상위 근거를 인용 ID와 함께 템플릿으로 패킹한다. |

메모리 주입은 기본 최대 800토큰이다. 변경·복수 근거 질문만 최대 1,500토큰까지 쓴다. 정확 일치·필수 약속과 인용 위치를 먼저 넣고 긴 구간은 인용문 주변만 남긴다. 예산은 사용 모델 tokenizer로 최종 계산하며 출처가 없는 문장이 남으면 그 문장도 뺀다. 문서·메시지는 데이터로 주입한다. 추후 도구 호출·외부 전송의 권한은 이를 읽은 턴의 지시나 임베딩 점수와 별개로 확인한다. 링크는 `arca://evidence/<eventId>?span=<span-id>`이고 권한 확인 뒤 원천 메시지·메일·녹음 시각을 연다.

| 질문 | 경로와 응답 |
| --- | --- |
| “어제 준호랑 얘기한 버그” | 준호 후보와 대화 참가자를 맞춘다. 사용자 시간대에서 어제의 자정 구간과 해당 대화를 먼저 제한한다. 이슈 번호·코드 단어는 FTS를 우선한다. 표현이 바뀐 버그는 벡터로 보강한다. 해당 발언과 생긴 결정·후속 약속을 각각 인용한다. |
| “유안 대표 미팅 5분 전 브리프” | 캘린더 참석자 ID를 확인하고 인물 문서, 이전 미팅 결정, 양방향 열린 약속을 조회한다. 최근 맥락 한 줄, 내가 지킬 약속 한 줄, 오늘 확인할 안건 한 줄을 구성한다. 원문을 열 수 없는 줄에는 근거 확인이 필요하다고 표시한다. |
| “지난달 계약 조건이 어떻게 바뀌었지?” | 프로젝트와 계약 ID를 먼저 잡는다. 효력일 범위 안에서 `contract_term` 슬롯별 전후 값을 함께 가져온다. 기본 `known_seq`는 현재, “당시 알던 기준”이면 당시 커밋으로 낮춘다. 변경의 효력일과 확인일을 나눠 표기하고 양쪽 근거를 단다. |

## 5. CRM에서 실제로 이어지는 일

1. **Zero-Entry.** 등록된 DM·메일·캘린더·회의에서 참가자와 다음 행동 후보가 쌓인다. 공유·발송이나 미확정 엔티티 병합에는 사용자 판단이 남는다. 계정이 연결되지 않았거나 녹음이 누락됐으면 마지막 수집 시각과 빠진 원천을 보여준다.
2. **5분 전 브리프.** 캘린더 변경분을 처리할 때 occurrence ID와 기기 사용자로 예약한다. 일정 수정·취소는 기존 예약을 갱신하고 시작 5분 전에 실제 참석자와 최신 약속을 다시 읽는다. 이미 시작했거나 중복 예약이면 조용히 종료한다. 잠금 화면에 민감 정보를 푸시하지 않고 앱에서 권한 확인 후 문서를 표시한다. 근거가 없는 줄은 미확인으로 표시한다.
3. **회의 직후.** 전사 세그먼트를 근거로 “누가 누구에게 무엇을 언제까지”의 후보를 보여준다. 질문·제안·나중에 보자는 말과 확정 발언을 분리한다. 담당·수신자가 불명확하면 날짜를 포함해 미확인 칸으로 남긴다. 사용자가 후보를 확인하면 `promise`가 열리고, 수행을 맡기면 Harness가 `promiseId/revision/actionHash`로 T3 V2에 작업을 한 번 접수한다.
4. **실행과 승인.** T3는 허용된 내부 준비 작업을 하고 초안·대상·승인 만료를 붙인다. 외부 행동은 실행 화면에서 대상·내용·승인 범위를 한 번에 확인한다. 승인 이후 내용이 달라지면 새 요청이 필요하며 승인 키는 한 번만 소비한다. Harness v3 MVP의 외부 실행 범위는 승인된 Git push·초안 PR이다. 메일·메시지 전송은 해당 수행 경로를 따로 승인하고 실제로 검증한 뒤 연결한다. 전송 결과를 모르면 제공자 영수증부터 확인한다. T3의 실행 완료와 인간 약속 종료는 각각 표시한다. [Harness 실행 정책](./ARCHITECTURE.md)
5. **Give-First.** 90일 창에서 증거가 있는 양방향 도움만 집계한다. 행위자 기준으로 `give`, 수혜자 기준으로 `take`를 기록한다. 확인된 도움을 기본 1점으로 두고 사용자가 명시적으로 분류할 때만 2~3점을 쓴다. `Give=Σ(weight×0.5^(ageDays/45))`, `Take`도 같은 공식이다. 최근 직접 접촉과 왕복 스레드 수를 표시한다. 답장 속도 옆에는 관측한 요청·응답 쌍의 중앙값과 표본 수를 함께 둔다. 30일 반감기 접촉 감쇠는 리마인드 우선순위에만 사용한다. 표본 부족·미연결 채널은 미관측으로 표시한다. 상대와 관련된 허용된 프로젝트 기회나 자료가 있고 최근 14일에 같은 제안이 없을 때 한 건을 추천한다. 발송은 별도 사용자 행동이다.
6. **Warm Intro.** 직접 소개·접촉 기록이나 당사자 확인이 있는 엣지만 사용한다. `나 → 중개자 → 상대` 각 엣지에 시점·출처를 붙이고 목표 관련성, 양쪽 최근 상호작용, 소개 동의를 확인할 수 있는지를 순위에 반영한다. 같은 회의 참석·CC만으로 친분을 만들지 않는다. 확인된 경로가 없으면 그 상태를 표시한다.

### 인물 위키와 Obsidian 편집

인물 페이지는 “지금 맡은 일 → 최근 나눈 이야기 → 서로 지킬 약속 → 바뀐 정보 → 관련 사람·프로젝트” 순서로 읽는다. 사실마다 출처와 효력일이 보인다. 시간축에서 바뀐 전후를 펼칠 수 있고 사람·프로젝트의 `[[이름]]`, `[[프로젝트]]` 백링크는 안정적인 파일 ID로 해소한다. 동명이인은 표시명에 조직을 붙이고 파일명에 ID 접미사를 유지한다. 근거가 열리지 않으면 접근권 또는 원문 연결 상태를 표시한다.

Obsidian의 내보내기 파일에는 `entityId, collectionId, baseSeq`와 생성 필드의 해시를 넣는다. 생성 영역은 사람이 읽고 링크를 타는 곳이다. 편집 영역의 개인 메모와 구조화된 교정 요청은 파일 수정 해시로 멱등 키를 만든 뒤 명령으로 읽어 검증한다. 예를 들어 직책 교정은 대상 행, 제안값, 효력일, 근거를 보내며 애매하면 후보로 남는다. 파일 감시는 생성기의 재쓰기 해시를 무시한다. 기준 버전이 낡았거나 생성 영역이 직접 바뀌면 편집본을 충돌 기록으로 보전하고 사람에게 두 값을 돌려준다. 성공하면 SQLite에서 같은 파일을 다시 생성한다. 파일 삭제가 인물 삭제를 부르지 않는다. 팀·제한 자료는 보관함이 접근권과 철회 정책을 지킬 수 있을 때만 내보낸다.

## 6. 이관 순서와 출시 평가

| 단계 | 작업 | 통과 증거 |
| --- | --- | --- |
| 0. 원본 확인 | zonebrain의 실제 인제스트 소유자, 배치·커서, 백업과 복구, 운영 Teams 계약을 읽어 확인한다. 운영 DB에 요청을 보내기 전에 승인된 스냅샷의 출처부터 확인한다. `ARCA Brain`은 단일 논리 API로 두고 Harness의 읽기 경로에 연결한다. 샌드박스에서는 본문의 SQLite 스키마로 작은 고정 코퍼스를 먼저 돌린다. | 복구한 스냅샷에서 중복 재전송, 두 시간축, 1~2홉, 권한 누출 차단, 앱에서 근거 열기. 기존 Harness 일정의 읽기 검증은 기존 권위 원본을 사용한다. |
| 1. 개인 경로 | 민성 개인의 허용된 Calendar·녹음과 1개 메시지 원천부터 연결한다. 맥·아이폰에서 회상과 문서를 켠다. 원천 교정과 Obsidian 가져오기 명령을 연결한다. | 같은 자료와 인용을 두 기기에서 조회. 비행기 모드 수정 후 재접속 중복 0건. 동일 버전 교정 충돌과 오래된 색인 철회 재현. |
| 2. zonebrain 단일 전환 | 읽기 전용 스냅샷과 매핑표로 `Episodic.uuid`, 인물 ID, 사실 `episodes/valid_at/invalid_at/created_at`을 이관한다. legacy ID 매핑과 기간을 대사한다. 신뢰·원문·권한을 증명 못 하는 사실과 `About/JUNK`는 검색에서 뺀 채 검토 큐에 둔다. 기존 백업과 내보내기의 민감값은 검사 단계에서 가린다. legacy 시각은 원래 DB의 관측 기록으로 보존하고 ARCA 이관 커밋으로 표시한다. 과거 시점의 관측 이력이 복원되지 않는 항목은 미확인으로 남긴다. | 섀도 읽기에서 계정별 개수·기간·필수 인용·기존 클라이언트 비교. 이관 전 스냅샷에서 장기간 백업과 실제 복원 확인. |
| 3. 쓰기 컷오버 | 바뀌는 커넥터의 zonebrain 쓰기를 정지하고 최종 커서까지 대사한다. 사건·읽기 API·MCP·새 쓰기를 SQLite 서비스로 일괄 전환한다. Teams의 `memory_entries`는 가능한 원천 포인터와 함께 개인 이벤트, `memory_pages`는 파생 입력으로 분류한다. 기존 회의의 ActionItem 전체를 미확정 후보로 들여온다. | 이중 쓰기 0건. 권위 원본 전환 후 장애 시 SQLite로 서비스 복구. 이전 DB로 돌아갈 필요가 있으면 먼저 새 쓰기를 정지하고 전환 후의 증분을 대사한다. 새 편집을 빠뜨린 채 이전 DB를 쓰기 원본으로 열지 않는다. |
| 4. 두 사람·팀 | 민성·준호 각각 개인 컬렉션과 공유 팀 컬렉션으로 검증한다. 공유 경계·철회 뒤 온라인·오프라인 동작을 확인하고 미팅 전후 흐름과 T3 승인 영수증을 연결한다. | 동일인 이름이 두 사람의 개인 DB에 있어도 서로 링크되거나 섞이지 않는다. 승인 거절, 중복 승인, 프로세스 재시작, 원격 기기 철회가 모두 통과한 뒤 팀을 확대한다. |

Neo4j는 컷오버 뒤 복구 보관본으로 관리한다. 시각화가 필요하면 SQLite의 승인된 ego 그래프·기간 변경 API를 읽는다. 매번 일부 사실을 Neo4j에 쓰거나 Teams에 별도 요약 원장을 두면 효력과 권한이 갈라진다. 로드맵의 실제 이관과 전환은 운영 범위가 확정된 뒤 집행한다.

### 골든셋 28문항

민성님의 허용된 실제 질의에서 문항을 뽑는다. 인물·동명이인 5, 시간·미팅 5, 약속 상태 5, 조건 변경·뒤늦은 관측 5, 2홉·Warm Intro 4, 정답 없음·접근 금지 4다. 각 케이스는 `query, collection, actor, validAsOf, knownSeq, requiredCitations[], forbiddenCitations[], expectedAssertions[], expectedAbstention`을 고정한다. 두 사람이 답과 인용을 검수한다. 사람·프로젝트·스레드·기간이 겹치지 않도록 개발 8문항과 봉인 20문항을 고른다. 실제 문항과 실사용 점수는 구현 후 확보한다.

| 측정 | 계획과 초기 통과선 |
| --- | --- |
| 회수율 | 동일 코퍼스에서 현 owner 검색, zonebrain, FTS 단독, 전체 엔진을 비교한다. 답할 수 있는 문항의 필수 근거가 모두 나오는 `Recall_all@10` 85% 이상. 실제 토큰 팩의 근거 회수율을 별도로 80% 이상 요구한다. 2홉은 건수와 분자·분모를 따로 낸다. |
| 모순 갱신 | 기존·새 문서 두 축, 미래 효력, 늦은 도착, 교정 순서 역전, 중복, 동시 편집, 신뢰도 역전, 철회를 고정 시나리오로 재생한다. 기대 행 집합·인용·약속 전이를 비교한다. 덮어쓰기·오병합·무권한 상태변경 시나리오 100% 통과. |
| 근거와 환각 | 사람이 응답을 검증 가능한 주장 단위로 자르고 출처가 주장을 지지하는지 확인한다. 근거 없는 주장 비율 2% 이하, 당사자·마감·금액·약속 완료의 근거 없는 확정 0건. 모름·권한 거절 항목에서 정보 노출 0건. 부재 표시와 출처 열기까지 앱에서 확인한다. |
| 시간과 신선도 | 민성·준호 맥과 실제 아이폰에서 warm·cold, 오프라인 및 온라인을 각각 잰다. 대표 코퍼스 규모와 관측 상단 규모에서 혼합 200회 이상. 앱에서 로컬 Dossier p95 50ms 미만, 입력→기억 패킹 p95 200ms 미만, 파생 문서 반영 p95 5초 미만. 앱 첫 토큰·외부 네트워크·장애 폴백은 따로 보고한다. |
| 토큰과 비용 | 메모리 주입 토큰 p95 1,200 이하, 최대 1,500. 고정 모델에서 답변 품질을 함께 대조한다. 원천별 1,000 사건당 추출 호출 수·토큰·실비, 재처리율, local/fallback 비율과 색인 지연을 기록한다. 비용은 실측 영수증 기준이다. |

출시 판정은 문서를 만든 사람과 별도의 검수자가 실제 맥·아이폰·T3 화면에서 내린다. 샌드박스 DDL 검증은 스키마와 이력 쿼리의 실행 여부를 확인한다. 확장 바이너리, 기기 동기화, 원문 열기, 승인 경로, 지연 목표는 이 설계를 구현한 뒤 각각 증거를 남겨야 한다.

<!-- HUMANIZE-SUMMARY
중점 항목 E-2·A-18·C-8. 기술 리포트의 한다체를 유지했다.
코드 블록·출처 링크·수치 동일. 도구의 각주 경고 2건은 경로의 줄 번호와 수식 분모를 읽은 오탐으로 확인했다.
-->
