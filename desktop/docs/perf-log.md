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

## Window first, warm

| Phase | p50 | Runs |
| --- | ---: | --- |
| main | 117 | 125, 129, 116, 117, 106, 103, 117 |
| ready | 149 | 155, 159, 147, 149, 138, 131, 155 |
| window | 214 | 220, 223, 214, 211, 203, 197, 221 |
| paint | 348 | 348, 367, 351, 347, 339, 338, 370 |
| interactive | 293 | 292, 303, 293, 296, 278, 272, 304 |
| sidecar | 218 | 223, 226, 218, 214, 206, 200, 225 |
| daemon | 492 | 496, 495, 492, 484, 477, 471, 495 |

## Window first, cold

| Phase | p50 | Runs |
| --- | ---: | --- |
| main | 1097 | 1097, 1180, 792, 835, 926, 1231, 1228 |
| ready | 1334 | 1334, 1414, 958, 1010, 1114, 1429, 1401 |
| window | 1588 | 1588, 1701, 1204, 1232, 1371, 1704, 1643 |
| paint | 1777 | 1777, 1890, 1381, 1417, 1639, 1909, 1828 |
| interactive | 1703 | 1703, 1835, 1318, 1359, 1578, 1837, 1770 |
| sidecar | 1593 | 1593, 1706, 1209, 1237, 1376, 1709, 1648 |
| daemon | 1872 | 1872, 1998, 1500, 1527, 1665, 1999, 1937 |

## Inline first frame, window first, warm

| Phase | p50 | Runs |
| --- | ---: | --- |
| main | 118 | 120, 118, 119, 117, 121, 116, 109 |
| ready | 149 | 149, 149, 150, 151, 153, 145, 138 |
| window | 213 | 212, 214, 213, 214, 221, 209, 203 |
| paint | 313 | 313, 315, 313, 499, 318, 301, 300 |
| interactive | 294 | 289, 300, 294, 460, 295, 282, 284 |
| sidecar | 216 | 215, 217, 216, 218, 224, 212, 207 |
| daemon | 486 | 487, 486, 486, 488, 494, 483, 480 |

## Inline first frame, window first, cold

| Phase | p50 | Runs |
| --- | ---: | --- |
| main | 810 | 775, 949, 1182, 1022, 668, 803, 810 |
| ready | 976 | 932, 1134, 1494, 1230, 818, 976, 975 |
| window | 1220 | 1136, 1379, 1794, 1904, 1049, 1203, 1220 |
| paint | 1325 | 1240, 1495, 1906, 2097, 1170, 1284, 1325 |
| interactive | 1348 | 1202, 1441, 1863, 2042, 1120, 1312, 1348 |
| sidecar | 1225 | 1140, 1383, 1799, 1914, 1053, 1208, 1225 |
| daemon | 1517 | 1432, 1673, 2094, 2250, 1345, 1499, 1517 |

## Inline first frame, early sidecar and 25 ms probe, warm

| Phase | p50 | Runs |
| --- | ---: | --- |
| main | 120 | 123, 117, 120, 119, 122, 121, 118 |
| ready | 148 | 151, 145, 148, 147, 154, 152, 147 |
| window | 214 | 216, 211, 211, 213, 218, 217, 214 |
| paint | 321 | 329, 324, 320, 321, 323, 318, 319 |
| interactive | 278 | 283, 274, 275, 278, 283, 278, 286 |
| sidecar | 150 | 152, 147, 150, 148, 156, 154, 149 |
| daemon | 232 | 235, 230, 230, 232, 237, 237, 232 |

## Inline first frame, early sidecar and 25 ms probe, cold

| Phase | p50 | Runs |
| --- | ---: | --- |
| main | 886 | 1111, 1091, 962, 804, 886, 763, 835 |
| ready | 1064 | 1303, 1307, 1143, 960, 1052, 941, 1064 |
| window | 1308 | 1554, 1599, 1400, 1165, 1297, 1161, 1308 |
| paint | 1401 | 1626, 1708, 1485, 1273, 1401, 1270, 1401 |
| interactive | 1366 | 1610, 1664, 1479, 1235, 1352, 1221, 1366 |
| sidecar | 1066 | 1305, 1309, 1146, 962, 1055, 943, 1066 |
| daemon | 1345 | 1589, 1638, 1448, 1204, 1332, 1199, 1345 |

## Interpretation

- Removing the daemon wait from window creation reduced all seven warm input
  times. The cold samples overlap and Electron itself started later in this
  group, so the cold comparison alone does not isolate the change.
- The inline shell improved median FCP (348 → 313 ms warm, 1777 → 1325 ms cold).
  Warm input was flat and cold input ranges overlap. The shell is retained for
  the themed first frame, with no isolated input speedup claim.
- Starting the sidecar before constructing the window and polling every 25 ms
  restored earlier daemon availability. Its reported time includes probe
  cadence, so the reduction is not a Rust startup improvement. Both
  input medians meet the target, but the two cold groups overlap and the first
  two runs of the final cold group exceeded 1500 ms.
- The app already packages an ASAR and bundles the main process into one file.
  No renderer split, Tauri import removal, locale stripping, shipped compile
  cache change, or daemon code change was tested. Keeping the daemon alive
  after quit could avoid roughly 82 ms warm and 279 ms cold between sidecar
  launch and detection (differences of phase medians). The GUI no longer waits
  for that phase, so the expected direct input improvement is approximately 0 ms.
- The Harness v3 run API has no Home chat thread or history routes on this
  base. The Electron Chat adapter previously omitted four contract methods.
  It now reports unavailable through the shared Chat failure path. There is
  no connected Home transcript snapshot or queued delivery in this change.
- The light and dark screenshots are CDP captures with the fixture delaying
  daemon readiness by 3 seconds. First-observed screenshots are the earliest
  captured frame in the probe, not a native compositor recording. The
  companion screenshots verify actual Home input insertion before readiness.
  CDP reported zero renderer exceptions in the final 14 timing runs.
