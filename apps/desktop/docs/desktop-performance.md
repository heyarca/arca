# Packaged desktop performance on Mac Studio

Mac Studio M4 Max, macOS 26.3, arm64 Electron 45.5.0. Baseline renderer c5bef446 and updated renderer used the same release daemon and pinned T3 engine. Both bundles included the native terminal module, Talk helpers and Whisper executable. The benchmark made no provider calls requiring login. The GUI belonged to the Studio test user. The fixture used a temporary home for each pair. The helper folder was made traversable by this second local account in both measurement bundles. Run it inside a macOS GUI session with Node 26 or later.

```sh
node scripts/desktop-perf.mjs /path/to/Arca.app > results.jsonl
```

Each pair starts a new Electron process and private home. Cold uses a fresh app profile and warm reopens the same profile. The OS file cache stays intact on the shared host. Interactive is the first visible React chat composer that accepts focus, sampled on an animation frame. (The app has opened on the Notetaker since; the script now times the first control there, so new runs are not comparable to the composer rows below.) Engine readiness is a successful provider-catalog round trip through the daemon to T3. The 60-second samples use an untouched, visible, signed-out Home after setup dismissal and a settling period. CPU is cumulative CPU seconds divided by wall seconds, where 100% is one core. RSS is the sum of process RSS at the end of the interval and can double-count shared pages. Two-second sampling can miss very short-lived children.

| Metric | Before, runs 1 / 2 / 3 | Median | After, runs 1 / 2 / 3 | Median |
|---|---|---:|---|---:|
| Cold composer (ms) | 273 / 396 / 303 | 303 | 2762 / 261 / 330 | 330 |
| Cold engine (ms) | 1403 / 3086 / 1644 | 1644 | 3888 / 1328 / 1508 | 1508 |
| Warm composer (ms) | 292 / 264 / 295 | 292 | 296 / 305 / 295 | 296 |
| Warm engine (ms) | 1004 / 1041 / 1062 | 1041 | 1034 / 1039 / 1097 | 1039 |
| Idle CPU (% of one core) | 8.68 / 5.41 / 7.18 | 7.18 | 1.32 / 1.02 / 1.02 | 1.02 |
| Idle total RSS (MiB) | 869.5 / 867.4 / 874.1 | 869.5 | 923.2 / 925.5 / 925.6 | 925.5 |
| Scroll renderer task time (ms) | 285.5 / 301.5 / 436.2 | 301.5 | 508.1 / 313.3 / 445.7 | 445.7 |
| Scroll script time (ms) | 14.2 / 15.1 / 9.2 | 14.2 | 11.6 / 9.9 / 9.8 | 9.9 |
| Scroll layout time (ms) | 0.0 / 0.0 / 0.0 | 0.0 | 0.0 / 0.0 / 0.0 | 0.0 |
| Stream renderer task time (ms) | 1123.8 / 1265.5 / 1250.1 | 1250.1 | 542.5 / 662.8 / 670.8 | 662.8 |
| Stream script time (ms) | 690.1 / 759.1 / 787.2 | 759.1 | 93.9 / 104.6 / 116.5 | 104.6 |
| Stream layout time (ms) | 287.5 / 344.8 / 324.1 | 324.1 | 308.2 / 344.1 / 349.9 | 344.1 |
| Renderer RSS after stream (MiB) | 659.0 / 670.0 / 643.6 | 659.0 | 426.0 / 415.9 / 428.6 | 426.0 |

The cold-composer median met 1.5 s, with one 2.762 s launch above target. The 1% idle CPU and 450 MB idle RSS targets were missed. T3 alone used 466.5 MiB after the change. Its median RSS increased by 61.5 MiB even with identical daemon and engine executables. The cause of that difference is unverified. Scroll task time also increased; the three measurements overlap and do not establish a scroll improvement. The streaming reduction was concentrated in script time.

## Idle process breakdown

Median across three 60-second samples. Chromium gives the GPU and utility processes the same executable name on macOS. The two helper rows are ordered by RSS within each individual sample.

| Process | Before CPU (%) | After CPU (%) | Before RSS (MiB) | After RSS (MiB) |
|---|---:|---:|---:|---:|
| Arca | 0.30 | 0.22 | 162.4 | 161.2 |
| Arca Helper 1 | 3.83 | 0.02 | 78.7 | 79.3 |
| Arca Helper 2 | 0.08 | 0.03 | 49.4 | 49.3 |
| Arca Helper (Renderer) | 2.23 | 0.08 | 149.2 | 144.8 |
| arca-harnessd | 0.05 | 0.02 | 16.7 | 16.4 |
| t3 | 0.68 | 0.68 | 405.0 | 466.5 |
| t3-resource-monitor | 0.00 | 0.00 | 7.0 | 7.0 |

## Workload and limits

The long conversation uses 300 alternating Markdown messages through the packaged renderer's fetch adapter, then scrolls from top to bottom over 121 animation frames and delivers 48 synthetic SSE updates at 20 ms intervals. The script checks that all 300 rows appear and the final stored reply includes token 48 with 302 rows. It reports Chromium performance counters around each workload. Task time includes rendering and JS and differs from elapsed time. The daemon and engine stay running. The fixture measures rendering, not provider throughput, persistence or authentication.

The initial renderer entry shrank from 649.27 kB to 352.72 kB (minified, decimal). The terminal chunk is 292.89 kB and loads on demand. Production archives exclude main/preload source maps. Contact with the OS, file caches and load from other sessions varied between launches. This is three paired cold/warm launches per build, baseline first. No OS-cache purge, reboot, or signed distribution build was measured.
