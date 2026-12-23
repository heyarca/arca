# Cloud memory

The Mac owns the ledger. A signed-in account can opt into an encrypted server copy of people, promises, encounters and claims. The upload schema accepts short fields, including quotes up to 200 characters and claims up to 500. It rejects unknown fields and has no recording, transcript or email body field. The writer must exclude device-only sources. The server stores a wake time but sends no notifications.

Apply `drizzle/0015_cloud_memory.sql` manually after approval. Legacy exports require the existing People and commitment schemas, including organization sharing columns. Set `ARCA_MEMORY_KEY` to 32 random bytes in standard padded base64, separate from the session secret. Each account epoch gets a new data key wrapped with AES-256-GCM. The server can decrypt the copy. Versioned seals authenticate the account and epoch, plus the kind and ID for records or the answer ID for replies. Use opaque IDs. Owner, writer, epoch, kind, IDs, revisions, counters, timestamps and read counts remain visible in storage. Existing legacy data keeps its original storage format.

## API

All routes under `/api/memory` require a user account and return `Cache-Control: no-store`.

- `GET /` returns status, writer relationship, epoch, live count and last update. `PUT /` enables sync for a verified device. Repeating it keeps the epoch. Another device must send `{"takeover":true}` to replace the writer, key, records and pending answers.
- `POST /sync` takes an epoch, up to 200 records and up to 200 acknowledged answer IDs in `acked` (1 MiB total). It returns stored and stale counts, the counter and pending answers. Only newer revisions replace a record. A tombstone keeps the revision and drops the body and wake time. Conflicts report `off`, `otherMac` or `epoch`.
- `GET /records?epoch=…&after=0&limit=100` returns changes including deletions. Pass the returned `change` as the next cursor. Discard the local copy on epoch mismatch or shutdown. Times accept ISO timestamps with an offset or Unix milliseconds. Wake times return in UTC.
- `POST /answers` queues a phone-generated ID, promise ID and action (`done`, `drop` or `snooze` with `until`) for a live promise. Retries with the same ID and payload reuse the pending answer until acknowledged.
- `GET /export` downloads JSON or Markdown with `?format=md`. It includes records, pending answers and legacy personal memory, even when sync is off. Exports count all returned rows. `GET /reads` lists the past 90 days of reads. Records, exports and sync replies each log time, reader type, purpose and count in the same transaction. Each log write prunes older entries for that account.
- `DELETE /` requires `{"confirm":"delete"}`. It removes keys, records, pending answers, read history and legacy entries, pages, views, people, identities, encounters, links, consolidation logs and personal commitments with their nodes and feedback. Legacy rows include currently linked device owners. Organization commitments keep their content and lose the personal contact link. Another author's feedback keeps its text. Backups retain copies, including wrapped keys, until they expire.

Invite-only email owners, unlinked devices, account profiles, Connect pairings, standalone feedback, organization meetings and Slack, Max projects and events, Now cards and separate file stores are outside this operation. A later export starts a fresh read history even while sync is off.
