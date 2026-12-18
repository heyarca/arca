# Desktop performance follow-up on Mac Studio

The packaged 300-message scroll took 211.9 ms at the median, down from 383.7 ms. The target was below 250 ms. Idle RSS fell from 927.6 to 866.6 MiB and remained 266.6 MiB above the 600 MiB target. Two of the three scroll runs met the target. One took 356.5 ms. Renderer RSS after streaming increased by 17.8 MiB. The provider catalog and resource monitor were live in every idle sample.

The first launch of each newly packaged app spent most of its time before Electron reached Arca's first main-process mark. An independent launch of an APFS copy took 3218 ms to focus the composer, including 2936 ms to main. During that interval, 333 samples of the main thread were at the entry to the macOS dynamic loader (`_dyld_start + 0`). Gatekeeper scans and notarization lookups occurred during the fresh baseline launch. The OS redacted their paths, so the specific check responsible for the delay is unconfirmed. Subsequent launches on fresh profiles were faster. PR #150 did not capture stages or stacks for its original 2762 ms event.

## Measurements

| Metric | Before runs | Median | After runs | Median |
|---|---|---:|---|---:|
| Cold composer (ms) | 3029.0 / 246.0 / 256.0 | 256.0 | 2716.0 / 268.0 / 289.0 | 289.0 |
| Cold spawn to main (ms) | 2774.0 / 72.0 / 74.0 | 74.0 | 2462.0 / 78.0 / 89.0 | 89.0 |
| Cold provider catalog (ms) | 4365.0 / 1321.0 / 1571.0 | 1571.0 | 3885.0 / 1362.0 / 1599.0 | 1599.0 |
| Warm composer (ms) | 306.0 / 346.0 / 293.0 | 306.0 | 280.0 / 302.0 / 269.0 | 280.0 |
| Warm provider catalog (ms) | 1039.0 / 1231.0 / 997.0 | 1039.0 | 1030.0 / 1045.0 / 1082.0 | 1045.0 |
| Idle CPU (% of one core) | 1.2 / 1.3 / 1.3 | 1.3 | 1.0 / 1.0 / 1.1 | 1.0 |
| Idle total RSS (MiB) | 929.7 / 630.4 / 927.6 | 927.6 | 865.8 / 866.6 / 871.5 | 866.6 |
| Scroll task (ms) | 383.7 / 510.4 / 316.6 | 383.7 | 211.9 / 185.0 / 356.5 | 211.9 |
| Scroll script (ms) | 12.0 / 12.6 / 9.5 | 12.0 | 11.7 / 8.8 / 14.8 | 11.7 |
| Scroll layout (ms) | 0.0 / 0.0 / 0.0 | 0.0 | 0.0 / 0.0 / 0.0 | 0.0 |
| Scroll style (ms) | 0.0 / 0.1 / 0.0 | 0.0 | 0.0 / 0.1 / 0.1 | 0.1 |
| Stream task (ms) | 461.5 / 560.3 / 550.9 | 550.9 | 481.1 / 473.2 / 516.2 | 481.1 |
| Renderer after stream (MiB) | 414.1 / 392.3 / 412.5 | 412.5 | 430.3 / 450.8 / 413.4 | 430.3 |

### Idle RSS by process

| Process / MiB | Before runs | Median | After runs | Median |
|---|---|---:|---|---:|
| Arca | 161.3 / 139.9 / 161.0 | 161.0 | 161.4 / 161.3 / 161.3 | 161.3 |
| Arca Helper 1 | 79.3 / 61.9 / 79.2 | 79.2 | 78.7 / 79.2 / 79.2 | 79.2 |
| Arca Helper 2 | 49.3 / 43.0 / 49.3 | 49.3 | 49.3 / 49.3 / 49.3 | 49.3 |
| Arca Helper (Renderer) | 144.5 / 106.1 / 144.8 | 144.5 | 144.3 / 144.6 / 144.7 | 144.6 |
| arca-harnessd | 16.6 / 14.4 / 16.6 | 16.6 | 16.5 / 16.6 / 16.5 | 16.5 |
| t3 | 471.7 / 260.4 / 469.6 | 469.6 | 408.6 / 408.5 / 413.5 | 408.6 |
| t3-resource-monitor | 7.0 / 4.6 / 7.1 | 7.0 | 7.0 / 7.1 / 7.0 | 7.0 |

## Why scroll and memory changed

In a separate baseline Chromium trace the main renderer spent 243 ms in the paint lifecycle, including 198 ms updating paint and 43 ms handing paint artifacts to the compositor. These intervals nest. The packaged benchmark's script and layout columns show why React memoization, the streaming text hook and Markdown parsing were poor candidates for this scroll workload. The trace locates today's cost. It cannot attribute the historical difference between PR #150's two sets of three to the memo split.

