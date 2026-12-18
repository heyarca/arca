# Contributing to Arca

Start from a fresh clone of [heyarca/arca](https://github.com/heyarca/arca)
and branch from `main`. Read [AGENTS.md](AGENTS.md) for repository rules.
Use a dedicated worktree for larger changes. Keep changes in the app or
service that owns them.

| Area | Working directory | Where to start |
| --- | --- | --- |
| Mac | [apps/desktop](apps/desktop/) | [Electron and Rust checks](apps/desktop/AGENTS.md) |
| iPhone and Watch | [apps/mobile](apps/mobile/) | [Build and test](apps/mobile/README.md) |
| Web and API | [apps/web](apps/web/) | [Local data and checks](apps/web/README.md) |
| Link site | [apps/link-site](apps/link-site/) | [Deep link routes](apps/link-site/vercel.json) |
| Services | [services](services/) | From the repository root, run `npm --prefix services/arca-runner test` for runner changes. |

Describe the behavior, how you verified it, and what remains untested.
Use isolated data and fake services. A local build does not prove that a
signed package or a hosted integration works.

Read the [license guide](docs/LICENSING.md) and [CLA](CLA.md) before
contributing. Each human contributor signs from their own account. See
[the signing procedure](docs/cla-setup.md). To check the workflow locally,
run `bun test ./.github/tests/cla.test.mjs` from the repository root.

## Review rules

리뷰어(사람·에이전트 공통)는 아래 항목에 걸리면 **반려**한다. 반려 사유는 파일:줄과 함께 한 줄로 쓴다.

### 반려 기준
1. **근거 없는 성공 보고.** "동작 확인", "테스트 통과"는 실행한 명령과 출력(또는 로그/스샷 경로)이 PR에 있어야 한다. 실행 안 한 것은 "미실행"이라고 쓴다.
2. **테스트·검증 삭제/약화.** 테스트·스캐너·assert 제거, `skip`, 기대값 완화, 타임아웃 늘려 통과시키기는 금지. 바꿔야 하면 이유를 PR에 쓰고 리뷰어가 승인한다.
3. **화면 변경인데 실제 스샷 없음.** UI를 건드린 PR은 실제 빌드를 띄워 찍은 스샷(macOS/iOS 각각 해당되는 쪽)을 첨부한다. 목업·합성 이미지·코드만 읽고 쓴 설명은 증거가 아니다.
4. **비밀값·개인정보 로그.** 토큰, API 키, `BundledKeys.plist`, `~/.arca/*`, 전사 원문, 이메일·이름 등을 로그·PR·테스트 픽스처에 넣지 않는다.
5. **화자 Me/Other 중복.** 전사·화자 UI/데이터에서 같은 발화가 Me와 Other로 동시에 나오거나 두 번 저장되면 반려한다. 화자 관련 변경은 중복 없음을 보이는 테스트를 요구한다.
6. **생성물 직접 수정.** `ARCA.xcodeproj`·Info.plist는 `project.yml`에서 `xcodegen generate`로만 바꾼다. `CFBundleVersion` 수동 변경 금지.

### Nit 규칙
- Nit(취향·사소한 스타일)는 **리뷰 한 건당 최대 5개**. 넘치면 가장 중요한 5개만 남긴다.
- Nit는 머지를 막지 않는다. 반려 기준에 해당하면 Nit가 아니다.

### 가드닝
같은 지적이 서로 다른 PR 2개 이상에서 반복되면 이 파일(또는 `.claude/skills/steward`)에 규칙으로 올린다.
