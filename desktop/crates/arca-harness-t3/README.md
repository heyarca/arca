# arca-harness-t3

The adapter that lets the Harness core drive T3 Code Orchestrator V2 (option A
in docs/rust-rewrite/t3.md). `T3Orchestrator` implements
`arca_harness::orchestrator::OrchestratorPort` with `arca_t3::T3Client` and
maps T3 thread events onto harness updates applied with
`HarnessCore::apply_update` at their `SourcePosition`.

## Launch and dispatch

- The harness delivers every orchestrator command from its outbox (the host
  calls `HarnessCore::spawn_delivery_worker` once at startup); the adapter is
  called by that delivery loop, never from a request path.
- `dispatch` launches a thread with `orchestration.launchThread`, the run text
  as the initial message and `command_id` as T3's commandId. A retried
  dispatch with a known ledger entry returns the stored thread without a
  second launch, so retries are idempotent.
- Workspace strategy: always `Worktree { baseRef }` from
  `AuthorizedProject.base_ref`. A project that pins no base ref is rejected
  before any T3 traffic; there is no root fallback. The learned
  `worktreePath` from the launch projection or thread events is kept in the
  ledger and used by the approval policy; while it is unknown, every request
  that needs a location declines (the repository root is never used as a
  sandbox).
- The T3 project id, model selection, runtime mode and configured build/test
  commands come from the adapter `ProjectMap`, keyed by the harness project
  id. An unknown project, an unsupported runtime mode (anything but
  approval-required) or a missing base ref is rejected before launch.
- `post_message` dispatches `message.dispatch` with `queue_after_active`; the
  message id derives from the command id, so retries carry the same id. The
  admitted command and its message id persist BEFORE the send (idempotent on
  retry), so a follow-up's start binds through durable lineage even when its
  dispatch reply has not arrived. A command whose turn already finished stays
  retired (a tombstone): a duplicate delivery never resurrects the turn or
  its observer.
- `stop` cancels exactly a queued T3 run (`queued-run.cancel`, status
  `queued` only) or interrupts the active run (`run.interrupt` with the
  queue held). With no stoppable T3 run known, an unmapped thread or a
  quarantined mapping it fails typed, so the core's stop intent stays
  pending instead of being consumed silently. The receipt alone does not
  stop the run: terminal evidence arrives as a `Stopped` update (T3
  `interrupted` or `cancelled`), which the core maps against the persisted
  stop intent.
- `resolve_approval` is a logged no-op keyed by the stable operation command
  id: Arca push and pull request approvals are executed by the Harness
  executor, never by T3.

## Thread following and watermarks

- After a successful dispatch, and on `attach` for every non-terminal ledger
  entry of THIS backend instance, the adapter subscribes with
  `requestCompletionMarker: true` and `afterSequence` equal to the core
  watermark for that run (exclusive), only when the watermark belongs to
  this backend instance. A run that was queued or running at a restart is
  held by the core for reconciliation; late thread events still append
  diagnostics and deduplicate against the watermark.
- Every mapped update is applied with
  `SourcePosition { backend_instance, thread_id, sequence }`; the core
  commits the watermark with the update, so replays deduplicate. An event
  whose header names another thread, or whose header and payload name
  different runs, quarantines the mapping and stops the follower; a
  storage failure stops the stream at the failing position so the replay
  re-derives instead of advancing past a loss.
- After every applied position the adapter re-reads the committed core
  result (`HarnessCore::turns` and the run state, through the owner
  recorded at launch staging) and mirrors it into the ledger: every turn
  row the core resolved retires exactly its own follow-up, every backend
  id the core bound is recorded (also repairing a binding whose write
  failed or was lost to a crash after the core committed), and the mapping
  is finished only from the core's own terminal state - never from cursor
  movement.
- Events that map to no update do not advance the stored watermark; after a
  reconnect they replay harmlessly and are dropped or re-derived from the
  snapshot state. Runtime request answers are recorded as durable intents
  before they are sent; an intent whose request is already settled is
  never sent again (`record_response` returning false), and a pending
  update whose capability switched to non-live drops the live session and
  settles the intent without a resend.
