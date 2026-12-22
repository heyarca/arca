# Promise keeper — Arca never drops what you asked

Owner: Minsung Park (asked 2026-12-04: "우리는 약속을 까먹지 않고 완수까지 꼭 지켜내는 에이전트여야 해").

## Problem

Coding agents (T3, Capy, Claude Code) drop parts of a request. Root causes:
1. A request lives only as conversation text. Four asks in one message are never split into four items.
2. Long runs get summarized; summaries drop details.
3. The agent judges its own "done" and never compares the result with the original ask.
4. Notes/issues exist but nothing forces a read at the right moment.
5. "Later" has no clock: a model only runs when called.

## Done means

A user message in an Arca chat becomes separate tracked asks, stored outside the model. A run cannot quietly end with an
ask unaccounted for: a different model checks each ask against the result, and an unfinished ask is sent back to the agent
once, word for word. Open asks stay visible until kept, deferred with a reason, or dropped by the user.

## Design (reuse first)

- **Store**: the existing `arca-brain` promise ledger (`add_promise`, `set_promise_state`, `promise_history`). An ask is a
  promise with promisor = Arca (one stable entity, kind person/agent, display "Arca"), beneficiary = me. It carries the
  thread id, the user message id, the exact quote, a short "done when" line, and an optional due date. Commit keys derive
  from thread + message + index, so a replay never duplicates. The Quests panel picks these up for free.
- **Capture**: after `turns::send` accepts a user message in a project/scratch thread (not Briefings, not phone-declined
  paths), a background task calls `turns::toolless` with a strict JSON prompt: split the message into asks
  `[{action, doneWhen, due|null, quote}]`; chit-chat and questions answered in one reply yield `[]`. Max 8 asks per message.
  Failure to parse = no asks (never block the send).
- **Checklist in the chat**: the thread view (`/v3/chat/threads/{id}`) gets `asks: [{id, action, doneWhen, due, state,
  evidence, reason}]`. Chat shows a compact card above the composer: "맡은 일 3 · 끝남 1". Each item: state dot, text,
  evidence/reason on hover. User actions: mark done, drop (with undo), edit text. Routes are POST
  `/v3/chat/threads/{id}/asks/{askId}` `{action: done|drop|edit, text?}`; ids validated, text ≤ 300 chars.
- **Turn-end check**: when a run in a thread with open asks reaches `completed`, the daemon runs one judge call
  (`turns::toolless`, prompt includes the asks verbatim, the run's final assistant text, the run's changed-file list and
  any test/command output summary already in activity). Judge returns per ask: `kept{evidence}` / `deferred{reason}` /
  `open{missing}`. Kept → `set_promise_state` kept with the evidence string. Deferred → stays open, reason stored.
  Open → the daemon sends ONE follow-up into the thread: "아직 안 끝난 요청이 있어요:" + each open ask quoted word for word +
  "끝냈으면 근거(테스트 결과·파일·링크)를 붙이고, 못 하면 이유를 적어 주세요." At most one automatic follow-up per user
  message; after that, open asks just stay open and visible. A setting (Settings → Chat, default on) turns the automatic
  follow-up off. Never on a phone-started run, never while an approval/question is pending, never on an interrupted or
  failed run (those show the asks as still open). Never in the main chat: work it hands off is judged by the worker's
  report when that work ends, and Arca comes back with the result by itself ([agent loop](agent-loop.md)).
- **Survives summarization**: open asks live in the brain DB, and the follow-up re-sends them verbatim, so context
  compaction cannot erase them.
- **Comes back**: the Quests panel lists Arca's open asks across threads (newest first, due first), click opens the thread.
  An ask with a due date that passes while open fires the existing chat alert once.

## Out of scope (now)

Cross-device sync of asks, asks from meetings (already handled by meeting promises), a separate judge provider picker.

## Tests

Rust: extraction parse (good JSON, junk, >8 items capped), commit-key replay dedupe, judge parse, the one-follow-up limit,
no follow-up when a question/approval is pending or the run failed, route validation. UI (vitest + fixtureData): checklist
renders asks with states, mark done / drop / undo call the route, Quests lists open asks and opens the thread.
E2E once on the Studio against the real engine (worker brief §5): send "1) create a.txt 2) create b.txt", show the
asks, the judge verdicts and the follow-up if one was needed.
