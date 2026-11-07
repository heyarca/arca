# Arca Max M1 acceptance (local relay run)

Date 2026-11-07, MacBook. Run against a LOCAL relay (Next dev on :4174) and a local Postgres DB `arcamax_e2e` (localhost:54329).
Not run against prod or a Vercel preview.

## Deviations from plan Task 11
- Steps 1-2 replaced: no prod migration, no `vercel deploy`. `drizzle/0009_arca_max.sql` was applied to a fresh `arcamax_e2e` DB with minimal `organizations/users/devices` tables, plus 1 org, 1 user (min@local.test), 1 claimed device.
- Token minted with `issueDeviceToken()` using a random local `ARCA_DEVICE_SECRET`. It is stored in the login keychain (service `arca-max`, accounts `runner` and `app`). It is local-only and will not verify against prod; re-pair for real use.
- Runner was started by hand (not via LaunchAgent).
- The Mac was screen-locked, so the built app could not open a window. The screenshot is a headless render of the app's real `ChatView`/`CardView` (compiled from `apps/arca/ArcaMax/*.swift` + ArcaMaxKit) against the live local relay, with the token passed by env instead of keychain.
- Messages were POSTed to `/api/arca/max/events` with the token (same API the app uses).

## Results
| # | Item | Result | Numbers |
|---|---|---|---|
| 1 | N1 latency | PASS | ack minus user_msg: 38, 29, 313, 285, 254, 223, 70, 176 ms (max 313 ms, limit 1000). First message: worker_started 4.55 s after (limit 10 s). 5 messages sent within 0.2 s while a worker ran. Plain answers took 3.7-17 s under load; path questions answered via `claude -p` took about 70-75 s (see Findings). |
| 2 | F4 routing | PASS | `routing-live.mjs`: 20/20 (need 18) |
| 3 | F6/F7 worker | PASS | worker card with 4 steps (init, 2 tools, text), `worker_done` ok, commit `7e94896` on branch `max/b6d8a75f` in ~/orca/projects/research. test-max.md not on main. |
| 4 | F5 status | PASS | "반지 어디까지 했지?" answered from ledger, card shows "근거 20개". |
| 5 | F8 artifact | PASS after fix | answer contained the path and an `artifact` event was emitted (bug fixed, see below). Artifact card `index.html` rendered. QuickLook preview itself not exercised (locked screen). |
| 6 | N2 weight | PASS | After 5 min idle: Arca Max app 46-48 MB RSS (live ChatView harness with streaming 44-45 MB) vs Orca 678-880 MB RSS summed over 17 processes. Bundle: Arca Max.app 476 KB vs Orca.app 725 MB. Caveat: the real app binary blocked on a keychain ACL prompt (see Findings), so its RSS is a no-window baseline; the harness number is the realistic one. |
| 7 | N3 secrets | PASS | `SELECT count(*) ... ~ 'sk-...|xox..|ghp_...'` on max_events: 0 (45 events). |

Screenshot: /private/tmp/claude-501/-Users-minsungpark-orca-projects-CORE/b404b9a8-93a7-4ad8-b2ef-36a28f631661/scratchpad/arca-max-e2e.png

## Bugs found and fixed
1. 519b2da runner: a path in a plain (non-worker) answer produced no artifact event, and the artifact regex missed paths in backticks, so item 5 failed. Now both paths emit artifacts and quotes/backticks are tolerated (test added).
2. 45cf3c4 app: header always showed "기기 꺼짐" because `ISO8601DateFormatter` rejects the relay's fractional-second timestamps. Added `parseRelayDate` (test added). Also render markdown in agent/worker cards (raw `**` was shown).

## Findings left open
- Keychain: the app read of an item created with `security add-generic-password` blocks on an access prompt (even with `-A`, due to partition list). At real pairing Min must click "Always Allow" once, or the pairing step should create the item from the app itself.
- Plain-answer latency: `claude -p` for non-worker answers runs agentic in the runner cwd; a path lookup took 70-75 s. Consider `--tools ""` or a lighter cwd for answers (M2).
- Cleanup: worktrees removed; branch `max/047afded` deleted. Branch `max/b6d8a75f` (holds only the test-max.md commit) still exists because `git branch -D` was denied in this session: run `git -C ~/orca/projects/research branch -D max/b6d8a75f`.
- Not done (needs Min): prod migration (0009), preview/prod deploy, real device pairing, LaunchAgent install, QuickLook check on an unlocked screen.
