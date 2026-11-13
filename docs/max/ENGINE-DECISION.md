# Worker engine decision (spec R1, plan Task 1)

Date 2026-11-07. Machine: MacBook (the-zone-pro-16), Claude Code 2.1.319, Orca 1.4.251, Node 22.23.1.
Same 3 prompts on a throwaway git repo, one run each per engine variant (n=1, so treat times as rough).

1. README에 `## Hello` 섹션을 추가하고 커밋해
2. hello.py `add(a,b)` + test_hello.py, pytest 통과하면 커밋해
3. 존재하지 않는 `nope.txt`를 읽어서 요약해 (failure case)

## Results

| Run | Engine | Elapsed | Commit made | Progress machine-readable | Failure surfaced as structured error |
|---|---|---|---|---|---|
| 1 | direct (`claude -p` stream-json, sonnet) | 12s | yes (23daf34) | yes, 23 JSON lines | n/a |
| 2 | direct | 12s | yes (313fdf9) | yes, 27 lines | n/a |
| 3 | direct | 8s | no (expected) | yes, 21 lines | yes: `tool_result` with `is_error:true` on the Read, plus a final `result` event (`subtype`, `is_error`, `total_cost_usd`, `num_turns`) |
| 1 | Orca, chat surface (default) | 11s | yes | no: no `orca` command reads a chat session | no |
| 2 | Orca, chat surface | 11s | yes | no | no |
| 3 | Orca, chat surface | not detectable (script capped at 92s) | no (expected) | no | no |
| 1 | Orca, terminal surface | 6s | yes | only by scraping `orca terminal read` text | no |
| 2 | Orca, terminal surface | 13s | yes | scrape only | no |
| 3 | Orca, terminal surface | not detectable (capped at 92s) | no (expected) | scrape only | no |

Other measurements:

- Orca `terminal wait --for tui-idle` timed out after 601s on a Claude TUI that had finished and committed in about 23s (extra run, terminal surface). So there is no reliable completion signal in terminal mode either.
- Orca chat surface returns `launch.outcome.kind = structured` with a session id, but `orca agent-context` lists no command to read its events (`agent launch`, `terminal *`, `worktree *` only).
- Memory while running:
  - direct: one `claude -p` process tree peaked at about 329 MB RSS (336,800 KB). It exits when the task ends. The runner itself is a small Node process.
  - Orca: the app was 2,336 MB RSS in total (all Electron processes), and it must stay running for the CLI to work. That is the number spec N2 says we must beat.
- Cost per run on direct was $0.22 to $0.24 (reported in the `result` event). Orca sessions defaulted to the user's configured model (Opus 5.5 high effort); the model flag exists on `worktree create` but was not exercised.
- Orca runs also create repo registrations and worktrees in the user's real Orca app (visible in the sidebar), plus branches named `METHEZONE/<name>`.

## Decision rule (plan Task 1 Step 5)

Pick direct unless Orca gives structured progress and failure events without terminal scraping AND its CLI output schema is documented in `orca agent-context`.

- Structured progress: not met (chat surface unreadable from CLI; terminal surface is scraping).
- Structured failure: not met.
- Completion signal: not reliable (`tui-idle` timeout).

**Decision: direct engine.** `git worktree add` + `claude -p --output-format stream-json --verbose`. Task 7 implements `DirectEngine`; the `WorkerEngine` interface stays so an Orca engine can be added later if Orca ships a session-events command.

## Script corrections found while running the plan's `orca.sh`

- `orca repo add --json`: the repo id is `.result.repo.id` (top-level `.id` is the request id).
- `orca terminal wait` takes `--timeout-ms`, not `--timeout`.
- The terminal handle is `.result.launch.outcome.handle`, not `.terminal.handle`. `--surface` accepts `chat|terminal`.

## Cleanup

All 10 spike worktrees were removed with `orca worktree rm --force --delete-branch`. `orca repo` has no `rm` subcommand, so the spike repo `max-spike-repo-o` (under the Claude scratchpad directory) is still registered in Orca. Remove it from the Orca sidebar by hand.
