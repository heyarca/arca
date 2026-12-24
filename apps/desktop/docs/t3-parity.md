# T3 Code parity — gap table and work slices

Goal (Minsung Park, 2026-12-03): Arca Mac must be usable for day-to-day development the way T3 Code is.
Reference = T3 Code at the commit Arca bundles: `~/orca/projects/t3code` @ `8bbdd33`
(`git -C ~/orca/projects/t3code show 8bbdd33:<path>`, `git -C ~/orca/projects/t3code grep -n <pat> 8bbdd33 -- <paths>`;
user docs in `docs/user/*.md`, UI in `apps/web/src/components/*`, RPC names in `packages/contracts/src/rpc.ts`).
Copying T3's behavior, layout logic and code is allowed (MIT). Keep Arca's look (rounded floating sidebar, pill rows, Satoshi/Pretendard, accent `#ff6000` only where earned).

Arca layers for every feature: UI `apps/desktop/src` → contract `data/contract.ts` → Electron adapter `apps/electron/src/data/electronData.ts`
(+ `main.ts`/`preload.ts`/`bridge.ts` for OS things) → daemon routes `crates/arca-harnessd/src/desktop_chat/mod.rs` → pinned T3 engine via
`rpc.unary("<method>")`, `orchestration.dispatchCommand` (`cmd:` below), `projects.mutate`, or `/api/orchestration/shell`.
Almost every gap below already exists in the pinned engine; the work is wiring + UI.

Status keys: ❌ missing · 🟡 partial. Size S/M/L. Tier 1 = blocks daily dev, do first. Tier 2 = expected by a T3 user. Tier 3 = large/rare.

## Product decisions (override T3 where they conflict)
- Arca has one login (Google via Arca). No Clerk, no T3 Connect, no guest links, no managed policy, no SSH/Tailscale/LAN environments, no T3 cloud mobile push. The phone link is Arca's own relay. These rows are N/A.
- Full access stays the default. Other modes stay under Advanced. But a request that needs approval must never be silently declined: show a card.
- Shortcuts follow T3 (`docs/user/keybindings.md`) except: ⇧⌘N stays Record (Arca core); new local/scratch thread = ⌥⌘N. ⌘F = find in current thread (T3); sidebar search moves to its button and ⌘K.
- Do not delete Arca developer surfaces; extend them. Nothing may make the app feel slower than T3 (lazy-load heavy viewers).

## Slice A — Sidebar, threads, projects, attention, palette, notifications
Files mostly owned: `components/ThreadList.tsx`, `styles/thread-list.css`, `data/useChat.ts` (thread list/projects parts), `data/commandPalette.ts`, `components/CommandPalette.tsx`, `App.tsx` shortcuts, daemon `threads.rs` + `shell_rows` in `mod.rs`, Electron `main.ts` notification/badge.
Tier 1
- 🟡 Live sidebar: subscribe `orchestration.subscribeShell` (or poll shell cheaply) instead of load-on-mount; keep shell fields `shell_rows` drops (`mod.rs:422-470,549`): `pendingRuntimeRequest`, `latestRun`, `lastVisitedAt`, `settledAt`, `snoozedUntil`, `hasActionableProposedPlan`, `lineage`, `branch`, `worktreePath`. M
- 🟡 Status pill per row: Pending approval / Awaiting input / Working / Failed / Plan ready / Completed-unseen (T3 `Sidebar.logic.ts:1233-1335`). M
- ❌ Read/unread: `cmd:thread.visit` on open, `cmd:thread.mark-unread` in menu. S
- 🟡 Hide child threads (subagent/side chats) by `lineage` so ⌘1–9 order is right. S
- 🟡 Notifications: failed turns say failed (now "finished", `turns.rs:631-635`, `main.ts:96-107`); fire on needs-input/approval; dock badge = threads needing attention from state (`main.ts:92,326`). S
- ❌ Settle/unsettle (`cmd:thread.settle`/`unsettle`, ⇧⌘S), Settled section, respect engine auto-settle (`settledAt`); per-thread auto-settle Never (`cmd:thread.auto-settle.set`). M
- ❌ Snooze/wake (`cmd:thread.snooze`/`unsnooze`, presets + custom), Snoozed section; Working section. M
- 🟡 ⌘K palette: thread results via `orchestration.searchThreads` (message text, project, branch), more actions (add project, new thread in…, project settings, pin project, settings sections, theme), `>` action-only mode. M
Tier 2
- ❌ Regenerate title (`cmd:thread.metadata.update{regenerateTitle:true}`); copy reference/ID/branch/path (⇧⌘C); new thread on branch; filter by project. S
- ❌ Undo toast for sidebar actions (5 s, ⌘Z) dispatching the inverse. S
- ❌ Drag reorder (`cmd:thread.pin.reorder`, `cmd:thread.active.reorder`). M
- 🟡 Collapsible project groups (←/→); ↑/↓ row navigation, Enter, F2 rename. S
- 🟡 Hide sidebar ⌘B; back/forward ⌘[ ⌘]; F6 area cycling. S
- ❌ Project pin (⇧⌘P), archived projects view with unarchive, project icon picker (`project.update{pinned,archived,projectIcon,faviconPath}`). S
- 🟡 Row details: branch/worktree/PR badges. Show unsent drafts in sidebar. Drop files on a row. S
- ❌ ⌥⌘N scratch thread; "Turn into project" (`projects.createFromThread`). S
- ❌ Add project by clone / new repo (`projectClone.start`, `projects.createNew`). M
Tier 3
- ❌ Background start / multi-model launch (`orchestration.launchThread`). M
- ❌ Open thread beside / side chats (`cmd:thread.fork`, `orchestration.getThreadFamily`). L
- ❌ Screen-reader `aria-live` turn announcements; tool-call visibility setting (show all / hide successful / zen). S

