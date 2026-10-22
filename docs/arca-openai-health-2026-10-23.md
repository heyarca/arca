# ARCA OpenAI 전환 + 사용자·녹음 점검 (2026-10-23)

## 1. Claude → OpenAI
- 운영 env: `ANALYSIS_PROVIDER` claude → openai 로 변경(10/23 02시대). `ANTHROPIC_API_KEY`·`ANTHROPIC_MODEL`은 롤백용으로 그대로 둠. 이 변경은 현재 배포된 코드의 분석 경로(`lib/analysis`)에만 효력이 있다.
- 나머지 직접 호출(`delegate`, `companion`, `commitments`, `brain/consolidate`, `app/api/arca/chat`·`moments/first-contact`·`cloud/messages`)은 PR #35가 `lib/anthropic-compat.ts`로 OpenAI에 연결한다. tsc 0 에러, lint 0 에러. **머지·배포 전에는 이 경로가 여전히 Anthropic을 부른다.**
- 맥 앱: `ArcaCloud.anthropicKey/anthropicMessagesURL`이 초대 토큰(ARCA Cloud)을 로컬 키보다 우선하도록 변경. 로컬 Anthropic 키만 있고 초대가 없는 기기는 여전히 api.anthropic.com 직행(`ArcaCloud.swift:61`).
- **미검증:** 운영에서 OpenAI 처리 1건/Anthropic 0건 증거는 아직 없다(코드가 미배포). 머지·배포 뒤 `/api/arca/chat` 1회 호출로 확인 필요.

## 2. 사용자 (usage_events, 10/16과 같은 제외 규칙은 적용 못함: 본인·QA 판정 기준 목록이 문서에 없어 owner 앞자리만 확인)
10/17 이후 활동 owner 7개:

| owner(마스킹) | 10/17~ 이벤트 | 활동 일수 | 녹음 계열 이벤트 |
|---|---|---|---|
| email:dev-… | 607 | 4 | 0 (chat/delegate/transcribe/realtime) |
| email:dev-… | 578 | 7 | 6 |
| email:dev-… | 75 | 5 | 0 |
| user:372a | 68 | 4 | 34 (10/19 신규) |
| user:c1f3 (본인 추정) | 53 | 7 | 7 |
| email:me@t… (본인) | 8 | 4 | 7 |
| email:dev-… | 1 | 1 | 0 (10/17 1회) |

본인(c1f3·me@) 제외 시 10/17~10/22 외부 활동 owner 5개. 신규는 `user:372a`(10/19) + dev 키 1개(10/19 시작 607건, 같은 사람의 계정 병합 가능성) + 10/17 1회 1개. 10/16 이후 새로 들어와 3일 이상 남은 사람은 372a 1명(4일). 이 표는 owner 단위이며 같은 사람 병합·QA 제외는 하지 않았다(추정 한계는 10/16 문서와 동일). 14일 합계·D1/D7은 재계산하지 않았다.

## 3. 위키 미유입 원인
- 원인: `obsidianVaultPath`는 기본(bare) 키에 저장돼 있는데(`defaults`: `obsidianVaultPath = ~/MY ZONE/ME`), 현재 활성 계정은 `currentAccountId=4bcb396b`라서 `AccountDefaults.string`이 `acct.4bcb396b.obsidianVaultPath`를 읽는다. 값이 없어 `ArcaVault.linkedRoot`가 nil → 기본 위치 `~/Documents/ARCA/ARCA`에 기록(`ArcaVault.swift:21-28,46-50`). 이 영향으로 `FinalPassRunner.autoExportToObsidianIfEnabled`(`FinalPassRunner.swift:859`)도 같은 곳에 씀.
- 근거: `~/Documents/ARCA/ARCA`에 10/22 노트가 계속 생성, `~/MY ZONE/ME/ARCA` 최신은 10/11. 샌드박스 권한 문제는 아님(설치 앱에 sandbox 엔타이틀먼트 없음).
- 재현: 앱에서 비기본 계정으로 전환한 뒤 회의 녹음 종료.
- 수정: PR #34 (`ArcaVault.vaultPath`가 bare 키로 폴백·채택, 모든 읽기 지점이 사용). macOS BUILD SUCCEEDED. 앱 재설치(설치본은 9/18 빌드) 전에는 반영 안 됨.
- 미확인: 9/22 시점 정확한 계정 전환 시점, 워치 1건 전사 실패 원인, "placeholder" 제목 4건·브레인 미반영 6건(별개 원인일 수 있음).
