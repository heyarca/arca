# Swift to Electron parity: renderer checks

These are screenshots of the built Arca renderer running inside Electron on macOS. A separate Electron window used synthetic loopback fixture responses. No installed Arca session, real account, screen capture, microphone, calendar or model provider was used. These images show the layout and interactions, not the OS permission flow or distribution signing.

From `desktop/`, `pnpm --filter @arca/electron build:renderer` and `pnpm --filter @arca/electron build:main` build the source under review. The React and Electron suites contain isolated fixtures for the underlying actions.

| Capture | What it shows |
| --- | --- |
| [283-recording-retention-preview](283-recording-retention-preview.jpg) | Storage. Recording audio and eligible cleanup are separate from the engine storage rules. |
| [285-saved-note](285-saved-note.jpg) | My Notes. The saved reply retains its Markdown content. |
| [286-287-288-local-recording](286-287-288-local-recording.jpg) | Library. An active microphone-only capture with local captions and separate rough notes. |
| [289-reviewed-note-correction](289-reviewed-note-correction.jpg) | Library. A proposed change remains unapplied until the user selects Apply. |
| [290-correct-participant](290-correct-participant.jpg) | Library. The local participant correction form. |
| [292-reopen-completed-todo](292-reopen-completed-todo.jpg) | Actions. A completed manually entered to-do can be reopened. |
| [293-correct-promise-date](293-correct-promise-date.jpg) | Library. The current due date can be corrected or cleared. |
| [295-opt-in-screen-shortcut](295-opt-in-screen-shortcut.jpg) | Settings. Screen-to-chat is off until the user enables it. |
| [294-review-calendar-event](294-review-calendar-event.jpg) | Calendar. A meeting follow-up with its destination, date, times and time zone shown before confirmation. |