## Slice B — Composer, runs, messages
Files mostly owned: `components/Composer.tsx`, `ComposerMenu.tsx`, `composerMenu.ts`, `ModelPicker.tsx`, `QuestionCard.tsx`, `WorkLog.tsx`, `UndoTurn.tsx`, `MarkdownContent.tsx`, `packages/markdown`, `Attachments.tsx`, message area of `screens/Chat.tsx`, daemon `turns.rs`, `questions.rs`, `composer.rs`.
Tier 1
- ❌ Approval card: replace auto-decline (`turns.rs:642-653`, `arca-harness-t3/src/policy.rs:173`) with an approve/decline card (`cmd:runtime-request.respond`), incl. subagent approvals in parent. M
- 🟡 Rewind: offer "keep changes" (`checkpoint.rollback restoreFiles:false`), put the prompt back in the composer, work on folder threads too. S
- ❌ Copy whole message; fork from a reply (`cmd:thread.fork`). S
- ❌ Queue: Resume paused queue (`cmd:queue.resume`), Send now / steer (`cmd:queued-message.promote-to-steer`), reorder (`cmd:queued-run.reorder`); force stop (`orchestration.forceStopThread`). S
- ❌ Thread titles: send `titleSeed` on first dispatch / `generateTitle` on launch (`turns.rs:340`, `useChat.ts:303`). S
- 🟡 Usage limits next to the composer, limit-hit banner with reset time, context-window meter (`server.getUsageSummary`, provider `usageLimits`). M
- 🟡 Syntax highlighting in code blocks (lazy-loaded), mermaid optional. M
Tier 2
- ❌ Plan mode toggle (`cmd:thread.interaction-mode.set`, `Chat.tsx:117-118` forces default) + proposed plan card with Run (`message.dispatch` + `sourcePlanRef`). S
- ❌ ↑/↓ prompt recall; ⌘S prompt stash; drafts survive reload (persist). S
- ❌ HEIC→JPEG, resize large photos, paste ≥32 KiB becomes a file. S
- 🟡 `$` opens skills; `/clear` (fresh provider session), `/model`, `/usage-limits`. S
- ❌ `@thread`, `@model`, `#PR` mentions; terminal-output and diff context chips. M
- 🟡 Work log: todo rows render (`WorkLog.tsx:51`), live command output (`orchestration.subscribeCommandOutput`). S
- 🟡 Questions: attachments in answers, dismiss async questions (`cmd:thread.user-input.dismiss`). S
- ❌ MCP OAuth sign-in notice (`provider.mcpSignIn.start/complete`). S
- 🟡 Effort shortcuts; handoff notice when switching provider mid-thread; save image from viewer. S
Tier 3
- 🟡 Voice dictation into the draft (`/api/voice/transcribe`) — Talk stays as is. M
- 🟡 Provider-native subagents view + stop (`orchestration.getNativeChildWork`, `cmd:subagent.stop`). M
- ❌ Cite selected reply text into composer; live markdown in composer; suggested next prompt (`orchestration.subscribePromptSuggestion`). M

