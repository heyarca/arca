---
name: steward
description: 올라간 PR을 관리(CI·충돌·리뷰 코멘트 후속)할 때의 규칙. 에이전트가 자동 호출하지 않는다.
user-invocable: false
disable-model-invocation: true
---

# steward — PR 관리 규칙

- **같은 실패에 push는 최대 3회.** 같은 CI/테스트 실패가 3번 push 후에도 남으면 멈추고 `BLOCKED: <원인 한 줄> / <시도한 것>`을 보고한다.
- **lockfile 손수정 금지.** `package-lock.json`, `Package.resolved`는 패키지 매니저 명령으로만 바꾼다. 충돌 시 재생성하고 diff를 설명한다.
- **설계 논쟁 중인 PR은 손대지 않는다.** 리뷰에 설계 이견이 있으면 코드를 건드리지 않고 사람에게 넘긴다.
- **기존 테스트·스캐너 제거 금지.** 실패를 없애려고 테스트·린트·스캐너를 삭제/skip/완화하지 않는다 (CONTRIBUTING.md 2번).
- force push 금지. 충돌·CI는 `~/bin/mq status`로 확인하고 막힌 항목은 해결 후 재제출한다.
- 반복되는 지적은 CONTRIBUTING.md로 승격한다.
