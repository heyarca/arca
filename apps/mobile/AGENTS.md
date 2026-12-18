# Arca mobile

Run commands from `apps/mobile`. See [the mobile guide](README.md) for setup and tests.

- Edit [project.yml](project.yml) for target settings, entitlements, and generated Info.plist properties. Run `xcodegen generate` and commit the resulting project changes. Check the diff for unrelated changes before staging.
- The [TestFlight export settings](ExportOptions-testflight.plist) manage build numbers. Do not bump `CFBundleVersion` by hand. Local verification does not require a TestFlight upload.
- Use [Hashline](Packages/ArcaVoiceKit/Sources/Intelligence/Hashline.swift) for model edits to existing text. Reject the entire edit if a line tag is stale. A whole-document rewrite can overwrite changes made since the model read the text.
- Changes to the [meeting sharing format](Packages/ArcaVoiceKit/Tests/ArcaVoiceKitTests/Fixtures/NotesShare/share-wire.json) affect the [desktop reader](../desktop/crates/arca-harnessd/src/desktop_chat/meetings/share.rs). Check both implementations against the same fixture.
- For UI checks, prefer a booted simulator and synthetic data. Shut down only simulators you started.
