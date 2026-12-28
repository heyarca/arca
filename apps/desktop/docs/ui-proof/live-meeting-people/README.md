# People in a running recording

Notetaker → Recording now, rendered in Chromium from `e2e/live-meeting-people.tsx` with a synthetic event, guests and transcript. No daemon, account, calendar or microphone was used.

| Capture | What it shows |
| --- | --- |
| [people-light-en](people-light-en.png), [people-dark-ko](people-dark-ko.png) | The calendar event's title and the people invited to it. A guest the calendar knows only by address is outlined with a dashed line and can be given a name. |
| [naming-light-en](naming-light-en.png) | Naming that address. The field also offers names Memory already has. |
| [access-light-ko](access-light-ko.png) | No calendar is connected and access was never asked for, so the screen offers it. |
| [narrow-light-ko](narrow-light-ko.png) | The same recording in a 560-pixel-wide window. |

To rebuild, work in `apps/desktop/apps/desktop` with Google Chrome installed. Playwright is not a dependency of this workspace, so name the folder of a `playwright-core` you have.

1. Leave `pnpm exec vite --config e2e/memory-write.vite.config.ts` running in one terminal.
2. In another, run `node e2e/live-meeting-people-shots.mjs <out> <path to playwright-core>`.
