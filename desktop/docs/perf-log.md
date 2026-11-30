# Electron startup

Mac Studio console user `x`, Electron 45.5.0, Node 26.5.0, arm64 unpacked
package. Each group uses one unmeasured seeding launch and seven measured
launches. Cold drops the system file cache with `sudo -n purge` and clears
the benchmark profile's compile cache. The real Rust daemon uses an isolated
database and a local T3 WebSocket handshake fixture. No live account is used.

Run from `desktop`:

```sh
node scripts/electron-startup-bench.mjs --app apps/electron/release/mac-arm64/Arca.app --mode warm --out warm.json
node scripts/electron-startup-bench.mjs --app apps/electron/release/mac-arm64/Arca.app --mode cold --out cold.json
```

Paint is Chromium FCP. Input is the reference CDP hit test and can be
observed before FCP. Daemon ready is Electron's TCP probe, not the precise
kernel listen time. All timestamps are elapsed from process spawn, in ms.

## Baseline warm

| Phase | p50 | Runs |
| --- | ---: | --- |
| main | 124 | 124, 127, 120, 122, 128, 144, 112 |
| ready | 155 | 155, 156, 149, 150, 160, 173, 145 |
| window | 497 | 497, 500, 492, 492, 501, 503, 488 |
| paint | 646 | 646, 644, 653, 637, 662, 660, 632 |
| interactive | 588 | 580, 591, 588, 574, 598, 592, 571 |
| sidecar | 157 | 157, 157, 150, 152, 162, 174, 146 |
| daemon | 415 | 415, 418, 411, 410, 420, 433, 405 |

## Baseline cold

| Phase | p50 | Runs |
| --- | ---: | --- |
| main | 805 | 834, 664, 697, 857, 399, 805, 843 |
| ready | 998 | 1000, 832, 906, 1016, 531, 998, 1163 |
| window | 1485 | 1486, 1321, 1426, 1485, 859, 1513, 1725 |
| paint | 1622 | 1622, 1474, 1579, 1642, 1007, 1642, 1933 |
| interactive | 1558 | 1558, 1395, 1506, 1578, 942, 1586, 1870 |
| sidecar | 1002 | 1002, 834, 908, 1018, 533, 1009, 1166 |
| daemon | 1265 | 1265, 1094, 1171, 1279, 794, 1293, 1432 |
