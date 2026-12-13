# Move a local Swift Mac archive without changing either account

## Export from Swift Mac

1. Finish any recording and wait for any meeting share or GitHub setup to finish. Use the account already open in this copy of Arca. If you changed accounts, relaunch before continuing.
2. Choose **File > Pause GitHub Relay**. This stops new relay requests for the open account on this Mac. Requests already in progress can finish. The pause persists across launches. It does not stop your other devices or change their repositories.
3. Choose **File > Export Local Archive**. Pick a new folder in a private location that is not synced by a separate app. The export waits for in-flight relay requests and leaves the source untouched. Keep Arca open until it reports completion. A large library can take time.
4. Verify the results with a local archive reader before changing apps. The archive reports any unavailable audio or attachments. Keep the original account and the verified archive. File permissions protect the archive from other local users by default, but the archive is not encrypted.

The export contains the active account's eleven SwiftData collections, including orphaned records. The manifest provides readable meeting transcripts and notes, task steps, chat conversations, memory facts, and proposals. The typed records preserve logical fields and relationships. The archive also contains referenced local audio, chat images, readable attachments inside the configured document vault, and chat project state. It does not copy the raw database, settings, credentials, sync consent, diagnostics, unreferenced files, or unrelated app sidecars. Historical status and receipts are retained as records. User-authored content is not redacted.

## Restore a new offline copy

In Swift Mac, choose **File > Restore Archive to Offline Copy**. Select a Swift Mac v1 archive and choose a new folder outside Arca's account storage. Restore validates all listed files and creates a detached SwiftData store with CloudKit disabled, an audio directory, local attachment copies, and a project sidecar when present. This does not register, switch, or sign in an account. It does not open any media, start a background service, authorize uploads, or replay proposals or tasks. The offline folder is for recovery and inspection, not a folder to copy over a live Arca database.

The reader limits a manifest or projects file to 64 MiB, records to 128 MiB, a single asset to 4 GiB, and listed files to 32 GiB in total. The manifest may list up to 50,000 entries and 50,000 files. SwiftData chat images use a 128 MiB limit when materialized. An oversized archive fails without truncating any collection or replacing any data.

An attachment that restores gets a path inside the new offline copy. An unavailable attachment has no local path in that copy; the original path and reason are still available in the archive. Unavailable audio keeps its original relative path and its disposition in the archive. No existing folder is replaced. If validation fails, the source and all existing folders stay in place.

## Roll back

Reopen the original Swift Mac account. Exports and offline restores do not change its credentials, data location, or sync configuration. To end the pause, choose **File > Resume GitHub Relay** and confirm. Resume applies only to the current Swift Mac account on that Mac. Nothing you inspected or restored offline is sent back to the original account. Keep the archive and offline copy until you no longer need them.

## Synthetic verification

From `apps/arca/Packages/ArcaVoiceKit`, the focused tests use in-memory source containers, synthetic files, and new offline restore directories:

```sh
swift test --skip-update --disable-automatic-resolution -j 2 --filter MacHandoffArchiveTests
```

To produce a fixture for a separate archive reader, pass an absolute path to a **new** output directory under a writable scratch parent. This input is read only by the synthetic test:

```sh
ARCA_TEST_HANDOFF_OUTPUT=/path/to/scratch/swift-handoff-fixture \
  swift test --skip-update --disable-automatic-resolution -j 2 \
  --filter MacHandoffArchiveTests/emitDeterministicSyntheticFixtureWhenRequested
```

No live account, permissions, recording, or network access is part of the test. A UI or packaged-app check is separate from these tests.
