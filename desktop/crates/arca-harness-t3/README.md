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
- Workspace strategy: `Worktree { baseRef }` from `AuthorizedProject.base_ref`
  when the policy pinned one, otherwise `Root`. The learned `worktreePath`
  from the launch projection or thread events is kept in the ledger and used
  by the approval policy; the repository root is the fallback.
- The T3 project id, model selection, runtime mode (`approval-required`) and
  configured build/test commands come from the adapter `ProjectMap`, keyed by
  the harness project id. An unknown project is rejected.
- `post_message` dispatches `message.dispatch` with `queue_after_active`; the
  message id derives from the command id, so retries carry the same id.
- `stop` cancels queued work (`queued-run.cancel` for T3 runs in preparing,
  queued or starting) or interrupts the active turn (`run.interrupt`); with no
  known T3 run it reports the stop accepted without sending a command. The
  receipt alone does not stop the run: terminal evidence arrives as a
  `Stopped` update (T3 `interrupted` or `cancelled`), which the core maps
  against the persisted stop intent.
- `resolve_approval` is a no-op: Arca push and pull request approvals are
  executed by the Harness executor, never by T3.

## Thread following and watermarks

- After a successful dispatch, and on `attach` for every non-terminal ledger
  entry, the adapter subscribes with `requestCompletionMarker: true` and
  `afterSequence` equal to the core watermark for that run (exclusive), only
  when the watermark belongs to this backend instance. A run that was queued
  or running at a restart is reconciled by the core; late thread events still
  append diagnostics and deduplicate against the watermark.
- Every mapped update is applied with
  `SourcePosition { backend_instance, thread_id, sequence }`; the core commits
  the watermark with the update, so replays deduplicate.
- Events that map to no update do not advance the stored watermark; after a
  reconnect they replay harmlessly and are dropped or re-derived from the
  snapshot state.
- On a dropped connection the follower reconnects with a 500 ms backoff that
  doubles up to 10 s and resumes from the watermark. A snapshot item is
  re-derived from its projection (the highest-ordinal run decides) at the
  snapshot sequence.
- The follower stops once a terminal update (`Completed`, `Failed` or
  `Stopped`) is applied or deduplicated and marks the ledger entry terminal.

## Event mapping

Source of every field: the pinned contract
`t3code/packages/contracts/src/orchestrationV2.ts` (commit `8bbdd336`).

| T3 event | Condition | Harness update |
| --- | --- | --- |
| `run.updated` | payload `status: "running"` | `Started` |
| `run.updated` | payload `status: "completed"` | `Completed` (the core maps it to `Stopped` while a stop intent is set) |
| `run.updated` | payload `status: "failed"` | `Failed { code: "runFailed", message: "the T3 run reported status failed" }` |
| `run.updated` | payload `status: "interrupted"` or `"cancelled"` | `Stopped` |
| `run.updated` | `preparing`, `queued`, `starting`, `waiting`, `rolled_back` | none |
| `run.created` | any | none: the harness run is already `queued` |
| `message.updated` | `role: "assistant"` and `streaming: false` | `AgentMessage { text }` |
| `turn-item.updated` | `type: "file_change"`, `status: "completed"` | `Diff { files: [DiffFile { path: fileName, additions, deletions, patch: diffStr when at most MAX_PATCH_BYTES }] }` |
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

- Allowed: file reads and file changes whose paths all stay inside the run
  worktree (relative paths resolve inside it), and command or permission
  requests whose trimmed command text exactly matches one configured
  build/test command.
- Denied: everything else, including paths outside the worktree, arbitrary
  shell, network commands, git credentials, MCP elicitation, user input,
  auth refresh, dynamic tool calls and unknown kinds.
- Answers go out as `runtime-request.respond` with decision `accept` or
  `decline`. The respond command id derives from the request id, so a
  replayed request answers with the same command and T3 deduplicates it.
- Decisions are logged through the `log` facade and produce no harness
  events.

## Ledger

`connect(state_dir)` keeps `registry.json`: per harness run the T3 thread id,
project id, repository root, learned worktree, last seen T3 run id and status,
and the terminal flag. Writes are atomic (temp file, fsync, rename). Event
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
