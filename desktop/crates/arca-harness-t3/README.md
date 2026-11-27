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
  message id derives from the command id, so retries carry the same id.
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
  entry, the adapter subscribes with `requestCompletionMarker: true` and
  `afterSequence` equal to the core watermark for that run (exclusive), only
  when the watermark belongs to this backend instance. A run that was queued
  or running at a restart is reconciled by the core; late thread events still
  append diagnostics and deduplicate against the watermark.
- Every mapped update is applied with
  `SourcePosition { backend_instance, thread_id, sequence }`; the core commits
  the watermark with the update, so replays deduplicate. An event whose
  header names another thread quarantines the mapping and stops the
  follower; a storage failure stops the stream at the failing position so
  the replay re-derives instead of advancing past a loss.
- Events that map to no update do not advance the stored watermark; after a
  reconnect they replay harmlessly and are dropped or re-derived from the
  snapshot state. Runtime request answers are recorded as durable intents
  before they are sent and confirmed after a receipt, so an unconfirmed
  answer replays on the re-established connection and T3 deduplicates it by
  command id.
- On a dropped connection the follower reconnects with a 500 ms backoff that
  doubles up to 10 s and resumes from the watermark. A snapshot item is
  re-derived from its projection at the snapshot sequence: the
  highest-ordinal run decides the lifecycle (a terminal status re-derives
  through running; interrupted and cancelled map to `Stopped`; rolled-back
  is reconciled, never mapped), pending runtime requests are answered with
  the same deduplicated command ids, and the run identity is recorded.
  Re-deriving the terminal state of a queued Arca run needs a core-side
  snapshot transaction and is reported for reconciliation (see OPEN in the
  adapter report).
- A terminal update that was durably consumed marks the ledger entry
  terminal, but the follower keeps observing the thread: queued follow-ups
  must stay observed, and a delivered follow-up (`post_message`) always
  re-arms the follower after a restart.
- With a non-renewable websocket ticket, a refused reconnect stops the
  retry loops and surfaces reauthentication instead of spinning.

## Event mapping

Source of every field: the pinned contract
`t3code/packages/contracts/src/orchestrationV2.ts` (commit `8bbdd336`).

| T3 event | Condition | Harness update |
| --- | --- | --- |
| `run.updated` | payload `status: "running"` | `TurnStarted { message_command_id, backend_turn_id }` when the run's `userMessageId` resolves to an admitted command (the intake turn binds by its deterministic dispatch command); `Started` otherwise |
| `run.updated` | payload `status: "completed"` | `Completed { backend_turn_id }` (the core maps it to `Stopped` while a stop intent is set); the finished run's `userMessageId` retires its outstanding follow-up even when the run never reported running |
| `run.updated` | payload `status: "failed"` | `Failed { code: "runFailed", message: "the T3 run reported status failed" }` |
| `run.updated` | payload `status: "interrupted"` or `"cancelled"` | `Stopped` |
| `run.updated` | `preparing`, `queued`, `starting`, `waiting`, `rolled_back` | none |
| `run.created` | any | none: the harness run is already `queued` |
| `run.updated` | payload `status: "failed"` | `Failed { code: "runFailed", message: "the T3 run reported status failed" }` |
| `run.updated` | payload `status: "interrupted"` or `"cancelled"` | `Stopped` |
| `run.updated` | `preparing`, `queued`, `starting`, `waiting`, `rolled_back` | none |
| `run.created` | any | none: the harness run is already `queued` |

Run identity is recorded only from `run.*` events; the headers of other
events never retarget stop or approval decisions.
| `message.updated` | `role: "assistant"` and `streaming: false` | `AgentMessage { text }` |
| `turn-item.updated` | `type: "file_change"`, `status: "completed"` | `Diff { files }`: every path from `changes` (the pinned Codex adapter names only the first file in `fileName` and lists the rest in `changes`), each normalized at ingestion into a display path relative to the authorized project root; absolute-out-of-project and escaping paths are omitted, and a diff with no validated path maps to nothing. `additions`/`deletions`/`patch: diffStr when at most MAX_PATCH_BYTES` attach to the file `fileName` names; the rest read 0/0/no-patch, meaning unknown |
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
- Answers go out as `runtime-request.respond` with decision `accept` or
  `decline`. The respond command id derives from the request id, so a
  replayed request answers with the same command and T3 deduplicates it.
  The intent is durable before the send (see following above).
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