- On a dropped connection the follower reconnects with a 500 ms backoff
  that doubles up to 10 s and resumes from the watermark. A snapshot item
  is applied atomically by the core (deduplicated by the watermark,
  replacement content recorded before any terminal edge, and a rolled-back
  state landing on a reconciliation hold). What the adapter records after
  the snapshot derives from the committed core result: finished turn rows
  retire independently of the remaining set, a held run keeps its
  obligations, and only the core's own terminal state finishes the
  mapping.
- A live `run.updated` with `status: rolled_back` lands the same durable
  reconciliation hold as a rolled-back snapshot, at its own source
  position.
- A confirmed whole-run stop (`Stopped` applied by the core) releases
  every outstanding follow-up; a seal releases only resolved rows, so an
  admitted follow-up that never started keeps its observer until its own
  run settles or a verified finish names it on the sealed run. Terminal
  evidence the core refused while the run was still live holds the run at
  the adapter's request; a refusal the core already committed (a hold)
  only mirrors the flag and keeps the obligations.
- With a non-renewable websocket ticket, an upgrade refusal with the typed
  HTTP status 401 or 403 (exposed by `arca_t3::T3Error::UpgradeRefused`)
  stops the retry loops and surfaces reauthentication instead of spinning.
  Every other status (426 version refusal, 5xx) and every connection-level
  failure stays transient, and error text never classifies.

## Event mapping

Source of every field: the pinned contract
`t3code/packages/contracts/src/orchestrationV2.ts` (commit `8bbdd336`).

| T3 event | Condition | Harness update |
| --- | --- | --- |
| `run.updated` | payload `status: "running"` and `userMessageId` resolves to an admitted command (the intake dispatch command, or an admitted follow-up by its deterministic message id) | `TurnStarted { message_command_id, backend_turn_id }` |
| `run.updated` | payload `status: "running"`, lineage not resolvable (no or unknown `userMessageId`) | none: the start is never guessed; the position replays until the lineage exists |
| `run.updated` | payload `status: "completed"` | `Completed { backend_turn_id }` (the core maps it to `Stopped` while a stop intent is set) |
| `run.updated` | payload `status: "failed"` | `Failed { code: "runFailed", message: "the T3 run reported status failed" }` |
| `run.updated` | payload `status: "interrupted"` or `"cancelled"` | `Stopped` |
| `run.updated` | payload `status: "rolled_back"` | none through the mapping; the adapter applies a reconciliation hold at the position (see above) |
| `run.updated` | `preparing`, `queued`, `starting`, `waiting` | none |
| `run.created` | any | none: the harness run is already `queued` |

Retirement never happens from the event alone: a completed or failed run
retires its follow-up only when the committed core result resolved that
turn (or, on a sealed run, when the finish names the follow-up through its
verified `userMessageId`). Run identity is recorded only from `run.*`
events; the headers of other events never retarget stop or approval
decisions.
| `message.updated` | `role: "assistant"` and `streaming: false` | `AgentMessage { text }` |
| `turn-item.updated` | `type: "file_change"`, `status: "completed"` | `Diff { files }`: every path from `changes` (the pinned Codex adapter names only the first file in `fileName` and lists the rest in `changes`), each normalized at ingestion into a display path relative to the authorized project root; absolute-out-of-project and escaping paths are omitted, and a diff with no validated path maps to nothing. `additions`/`deletions`/`patch: diffStr when at most MAX_PATCH_BYTES` attach to the file `fileName` names; the rest carry no metrics (`None`, shown as unknown, never zero) and no patch |
| `turn-item.updated` | `type: "command_execution"`, finished, `input` matches a configured test command | `Tests { passed: 1 or 0, failed: 0 or 1, summary: output head, exit code, or "output withheld" }` |
| `turn-item.updated` | `type: "command_execution"`, finished, otherwise | `Step { step: Test, status: Succeeded or Failed }` judged by `exitCode` and `outputIndicatesFailure` |
| `turn-item.updated` | `type: "assistant_message"` | none: `message.updated` is the source of agent text |
| `turn-item.updated` | any other type or a pending status | none |
| `runtime-request.updated` | `status: "pending"` with a live response capability | answered through `runtime-request.respond` per the policy below |
| thread events and snapshots | payload carries a non-empty `worktreePath` | recorded in the ledger for the approval policy |
| anything else | any | none; the subscription still tracks the sequence |

