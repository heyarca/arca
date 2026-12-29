# Auto Yes and meeting handoff

The private Electron daemon keeps recurring approvals off until the person reviews them. A connector, subscription, saved key or macOS grant is not an Auto Yes approval. Existing controls for ordinary meeting notes and meeting sharing are separate.

## Use Auto Yes

In **Settings > Auto Yes**, choose a Gmail filter, then select individual actions or **Select all available**. Review the active account, data, destination, provider and billing route. Only **Enable Auto Yes** persists those choices. New devices and newly available providers are never added to the reviewed selection automatically. A filter change clears the pending mail choices. Settings offers only a matching analysis route for the chosen filter.

**Pause Auto Yes** blocks new automatic dispatches. It cannot retract a request or a copy already delivered. Review the destinations again to resume. A new approval starts a new period, not a backfill. **Revoke all** clears recurring approvals, not stored mail, meeting data, phone copies or explicit one-time requests. Review recent outcomes here. The local history is bounded to the last 50 events, with destination labels, time, approval identity and results, not message or recording content.

| Action | One time | Recurring approval |
| --- | --- | --- |
| Gmail import | Settings > Memory > Gmail. Connect the account if needed, preview, select and import. | Read new messages matching the chosen Gmail mailbox and Inbox or All Mail filter. |
| Gmail analysis | Select imported excerpts and allow the displayed model once. | Applies to newly auto-imported messages, only while both grants match. Each call is text-only and can use subscription quota or incur charges. |
| Transcription | In **Settings > Recording & notes**, select local transcription or allow ElevenLabs once, then start the recording or import a WAV there. A private stop or local choice overrides automation. | Applies to new recordings/imports admitted under this exact key and profile. No key or no permission means transcription on this Mac. A failed chunk can fall back locally. Live captions stay local. |
| Audio transfer | On a finished recording, choose an enrolled iPhone, the audio, then allow once. | A separate copy of audio from newly admitted recordings. |
| Draft transfer | On a finished recording, choose an enrolled iPhone, the draft, then allow once. | A separate copy of typed notes for newly admitted recordings. This never implies permission to include them in an AI prompt. |

Use the per-recording **Exclude this recording from Auto Yes** control to stop future Scribe and private-copy requests for that recording. Neither Auto Yes nor that control changes the ordinary meeting-library sync, the notes provider, the automatic-notes switch or a calendar event. Automatic mail sending, sharing, calendar writes, deletion propagation and agent tool approval are not options.

On supported Macs with Whisper already installed, local recordings use Whisper while the 486 MB Nano model downloads in the background. Later recordings can use Nano once it is installed. After a failed background download, a new recording can retry after one hour. Restarting the daemon resets that timer. Opening live captions uses an installed model. The explicit caption download installs the model offered for that recording.

## Deployment order and compatibility

1. Deploy the web connector handler before rolling out Gmail. The Mac requires verification of the expected organization and user scope, not just the mailbox. The server must support `GMAIL_GET_PROFILE` and `GMAIL_FETCH_EMAILS` on the signed-in account. A send-only grant may need relinking. If multiple active Gmail links are ambiguous, resolve them before importing. A preview is limited to eight messages from two days and expires after five minutes. Background runs check every five minutes with bounded pagination. Missing verified receipt time blocks cursor advancement instead of trusting a sender-supplied date. Remove imported Gmail data locally without modifying Gmail; revoke recurring approval separately.
2. Deploy the account relay Worker with `meetingPrivate` routing. Upgrade the iPhone and Mac together. The app uses the authenticated meeting library over Wi-Fi. An old phone must update before meeting replication with this Mac. The absence of a protocol marker is not proof of ownership. Only the original device may initiate an external send. Ambiguous legacy records defer. An already offline copy running old software cannot be controlled remotely. Reconcile sent history before any retry. An uncertain delivery never counts as a safe resend.
3. Pair explicitly in **Auto Yes > Paired iPhones** and enter the short-lived code in iPhone Settings. Check the device name and identifier. Pairing alone grants no transfer. Private copies are **Mac to iPhone**, independent of ordinary sync and of one another. They are separate, non-overwriting snapshots, not bidirectional editing of audio or private drafts. Removing a device stops future transfers, not access to previous copies. Per-device receipts prevent duplicate transfers. Pairing lasts five minutes until used. A one-time authorization lasts up to one hour. Maximums: eight paired phones, 32 pending one-time authorizations, 96 KiB chunks, 256 MiB and 24 files for audio, 512 KiB of draft text.
4. Run the [signed Mac qualification procedure](macos-release-qualification.md) against the exact release artifacts. Exercise first use, denial, revocation, crash recovery, background retry, update and rollback. Rehearse with a disposable mailbox, phone, organization change, provider and calendar only after operator approval. Revalidate the live connector response fields before shipping automation.

## Cutover decision

Keep the Swift Mac app available until qualification passes. This PR does not switch the release channel, deploy services, remove a Swift target, turn off any user's original writer or move an existing SwiftData database. Library sync is not a complete backup. Before migrating existing installations, inventory the account's local-only data, including audio, unsynced drafts, pending processing, tasks, chat and memory, and verify a reversible transfer against a disposable account. Do not infer equivalence from record counts or copy credentials. If distinct desktop writers would operate on the same data, verify exclusive handoff before enabling the new writer. The [historical data ownership requirements](../../../docs/rust-rewrite/porting-plan.md#22-data-ownership) describe that separate prerequisite. Record explicit deferrals and keep a working rollback route.

## Replication Appendix

### Access and snapshot

Repository source, macOS, pinned desktop toolchain. The controls and values above refer to this branch's source, not live provider behavior.

### Signal definitions

Use production admission, delivery and storage limits, not settings placeholders. **Outcome sensitivity:** a connected account without a matching approval does not count as enabled. A local fixture does not establish signed-app or physical-device readiness.

### Verbatim commands

From `apps/desktop/`:

```sh
rg -n 'HISTORY|fn replace|fn grant|fn apply' crates/arca-harnessd/src/desktop_chat/meetings/auto_yes.rs
rg -n 'LIMIT|LOOKBACK_MS|PREVIEW_MS|INTERVAL|PAGES_PER_RUN' crates/arca-harnessd/src/desktop_chat/meetings/gmail.rs
rg -n 'const |Admission|fn permit' crates/arca-harnessd/src/desktop_chat/meetings/device.rs
rg -n 'MAX_BYTES' crates/arca-harnessd/src/desktop_chat/meetings/draft.rs
```

### Derivation

Read the constants at the dispatch boundary. Divide byte limits by 1,024 for KiB or 1,048,576 for MiB; duration constants in seconds divide by 60 for minutes. Follow the approved grant from selection to the per-dispatch check.

### Rebuild

Run `cargo test --locked -p arca-harnessd --lib desktop_chat::meetings::`, `pnpm --filter @arca/desktop exec vitest run src/test/auto-yes.test.tsx src/test/gmail-memory.test.tsx` and `(cd relay && npm ci && npm test)`. See the [synthetic walkthrough](ui-proof/auto-yes/README.md).

### Drift and limits

An older server does not verify the new profile header. Older phone and Mac builds do not implement all transfer rules. The automated evidence covers synthetic inputs, not a production rollout.
