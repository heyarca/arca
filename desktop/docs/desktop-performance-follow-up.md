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
