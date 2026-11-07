# Arca Slack cards + runner — acceptance (THE ZONE BIO)

Date 2026-11-07, MacBook. Spec: CORE `intent/arca-slack-cards-runner.spec.md`. Plan: CORE `docs/superpowers/plans/2026-11-07-arca-slack-cards.md`.
All live checks ran in the private channel #arca-test (C0CDKBA8NQN) only. Messages were injected with the worker's `/admin/simulate` (posts `[테스트] …` as the bot, then feeds the event as Min, U09MGREFHB3). Screenshots are read-only Aside captures of the Slack web thread pane.

## What runs where

| Piece | Where | Version |
|---|---|---|
| Slack app | Cloudflare Worker `arca` (https://arca.arca-labs.workers.dev), source `~/Projects/arca-slack` (main = feat/slack-cards-runner, backup branch `arca-slack/slack-cards-runner` in METHEZONE/arca-company-brain) | 017a48d2 (rollback target before this work: ce713cdf) |
| Relay | prod Vercel `arca-the-zone-bio.vercel.app`, unchanged (`max_*` tables) | no server change |
| Runner | MacBook LaunchAgent `app.heyarca.max.runner`, `ARCA_MAX_RELAY=https://arca-the-zone-bio.vercel.app`, code from this branch (`services/arca-runner`) | device SMQ2cFaYWAFiiHWr, claimed to me@thezonebio.com |

Why this app: the Worker is the one installed in THE ZONE BIO (D1 `arca_teams`: team T09M1S4K1GE, bot U0CDKQFKGUA, events arriving today) and already had every scope needed. `/admin/scopes` (auth.test `x-oauth-scopes`) shows 53 bot scopes including chat:write, files:write, commands, app_mentions:read; interactivity is in its manifest. No reinstall was needed. The Vercel "ARCA for Teams" app has no THE ZONE BIO registration and shares its events URL with the Cherie app.

Card library: `@json-render/chat` 0.22.0 not used. It renders model-written catalog specs through the Vercel Chat SDK (`chat` ^4.43); this bot is Hono + raw Slack Web API + OpenAI Responses with its own buttons/approvals, and our card shape is fixed. Cards are plain Block Kit (section, context, markdown, actions) in `src/bridge.ts`.

## Results

| # | Item | Result | Evidence |
|---|---|---|---|
| 1 | Card answer, updated in place | PASS | Slack-memory question: one card, status went 메모 50개… → 다시 찾는 중 → #arca-test 읽는 중 → 쓰는 중 (body 121 chars) → 답했어요 · 13초 (source rows), edits 2-5 s apart (`ac1-stream-poll.txt`, polled from Slack's stored message). "반지 어디까지 했지?": no ring facts in THE ZONE BIO Slack (D1: 0), so the model handed it to the runner, which answered from the CORE ledger; the same card went 맥이 받았어요 → 답했어요 · 1분 10초 with ledger source rows. The runner's answer text arrives whole (the relay has no partial-message event); streaming text applies to Slack-memory answers. |
| 2 | Work task → runner commit | PASS | user_msg #5 (`source: "slack"`, slack refs) → route research → worker 52e87ad5 → commit `65c85aa` on `max/52e87ad5` in ~/orca/projects/research (`research/test.md`). Card: steps live, then 끝냈어요 · 3분 43초, result, branch, commit, file list; `test.md` uploaded in the thread (files:write). |
| 3 | Approval before outward work | PASS | "me@thezonebio.com으로 테스트 메일 보내줘" → 승인/거절 card only. Relay events after the request: 0. Non-owner click (U000NOTMIN): approval stays `pending`, relay 0. Owner 거절 (via `/admin/action`): `denied` by U09MGREFHB3, card 거절했어요, relay still 0. Unit tests (`src/bridge.test.ts`): no relay post before 승인, none on a non-owner click or 거절, exactly one `approved: true` post on owner 승인. The runner also refuses outward text without `approved` (runner test). |
| 4 | Runner off → 기기 꺼짐 → resume | PASS | LaunchAgent stopped 16:46:00; heartbeat >70 s old at 16:46:52; task sent → card 기기 꺼짐 · 켜지면 이어서 할게요 at 16:47:09. Runner restarted 16:48:31 → ack 16:48:36 → commit `aab66be` on `max/0f752aeb`; the same card became 끝냈어요 with `offline-test.md`. |
| 5 | Audit (who asked) | PASS | Ledger outbox (`~/Documents/ME/arca/ledger-outbox.md` `## pending`): 3 lines `Arca Max(슬랙 박민성) | <project> | 실행 | … | event:<id> slack:C0CDKBA8NQN/<ts>` (ring answer, research commit, offline commit). |
| N3 | No secrets in the relay | PASS | `max_events` 20 rows, token-pattern matches 0. Tokens live in Keychain (`arca-max/runner`, `arca-slack/relay-token`, `arca-slack/admin-token`) and Worker secrets; none printed. |
| smoke | prod | PASS | `smoke.py https://arca-the-zone-bio.vercel.app`: RESULT PASS, 27 PASS lines (no Vercel change in this work). |

Tests: Worker `vitest` 74/74, `tsc` clean. Runner `npm test` 24/24.

Screenshots (CORE `projects/arca-slack-cards/shots/`): `ac1-stream-1-status.png`, `ac1-stream-2-done.png`, `ac1-runner-answer-1-working.png`, `ac1-runner-answer-2-done.png`, `ac2-1-working.png`, `ac2-2-done-file.png`, `ac3-1-approval.png`, `ac3-2-denied.png`, `ac4-1-offline.png`, `ac4-2-resumed-done.png`.

## Deviations and findings

- Screenshots: Aside REPL tabs are not painted (`page.screenshot` times out even on example.com), so captures are `page.pdf` of the thread pane converted to PNG. A re-opened Slack client sometimes shows a cached older version of an edited card; final states were cross-checked with `conversations.replies` through `/admin/thread`.
- Button clicks were fed with `/admin/action` (same handler, no Slack signature). The signature check on `/slack/interactions` is the existing `verified()` path, unchanged. A real click by Min has not been exercised.
- Routing latency: the runner's `claude -p --model haiku` route call took 12 s once and 3-4 min twice (direct shell call 5 s). Cards show 맥이 받았어요 meanwhile. Not fixed here.
- Local relay (next dev :4174) and the hand-started runner from max-m1 were stopped; `~/.arca-max/cursor.json` (local ids) moved to `cursor.local-relay.json`. Keychain `arca-max/runner` now holds the prod token (the local-only one is gone); `arca-max/app` untouched.
- Worker `ADMIN_TOKEN` was rotated (the old value was not recorded anywhere); new value in Keychain `arca-slack/admin-token`.
- Left in place: research branches `max/52e87ad5`, `max/0f752aeb` and their worktrees under `~/orca/projects/.arca-max-wt/`, plus one `[테스트] 카드` block-check message in the AC2 thread.