In long lists, each row now establishes a perspective root. Blink conservatively retains the subtree's paint record across scroll offsets under perspective. All message content is 2D. Smaller lists keep their original rendering path. A live comparison on the same fixture measured 441 ms before applying this rule, 189 ms with it and 438 ms after reloading the control. A windowed prototype that detached rows and restored them during scroll traded paint for script and layout work. It took 524 ms in a separate diagnostic pass. Only the regular packaged harness contributes to the table above.

A separate synthetic catalog lookup with an aggregate-only V8 probe found a main isolate and six worker isolates. At roughly 15 seconds the main isolate used 119.0 MiB of a 188.2 MiB heap, with 26.7 MiB of external memory. The workers used approximately 4.5–6.1 MiB of JS heap each. The pinned upstream SQLite client specifies four WAL readers, and has writer and checkpoint worker implementations. The probe did not attribute each thread to a subsystem. The signed-out idle process tree included the resource monitor and showed no resident provider CLI. Native allocations, file-backed code and unused heap capacity also contribute to RSS. One baseline vmmap sample showed 72 MiB resident in empty small malloc regions.

The bundled executable now sets V8's maximum semi-space size to 2 MiB in its own Node single-executable configuration. The catalog probe measured 113.7 MiB used of 129.7 MiB with this setting. A separate 224 MiB old-generation cap reduced process RSS by only a further ~4 MiB in this short probe. The shipped configuration keeps the normal old-generation limit for larger conversations and does not set NODE_OPTIONS in the provider environment. The comparison holds the engine ready throughout the idle sample.

The packaged hit-test, Markdown highlight selection and keyboard reaction focus passed before and after. The 300-row fixture had the same scroll height (62354 CSS px), sampled row height (185 px) and bubble width (612 px). The complete synthetic reply reached token 48 and 302 rows on every warm run. Desktop Vitest passed 307 tests and Electron Vitest passed 150. No Rust source changed.

## Replication Appendix

**Access and snapshot.** Mac Studio M4 Max, arm64, macOS 26.3, Electron 45.5.0, 2026-12-01 KST. A local GUI login, the repository, pinned engine source and packaging prerequisites are required. The baseline is main at `7953d735`, which contains PRs #150 and #151. Both builds use the same daemon and Talk/Whisper helpers and upstream T3 revision `8bbdd336`. The harness driver used Studio's Node 26.13.1. The pnpm desktop workspace selects Node 26.5.0 and pnpm 9.15.9.

**Signals and sensitivity.** Sum final per-process `ps` RSS after 60 seconds on signed-out Home. Chromium helpers are sorted within each run by RSS. RSS counts shared mappings in multiple processes. A process may lose resident pages as host memory pressure changes. The baseline's second run was lower across the process tree, including T3 at 260.4 MiB. Choosing the minimum instead of the median would reverse the memory comparison. TaskDuration is renderer main-thread work, not elapsed scroll time. The fixture exercises 300 Markdown messages, 121 animation frames and a completed 48-update stream. The interactive check requires a visible, focusable React composer. The engine check requires a live provider catalog.

**Commands.** From the desktop workspace of each revision, stage the release daemon, Whisper/Talk resources and the matching engine. Run the engine build script from its pinned Node 26.13.1 / pnpm 12.14.0 toolchain. Use the follow-up's benchmark script for both bundles to collect identical startup markers.

```sh
export CARGO_BUILD_JOBS=4
pnpm install --frozen-lockfile
pnpm --filter @arca/electron build:renderer
pnpm --filter @arca/electron build:main
pnpm --filter @arca/electron exec electron-builder --dir --mac --arm64
node scripts/desktop-perf.mjs apps/electron/release/mac-arm64/Arca.app > results.jsonl
pnpm --filter @arca/desktop exec vitest run --maxWorkers=1
pnpm --filter @arca/electron exec vitest run --maxWorkers=1
```

**Derivation.** For each metric, take the middle of the three sorted observations for its launch mode. Each cold start creates a fresh profile; the following warm start reuses it. Startup stage values subtract the host timestamp immediately before spawn. CPU percentage equals elapsed process-tree CPU seconds divided by elapsed wall seconds times 100. CDP durations subtract `Performance.getMetrics` before the scroll or stream from the same counters immediately afterward and multiply by 1000.