A command execution item is finished when its `status` is `completed` or
`failed`. Success is `completed` with no non-zero `exitCode` and no
`outputIndicatesFailure`. `MAX_PATCH_BYTES` is 8192; the summary head is 500
characters.

## Runtime request approval policy

The pinned runtime request payload names an id, kind, status and response
capability but no targets or command, so a real Codex approval carries no
readable target and declines. Decisions use only what the payload proves:

- Declined: EVERY grant. The pinned request payload names an id, kind,
  status and response capability but no authoritative targets, argv,
  working directory, session binding or sandbox attestation, so no
  requested operation can be verified well enough to accept. Reads, edits
  and configured build/test commands proceed under the provider's own
  approval-required policy; the payload's alleged target paths or command
  text can never change the decision, and a stored verdict is never
  trusted (the decision is re-derived at every send). Restoring
  adapter-side grants requires verified structured targets, argv, session,
  sandbox and cwd. Requests without a live response capability are never
  answered at all. Symlink targets, rename endpoints and new-file parents
  are the executing sandbox's boundary; HARD PREREQUISITE for real use:
  an attested per-user sandbox, credentials, immutable checkout and
  confined workspace writes, none of which the adapter can self-verify.
- Answers go out as `runtime-request.respond` with the single re-derived
  decision `decline` only; an `accept` is never sent on this pin. The
  respond command id derives from the request id, so a replayed request
  answers with the same command and T3 deduplicates it. The intent is
  durable before the send (see following above), a settled intent is never
  sent again, and a pending request whose capability switched to non-live
  is settled without a send.
- Decisions are logged through the `log` facade and produce no harness
  events. Quarantined mappings are never answered.

## Ledger

`connect(state_dir)` keeps `registry.json`: per harness run the T3 thread id,
project id, the T3 project id and backend instance that launched it, the
repository root (for diff display-path normalization only), the learned
worktree, per-T3-run statuses, the stable Arca message command id of the
latest admitted message, the admitted follow-ups with the backend turn
each one bound (a follow-up retires only when its own run finishes, by
exact backend id or by the finishing run's `userMessageId`), durable
runtime-response intents (whose stored verdicts are never trusted on
send), and the terminal, quarantined and reconciliation flags.
Writes are atomic (private 0600 temp file, fsync, rename, directory fsync)
and propagated: a dispatch whose ledger write fails returns no receipt and
replays, and a staged launch binding persists before the launch RPC is sent.
Each entry records the harness owner and the T3 project the launch was
staged for; the backend instance is re-checked on every resume path, and an
identity refusal is latched in memory before any fallible write, so a
quarantine whose persistence failed still blocks every effect and every
resume path until a human reconciles.
The directory is held under a kernel advisory lock on a stable,
never-unlinked `registry.lock`: the lock frees automatically when the
owning process dies, two simultaneous openers cannot both hold it, and a
second live opener is refused. Any read error other than a missing file
refuses the open. `wait_idle` waits for the followers AND every spawned
response worker; a worker's in-flight slot is held through its receipt
write, so a clean shutdown never releases the state directory with a
response writer still running. A ledger entry authorizes work
only against its launching backend instance; `attach` quarantines entries
from other instances instead of reusing them, and quarantined mappings are
never subscribed, dispatched to, messaged, stopped or answered. Event
watermarks are not stored here; they live in the harness core and are read
with `HarnessCore::source_watermark`.

## Checks

From `desktop/`:

```sh
cargo fmt -p arca-harness-t3 -- --check
cargo clippy -p arca-harness-t3 --all-targets -- -D warnings
cargo test -p arca-harness-t3
```

`tests/adapter.rs` drives a real `HarnessCore` on a temporary database against
an in-process fake T3 WebSocket server that replays synthetic frames; the
unit tests cover the event mapping, the approval policy, the ledger and the
title rule.
