# Auto Yes and Gmail settings

These are the shared renderer's actual Settings components in Chromium, with a synthetic account, mailbox, device and approval store. The fixture selects available actions, reviews them, confirms, pauses, and previews Gmail without reading mail. No provider was contacted. See [the guide](../../auto-yes.md) for the deployment sequence.

| Screen | Light | Dark |
| --- | --- | --- |
| Choose actions | [English](select-en.png) | [Korean](select-ko.png) |
| Review | [English](review-en.png) | [Korean](review-ko.png) |
| Pause | [English](paused-en.png) | [Korean](paused-ko.png) |
| Choose messages | [English](gmail-en.png) | [Korean](gmail-ko.png) |

From `desktop/apps/desktop`, with Playwright and Chromium available, run `pnpm exec vite --config e2e/memory-write.vite.config.ts --port 1439` and then `node e2e/auto-yes-shots.mjs <out>` in a separate terminal.