**Rebuild and diagnostics.** Run three pairs per binary with the command above. For paint attribution, collect a separate CDP trace with categories `devtools.timeline,cc,blink` around the same scroll. For heap attribution, launch a separate disposable profile, instrument only the local engine with a Node preload that samples `process.memoryUsage()`, `v8.getHeapStatistics()` and worker thread IDs, and request the provider catalog. On the packaged engine PID use `vmmap -summary -resident`. For first launch timing, sample the Electron PID immediately after spawning a fresh copy of the app with `sample PID 2 5`. Tracing and heap instrumentation were excluded from the reported benchmark.

**Drift and limits.** Local unsigned Electron packages on shared hardware. The OS file cache stayed intact. Each measurement is three observations. Provider turns with real credentials, peak heap under sustained provider load, OS-cache-cold/rebooted runs, signed/notarized distribution, and assistive technology were not measured. The procedure makes no changes to Gatekeeper. No provider behavior or authentication was changed.

## Desktop idle memory on December 1, 2026

Idle RSS fell from 902.3 to 789.3 MiB on the Studio. The median exceeds the 600 MiB budget by 189.3 MiB. After one chat and closing the panels, RSS fell from 999.3 to 901.3 MiB.

| Process (MiB) | Before, idle | After, idle | Before, after chat | After, after chat |
|---|---:|---:|---:|---:|
| t3 | 424.2 | 300.4 | 426.5 | 317.5 |
| Arca | 163.5 | 163.4 | 180.6 | 180.5 |
| Renderer | 149.8 | 150.2 | 176.8 | 177.6 |
| Chromium helper 1 | 90.0 | 100.6 | 94.8 | 105.4 |
| Chromium helper 2 | 49.8 | 49.8 | 49.8 | 49.8 |
| arca-harnessd | 17.7 | 17.7 | 20.0 | 19.8 |
| t3-resource-monitor | 7.0 | 7.0 | 7.0 | 7.0 |
| Local provider peer | 0.0 | 0.0 | 42.9 | 43.0 |
| caffeinate | 0.0 | 0.0 | 0.0 | 0.0 |
| Total | 902.3 | 789.3 | 999.3 | 901.3 |

Each column reports the median of three fresh profiles. The total is the median of the three process-tree sums. Unused processes count as zero. The two anonymous Chromium helpers are ordered by RSS within each run. RSS counts shared pages in each process.

| Measurement | Before runs | Median | After runs | Median |
|---|---|---:|---|---:|
| Cold composer (ms) | 602 / 9399 / 399 | 602 | 493 / 324 / 331 | 331 |
| Cold engine catalog (ms) | 1968 / 10486 / 1876 | 1968 | 3846 / 1525 / 1496 | 1525 |
| First visible reply (ms) | 518 / 511 / 517 | 517 | 512 / 504 / 515 | 512 |
| Idle RSS (MiB) | 898.5 / 902.3 / 903.7 | 902.3 | 795.4 / 789.3 / 777.4 | 789.3 |
| After chat RSS (MiB) | 991.4 / 999.3 / 1000.5 | 999.3 | 907.8 / 901.3 / 888.0 | 901.3 |

The baseline was main at `58f738b5`. Both arms used the same release renderer, Electron main, release harnessd, Electron 45.5.0 runtime extracted from the distribution, and upstream T3 revision `8bbdd336`. The dedicated Studio clone ran on macOS 26.3, M4 Max, with 48 GiB of RAM. This measures locally assembled app runtimes. A signed installer, Electron Builder packaging and overnight behavior remain untested.

A live catalog preceded each 60-second idle sample. The test sent a prompt through the React composer, private harnessd and T3. A local Codex protocol peer provided two deltas. The driver observed the first visible text, waited for the full response, opened and closed the terminal preview panel, closed the terminal tab, then sampled another 60 seconds. The peer stays in the post-chat total. Cold means an empty app profile. The OS cache was warm, and some study instances ran concurrently on the shared GUI. Both timing series show multi-second startup outliers. Their cause was not established.

The SEA now embeds the bootstrap and reads the minified CLI from sibling ESM chunks. Dynamic import boundaries allow unused modules to stay off the startup path. V8 memory saver keeps the existing 2 MiB semi-space without capping busy conversations. The SQLite pool still admits four concurrent readers. A released reader exits after 15 idle seconds, and the next query can reopen it. The writer and checkpoint lifecycle stays intact. A regression test held a read snapshot across retirement of another reader, committed a write and reopened the retired slot.

In the baseline engine, `vmmap -summary -resident` reported a 21.9 MiB resident SEA mapping and 77.4 MiB in empty small malloc regions. A candidate sample reported an 80 KiB SEA mapping and 27.2 MiB in empty small malloc regions. Each vmmap reading covers one process at one point in time. The candidate digest below identifies the bootstrap executable only. Its companion modules are required at runtime. The renderer already puts xterm, World and highlight.js common languages outside the initial HTML preloads. A loaded localhost preview served the fixture page and its guest renderer exited after close. An open terminal session intentionally survives hiding the panel.