## Slice C — Workspace tools: diffs, git, terminal, files, preview, scripts
Files mostly owned: `components/GitCard.tsx`, `ChangedFiles.tsx`, `CheckpointPanel.tsx`, `checkpointPatch.ts`, `TerminalPanel.tsx`, `terminalTabs.ts`, `PreviewPanel.tsx`, `MarkdownPanel.tsx` (→ general file viewer), `screens/Browser.tsx`, daemon `git.rs`, `checkpoints.rs`, file routes in `projects.rs`, `terminal.rs`.
Tier 1
- ❌ Diff sources: Uncommitted and Branch-vs-base (`review.getDiffPreview`), Commits view (`review.getBranchCommits`, `review.getDiffFileContents`). M
- ❌ AI commit message (omit `commitMessage` in `git.runStackedAction`), per-file selection (`filePaths`), one-step commit+push / commit+push+PR, create branch (`vcs.createRef`), remote branches + search in switcher. S each
- ❌ Project actions from `t3.json` scripts (run in a terminal tab), `runOnWorktreeCreate` on new worktrees, `previewUrl`. M
- 🟡 Open any file: code viewer (syntax, line numbers), images, CSV, PDF; editor picker + open at file:line (`shell.openInEditor` with `position`, `server.getConfig.availableEditors`), not just `.md`. M
- ❌ File browser tree (`projects.listEntries`, `projects.searchEntries`); ⌘P go to file; ⇧⌘F content search (`projects.searchContents`). M
Tier 2
- 🟡 Split (side-by-side) diff, whitespace toggle, find in diff, scroll through all files, expand context. M
- ❌ Inline diff comments sent to the composer. M
- ❌ Terminal splits, ⌘⇧[ ] next/prev, clear (`terminal.clear`), send terminal output to composer. M
- ❌ Live git status (`subscribeVcsStatus`). S
- ❌ Reuse an existing worktree; worktree cleanup now / rules (`vcs.removeWorktree`, `server.runStorageCleanup`); worktree setup progress. M
- 🟡 Preview: multiple tabs, viewport presets, discovered local servers (`subscribeDiscoveredLocalServers`). M
- ❌ HTML visual replies (T3 html renders). M
Tier 3
- ❌ In-app PR view: diff, checks, comments, review, merge (`pullRequests.*`); link/watch PR on thread (`cmd:thread.pull-request.link/.watch`); work on a PR (`git.preparePullRequestThread`). L
- ❌ Issues browse/link (`issues.*`, `cmd:thread.issue.link`). L
- ❌ Publish repo (`sourceControl.publishRepository`). M
- ❌ Multi-repo: per-repo git, repo picker, tracked folders (`workspace.listFolders/scanFolders`, `project.update{trackFolders}`). L
- ❌ Agent browser tools (`preview.*` hosted by Arca), element picker/annotate. L
- ❌ MCP Apps. L

## Slice D — Settings, providers, platform
Files mostly owned: `screens/Profile.tsx`, `Account.tsx`, `components/ProviderSetup.tsx`, `ProviderLoginPanel.tsx`, `StatusPanel.tsx`, `QuestPanel.tsx`, `design/appearance.tsx`, daemon `setup.rs`, `engine.rs`, Electron `updates.ts`, `providerCatalog.ts`, logging in `main.ts`.
Tier 1
- ❌ Logs: write engine + daemon + Electron logs to files (`engine.rs:75-76` sends to null), "Open logs" in Settings; diagnostics view (`server.getTraceDiagnostics`, `getProcessDiagnostics`, `getHostResources`). M
- ❌ `continueThreadsAfterServerUpdate` → true (`engine.rs:255`); keep-awake toggle. S
- ❌ Provider: sign out / remove method (`provider.auth.logout`, `removeMethod`), disable, update CLI (`server.updateProvider`), uninstall. S
- ❌ Provider instance settings: env vars, binary path, launch args, custom model IDs, second account (`server.updateSettings` providerInstances). M
- ❌ Project settings page: default model, default folder/worktree, icon, scripts, worktree cleanup (`projects.mutate` project.update). M
- ❌ Agent secret-request card (`secrets.answerRequest`) so threads don't stall. S
Tier 2
- ❌ Keybinding customization page (`server.upsertKeybinding`, `server.removeKeybinding`) — all shortcuts read from one table. M
- ❌ Font sizes (interface, code, terminal) and families; panel motion toggle. S
- ❌ Usage page: tokens, cost, history (`server.getUsageSummary`, `refreshUsageRates`), ⌘U. M
- 🟡 Updates: real feed by default (GitHub Releases), Settings section, channel. S
- ❌ Storage: DB size/reclaim, cleanup (`server.getDatabaseStorage`, `reclaimDatabaseSpace`, `runStorageCleanup`). S
- 🟡 Linked devices list + revoke (relay `DELETE /revoke?device=`). S
- 🟡 Welcome: reopenable, project import, import Claude/Codex/Pi sessions (`agentSessions.scan/import`). M
- ❌ Secrets settings (1Password, `op://`, `server.checkSecretSource`). M
- 🟡 Launch at login / background mode so the phone link works without the window. M
Tier 3
- ❌ ACP registry / local ACP agents (`server.searchAcpRegistry`, …). M
- ❌ Theme gallery/editor/import. L
- ❌ Outside agents over MCP (engine `/mcp` route exposed safely). M
- ❌ Workflows & scheduled tasks UI (`workflows.*`, `scheduledTasks.*`). L
- ❌ Device panel (iOS Simulator/Android) (`device.*`). L
- ❌ CLI (`arca` launcher: thread, project, doctor). L
- ❌ Default browser registration. S

## N/A (by decision)
Clerk/T3 Connect sign-in, guest links, managed policy, SSH/LAN/Tailscale environments, T3 cloud mobile push/Live Activities, Triage (files issues against the T3 engine), V1→V2 thread migration, OTLP export.
