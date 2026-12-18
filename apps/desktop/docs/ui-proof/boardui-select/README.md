# BoardUI Select replaces the native selects

Before and after, rendered in Chromium at 2x (1280×820) from `e2e/select-proof.tsx` with synthetic data. No daemon, account or calendar was used.

- `before/` is `origin/main` at `05850fe6`; `after/` is this branch with that commit merged. The same fixture, scenes, viewport, theme and language make each pair.
- Each scene is shot `closed`, then `pressed`: the shot script clicks the scene's select. Headless Chromium does not paint a native select's menu into a screenshot, so a `before/*-pressed-*` image shows the native control focused and closed. The `after/*-pressed-*` image shows the BoardUI menu open.

| Scene | Select pressed |
| --- | --- |
| `appearance` | Settings → Appearance & language: Appearance |
| `recording` | Settings → Recording & notes: Meeting notes model |
| `calendar` | The calendar event form: Calendar |
| `todo` | The to-do quick add: Due date |

Files are named `<scene>-<closed|pressed>-<light|dark>-<en|ko>.png`.

To rebuild from `desktop/apps/desktop`: `vite --config e2e/memory-write.vite.config.ts`, then `node e2e/select-proof-shots.mjs <out>`.