The candidate passed 358 desktop Vitest tests, 166 Electron Vitest tests, 107 harnessd tests, 38 upstream SQLite tests, 22 tool-free turn tests and the existing targeted Git partial-commit test. The engine also returned its version and extracted text from a synthetic DOCX using its worker subcommand. A separate run persisted the completed fixture turn in the local Brain and observed the Talk preparation request after opening Talk. Actual speech readiness, authenticated model latency, subscription-backed memory extraction, sustained large heaps and signed distribution remain unverified.

Reproduce the study from `desktop/` with the current harness and each matching runtime. Supply the public wire fixture from a checkout of the pinned T3 revision. This optional argument selects the real-engine post-chat workload. Omitting it retains the historical cold/warm scroll benchmark.

```sh
wire="$T3_CHECKOUT/apps/server/src/provider/testFixtures/codexMultiAgentWire.json"
node scripts/desktop-perf.mjs "$BASELINE_APP" "$wire" > before.jsonl
node scripts/desktop-perf.mjs "$CANDIDATE_APP" "$wire" > after.jsonl
```

Baseline T3 SHA-256 was `6f81dedfe5e3709aade5ea537d5f83e178d645951c344074e088c3adab378aee`. Candidate T3 SHA-256 was `01817155135b7abe32a16357ad45cf3e6d8fc9f242f7d16e1cca17ceacf25b36`. The candidate stages 32 ESM files.

An additional three latency-only launches per revision ran serially after the memory runs, in baseline/candidate, candidate/baseline, baseline/candidate order. Each used a fresh profile, the same catalog check and the same fixture, with a one-second pause before chat. The table excludes RSS from these short runs.

| Serial check | Before runs | Median | After runs | Median |
|---|---|---:|---|---:|
| Composer (ms) | 301 / 5396 / 5363 | 5363 | 5376 / 5396 / 5358 | 5376 |
| Engine catalog (ms) | 1370 / 6479 / 6436 | 6436 | 6596 / 6546 / 6526 | 6546 |
| First visible reply (ms) | 508 / 506 / 515 | 508 | 529 / 519 / 510 | 519 |

The serial check recorded a 13 ms higher composer median, a 110 ms higher catalog median and an 11 ms higher first-reply median. The two timing series disagree on the direction of these differences. The no-regression criterion remains open.

## Network service in the main process, December 2, 2026

Chromium ran its network service as a separate `Arca Helper` process that held about 50 MiB resident at idle. Arca's shell only talks to loopback and to the https pages it opens, so `main.ts` now sets `NetworkServiceInProcess2`. Idle RSS fell from 789.6 to 742.8 MiB. After one chat it fell from 907.8 to 855.7 MiB. A single idle-stop run (engine stopped after chat idle) fell from 523.1 to 475.6 MiB. The 450 MiB target is still not met: the engine (~300 MiB resident while running) and the renderer (~160 MiB) are the remaining large parts.

Each figure is the median of nine launches of the same packaged Studio build (three `desktop-perf.mjs` runs with the pinned provider fixture, each cold, idle 60 s, then one fixture chat). The idle-stop figures are one run each. The only difference between the two bundles is the `main.js` line.

| Process (MiB, median) | Before, idle | After, idle | Before, after chat | After, after chat |
|---|---:|---:|---:|---:|
| Arca (main) | 163.2 | 166.1 | 179.2 | 182.0 |
| Arca Helper (GPU + network) | 141.4 | 91.6 | 144.8 | 94.7 |
| Arca Helper (Renderer) | 158.8 | 158.4 | 180.6 | 180.2 |
| t3 (engine) | 300.7 | 299.2 | 318.1 | 318.4 |
| arca-harnessd | 19.8 | 19.9 | 21.2 | 21.2 |
| t3-resource-monitor | 7.0 | 7.0 | 7.1 | 7.1 |
| Local provider peer (node) | 0 | 0 | 56.7 | 56.7 |
| Total | 789.6 | 742.8 | 907.8 | 855.7 |

Running the network service in the shell removes its process boundary, so a network-service crash now takes the shell down with it. A check with the packaged Electron 45.5.0 binary (`net.fetch`, a hidden window and an in-page `fetch` to an https site) returned 200 each time and listed only the Browser, GPU and Tab processes. Idle CPU stayed between 1.9 and 2.7 % of one core in both variants. `--in-process-gpu` was tried once and rejected: its total was the same, because about 35 MiB moved into the main process, and it ties GPU crashes to the shell.
