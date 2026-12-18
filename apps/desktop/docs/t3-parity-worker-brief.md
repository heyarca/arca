# Worker brief — T3 parity slice

You own ONE slice of `desktop/docs/t3-parity.md` (read the whole file first, including "Product decisions").
Your checkout is a dedicated git worktree (path given in your task). Work and commit only there. Do not push, do not open PRs,
do not build or install the Mac app, do not touch `/Applications` — the coordinator merges all slices, builds, installs and reviews.
Heavy work (builds, tests, simulators) runs on the Studio via the verify script; clean up what you created before reporting.

## How to work
1. Read the T3 reference for each item at commit `8bbdd33` (docs + components + `packages/contracts` schemas) before writing code.
   Confirm the engine method/command and its exact payload in the pinned contracts; never guess a payload.
2. Implement Tier 1 → Tier 2 → Tier 3, in order. One feature (or a tight group) per commit. Commit message: one imperative line + why.
3. Every feature leaves one test that fails if it breaks: a vitest UI test with `fixtureData(...)` (see `apps/desktop/src/test/thread-list.test.tsx`)
   and/or a Rust unit test next to the daemon code. No skipped/stub tests, no TODOs.
4. Verify on the Studio: `desktop/scripts/studio-verify.sh <slice>` (rsyncs, installs, typecheck, eslint, vitest, cargo test).
   Known baseline failures (5, not yours — leave them): dossier "Overdue", desktop-shell-nav "Recent recordings", memory.test.tsx ×3.
   You must not add any other failure. Run it at least every few commits and before you report.
5. Daemon routes: also prove them against the real engine once. On the Studio build `cargo build --release -p arca-harnessd` and run
   `target/release/arca-harnessd --desktop-chat <tmpdir>/state ~/work/arca-app-preview/desktop/apps/electron/resources/engine/t3 e2e-local`
   with a 64-hex bearer written to its stdin; it prints `listening <port>`; call routes with `Authorization: Bearer <hex>`; use temp
   folders/temp git repos only; kill it and delete the temp dir after. Paste the real responses in your report.
6. Keep the MacBook quiet: no pnpm/cargo/xcodebuild on the MacBook. Editing, git and reading are fine locally.

## Shared files (other slices edit them too)
`data/contract.ts`, `apps/electron/src/data/electronData.ts`, `preload.ts`, `bridge.ts`, `data/adapter.ts`, `strings/en.json`, `strings/ko.json`,
`crates/arca-harnessd/src/desktop_chat/mod.rs` (route list), `App.tsx`, `screens/Chat.tsx`, `apps/electron/tests/preload.test.ts`.
In these, make small append-style edits next to related code; don't reorder, reformat or rename existing things.

## Quality bar
- Behave like T3 (copy its logic freely), look like Arca (existing tokens/components/CSS files; no new UI library unless the item needs one,
  and then lazy-load it). Respect light/dark and reduced motion. Nothing may make startup or typing slower.
- Every user-visible string in both `en.json` and `ko.json`. Korean: natural spoken Korean, short, no translationese (~를 통해/~에 의해/되어진다), no emoji.
- Validate inputs at the daemon boundary (ids, paths stay inside the project, no caller text reaching git/shell args).
- Never auto-decline, auto-delete or force anything the user didn't ask for.

## Report (final message)
A table: item | done / partial / skipped | commit sha | test name | evidence (verify output lines, real daemon responses).
Then: anything skipped and why, open risks, what you left running (should be nothing) and the final `git log --oneline` of your branch.
