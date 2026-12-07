# Swift macOS UI parity

The source of truth is the Swift macOS implementation, not the iPhone tab bar or a newly designed desktop shell. Source revision: `b1e13eaa`.

## References

- `apps/arca/ArcaVoice/Features/Home/CompanionHomeView.swift`: navigation, sidebar controls, welcome and layout breakpoints.
- `Features/Chat/ChatSidebarView.swift`, `MacChatPane.swift`: conversation list, welcome, detail and composer.
- `Features/Sessions/CompanionLibraryView.swift`: Library list/detail.
- `Features/Profile/MacProfileView.swift`, `DesignSystem/MacSettingsComponents.swift`: Profile board and Settings pages.
- `Features/Tasks/MacActionsPane.swift`: Needs you / Running / Done triage.
- `DesignSystem/ArcaTheme.swift` and `ArcaPet.swift`: colors, typography, geometry and mascot artwork/eyes.

## Acceptance

Compare native Swift and packaged Tauri renders using the same viewport, language, appearance and synthetic state. Passing a build or unit tests is not visual acceptance. Do not describe a reduced set of cards or controls as full parity.

## Integration boundaries

Keep current native account fences, recording controls, read-only relay data and Harness actions. Unported Swift capabilities must not be represented by invented personal data, fake success or unguarded mutations. `#ui-fixture` exists only in the compiled e2e entry; it is not a production fallback.

## Known unfinished surfaces

- General Chat history/storage/send and projects.
- Browser and the Needs-you inbox outside Harness runs.
- Day tracking, Memory persistence/weave, and Condition relay/measurement backends. Their screen structures now exist, with explicitly unavailable production data.
- Cloud profile editing, Connect, people, connectors, skills and coats.
- The historical Tauri port did not support local library import, audio playback or editable meeting details. The private Electron app now imports WAVs, plays local recordings, seeks from the transcript, copies notes and copies or exports transcript text, and supports local speaker edits and meeting actions. The read-only relay detail does not acquire local audio playback. Speaker corrections and meeting chat do not sync to other devices. Re-summarizing an existing local note preserves its commitment receipts; it does not rewrite linked Swift notes.

These are explicit parity gaps, not completed features. The current branch ports the supported surfaces first and retains unavailable controls where required by the Swift layout.

## Window and rendering

Match the native Mac default 1440 × 900 and minimum 900 × 648, a 232px rail (76px below 1053px), and the 300px chat/history column. The native titlebar overlays the content; only the main window is allowed to start dragging. Pet and navigation artwork are copied unchanged from the Swift assets. The recording capsule retains Swift's source colors; their small-text contrast is an inherited accessibility issue, not claimed fixed here.
