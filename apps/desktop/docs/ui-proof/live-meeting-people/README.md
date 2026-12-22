# People in a running recording

Library → Recording now, rendered in Chromium from `e2e/live-meeting-people.tsx` with a synthetic event, guests and transcript. No daemon, account, calendar or microphone was used.

| Capture | What it shows |
| --- | --- |
| [people-light-en](people-light-en.png), [people-dark-ko](people-dark-ko.png) | The calendar event's title and the people invited to it. A guest the calendar knows only by address is outlined with a dashed line and can be given a name. |
| [naming-light-en](naming-light-en.png) | Naming that address. The field also offers names Memory already has. |
| [access-light-ko](access-light-ko.png) | No calendar is connected and access was never asked for, so the screen offers it. |
| [narrow-light-ko](narrow-light-ko.png) | The same recording in a 560-pixel-wide window. |

To rebuild from `desktop/apps/desktop`: `vite --config e2e/memory-write.vite.config.ts`, then `node e2e/live-meeting-people-shots.mjs <out>`.
