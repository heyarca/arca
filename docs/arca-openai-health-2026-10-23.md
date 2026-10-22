# ARCA OpenAI 전환 + 사용자·녹음 점검 (2026-10-23)

## 1. Claude → OpenAI
- 운영 env: `ANALYSIS_PROVIDER` claude → openai 로 변경(10/23 02시대). `ANTHROPIC_API_KEY`·`ANTHROPIC_MODEL`은 롤백용으로 그대로 둠. 이 변경은 현재 배포된 코드의 분석 경로(`lib/analysis`)에만 효력이 있다. **부작용:** 배포된 `lib/delegate/engine.ts`는 `ANALYSIS_PROVIDER==="claude"`일 때만 모델을 부르므로, #35 배포 전까지 운영의 "대신 처리" 위임은 데모 응답이다. #35를 빨리 머지·배포하거나, 필요하면 `ANALYSIS_PROVIDER`를 claude로 되돌려야 한다(결정 필요).
- 나머지 직접 호출(`delegate`, `companion`, `commitments`, `brain/consolidate`, `app/api/arca/chat`·`moments/first-contact`·`cloud/messages`)은 PR #35가 `lib/anthropic-compat.ts`로 OpenAI에 연결한다. tsc 0 에러, lint 0 에러. **머지·배포 전에는 이 경로가 여전히 Anthropic을 부른다.**
- 맥 앱: `ArcaCloud.anthropicKey/anthropicMessagesURL`이 초대 토큰(ARCA Cloud)을 로컬 키보다 우선하도록 변경. 로컬 Anthropic 키만 있고 초대가 없는 기기는 여전히 api.anthropic.com 직행(`ArcaCloud.swift:61`).
- **미검증:** 운영에서 OpenAI 처리 1건/Anthropic 0건 증거는 아직 없다(코드가 미배포). 머지·배포 뒤 `/api/arca/chat` 1회 호출로 확인 필요.

## 2. 사용자 (10/16 정의로 재집계, 10/23 02:30 KST 기준)
`usage_events`를 읽기 전용 SELECT(owner·kind·at만)로 받아 같은 규칙을 적용했다: 본인 3 owner, 내부 QA(9/29 21시 이전 종료 + `qa-`) 6, owner 없음 25건 제외, 심사 추정 패턴 제외, dev 키와 계정 쌍은 시작 30분 이내면 병합. 10/16 시점으로 되돌려 돌리면 최근 14일 활동 13명으로 기존 리포트와 일치한다(녹음한 사람은 6명으로 기존 4명과 어긋난다. 여기서는 녹음 시작·회의 저장·전사 완료 중 하나라도 있으면 녹음으로 셌고, 기존 정의와 완전히 같지는 않다).

| 지표 | 10/16 리포트 | 지금 |
|---|---|---|
| 집계 대상 사람 (심사 추정 제외) | 29 | 31 |
| 최근 7일 활동 | 9 | 4 |
| 최근 14일 활동 | 13 | 10 |
| 최근 7일 녹음한 사람 | 3 | 3 |
| 최근 14일 녹음한 사람 | 6 | 5 |
| 최근 14일 중 2일 이상 쓴 재방문자 | 6 | 7 |
| 전체 기간 3일 이상 쓴 사람 | 7 | 8 |

지금 남아 있는 사람은 최근 2일(10/21~10/23) 안에 활동한 3명이다: dev 키 owner 2명(14일 중 각각 15일·14일 활동)과 10/19에 들어온 `user:372a`(4일, 녹음 시작 11회). 4번째 활동자 `Uf544`는 10/16 이후 조용하다. 10/16 리포트에서 3일 이상 쓴 정착자였던 `Udca7`은 10/12, 다른 dev 키 3명은 10/12~10/14가 마지막이다. 10/17 이후 새로 들어온 사람은 `user:372a`와 10/17 1회성 1명뿐이다(후자는 심사 추정 패턴으로 분류).
한계: owner 단위, 병합 3쌍은 추정, 하루 앱 연 사람은 10/16~10/22 매일 2~3명이다(소규모 표본).

## 3. 위키 미유입 원인
- 원인: `obsidianVaultPath`는 기본(bare) 키에 저장돼 있는데(`defaults`: `obsidianVaultPath = ~/MY ZONE/ME`), 현재 활성 계정은 `currentAccountId=4bcb396b`라서 `AccountDefaults.string`이 `acct.4bcb396b.obsidianVaultPath`를 읽는다. 값이 없어 `ArcaVault.linkedRoot`가 nil → 기본 위치 `~/Documents/ARCA/ARCA`에 기록(`ArcaVault.swift:21-28,46-50`). 이 영향으로 `FinalPassRunner.autoExportToObsidianIfEnabled`(`FinalPassRunner.swift:859`)도 같은 곳에 씀.
- 근거: `~/Documents/ARCA/ARCA`에 10/22 노트가 계속 생성, `~/MY ZONE/ME/ARCA` 최신은 10/11. 샌드박스 권한 문제는 아님(설치 앱에 sandbox 엔타이틀먼트 없음).
- 재현: 앱에서 비기본 계정으로 전환한 뒤 회의 녹음 종료.
- 수정: PR #34 (`ArcaVault.vaultPath`가 bare 키로 폴백·채택, 모든 읽기 지점이 사용). macOS BUILD SUCCEEDED. 앱 재설치(설치본은 9/18 빌드) 전에는 반영 안 됨.
- 미확인: 9/22 시점 정확한 계정 전환 시점, 워치 1건 전사 실패 원인, "placeholder" 제목 4건·브레인 미반영 6건(별개 원인일 수 있음).
