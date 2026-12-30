# Arca phone link

One outbound TLS WebSocket per signed-in Mac connects to a single workers.dev host. The Worker asks the existing Arca identity endpoint to verify the install credential on every device connection and device HTTP operation. Only the returned user ID selects the account Durable Object. Phones discover online hosts inside that object. A host routes list, open, send, answer and thumbnail requests, and chat, meeting and note library sync, to its account’s desktop-chat router. The phone uses the existing chat drawer. Chat contents pass through Cloudflare in transit. Only registrations and short-lived notification jobs are persisted. Notifications contain a fixed title and routing identifiers.

The disposable deployment is `arca-phone-link-test` on `arca-phone-link-test.arca-labs.workers.dev`. No per-host DNS records, tunnels, database subscription or Clerk tenant. WebSockets use hibernation. Macs revalidate sign-in on the open socket every 270 seconds. The relay accepts a renewal only for the same authenticated account and device before the five-minute authentication deadline. If renewal fails, the Mac closes and backs off before reconnecting. Local sign-out or expiry of the 45-second desktop lease also closes the socket. Phone sockets retain their five-minute authentication limit. An authenticated DELETE to `/revoke?device=<device-id>` immediately rejects the target in the current account, closes its connections and removes its push registration. A revoked installation must use a fresh Arca device credential to rejoin.

Each snapshot message with attachments includes `attachmentCounts`, for example `{"images":2,"files":1}`. With `details: true`, `text` holds the original markdown and `attachments` holds the attachment list. The phone can render the counts in its language, for example `📎 이미지 2장 · 파일 1개`. Without `details`, the final line of `text` still contains the English summary for older clients.

## Internal test

1. Launch the phone-link build of Arca on the Mac. Finish Arca's Google sign-in in the browser with the same account as on the iPhone. The packaged engine uses the user's existing subscription. Send a short synthetic chat on the Mac so there is a thread to open.
2. Install the internal TestFlight build on iPhone, sign in, allow notifications and open the chat drawer. Select **Chats on my Mac**. Turn off Wi-Fi and lock the phone.
3. On the Mac run `apps/desktop/relay/test-finished` from the checkout. The command uses an owner-only Unix socket and the first thread in the desktop list. HTTP 404 means the profile has no thread. HTTP 202 only means the daemon accepted a test event.
4. Check for the generic notification and tap it. Verify the matching thread opens. The existing engine automatically declines live approval requests. This build sends a notice for that event and has no interactive approval control.

The sender requires Cloudflare Worker secrets `APNS_TEAM_ID`, `APNS_KEY_ID`, `APNS_PRIVATE_KEY`. Use `npx wrangler secret put` in this directory, passing the key on stdin from its protected .p8 file. TestFlight uses the production APNs endpoint. The signed archive can carry development entitlements until Xcode re-signs for distribution. The account object queues delivery with a bounded retry window and drops obsolete tokens after an applicable HTTP 410. For a live Apple receipt, start `npx wrangler tail arca-phone-link-test --format json | jq -rc '(.logs // [])[] | .message | select(.[0] == "APNs HTTP 200")'` before triggering. This filter prints only Apple’s success status and apns-id. Never log the push URL or device token.

## Answering a Mac question from iPhone

The Mac keeps live `user_input` requests pending. Its authenticated thread detail includes `pendingQuestions` with each request ID, question IDs and options. The desktop submits `{ "answers": { "question-id": "option value or custom text" } }` to `POST /v3/chat/threads/{id}/questions/{request}`. A multi-select answer is an array of option values.

Clients opt in with `details: true` on list, open and send. The list includes optional project IDs and titles. The snapshot includes message attachments, run state and pending questions. A live open or send can receive a `questions` frame on its original request ID. Submit `{type:"answer", request, thread, question, answers}` with a fresh request ID. The desktop validates the live user-input request and replies with `answered` or `error`. A disconnect resumes with a read. It never replays an answer or a message. Push carries only the existing fixed title and routing IDs.

A visible image can be fetched with `{type:"thumbnail", request, thread, file}`. The host verifies membership using the desktop attachment route, scales the image to at most 256 pixels per side, and returns a base64 JPEG. The entire thumbnail frame is capped at 64 KiB at both the host and Worker. Fetches and answers use the existing socket and do not replace the open thread subscription. Older clients keep the text-only attachment summary.

## Notes

The phone's notes and the Mac's Memory → Write notes are one library. The phone keeps its own copy, so writing works offline or while the Mac sleeps, and trades it with the Mac over the existing socket: `{type:"librarySync", request, collection:"notes", body}`, answered by `libraryResult`. The host forwards `body` to `POST /v3/notes/sync` (desktop_chat/notes.rs). Unlike meetings, notes sync on any network, since they are small text.

- `{op:"list", after?}` returns `{rows:[{id, hash, updatedAt, size, title, kind, tags}], next}`, 200 rows per page in id order. `hash` is the SHA-256 of the markdown. `kind` and `tags` are what Arca's sorter found.
- `{op:"get", id}` returns the row plus `markdown`, or `{missing:true}`. A note over 96 KiB (pasted images) returns `tooLarge:true` without the text and stays Mac-only.
- `{op:"put", id, markdown, base, updatedAt}` saves the whole text. `base` is the hash of the Mac text the phone last saw (null for a new note). If the Mac's text changed since, the reply is `{conflict:true, note}` and nothing is written. Otherwise `{saved: row}`; the note is settled, so it is indexed for search and queued for sorting like one typed on the Mac. Blank text deletes.
- `{op:"delete", id, base}` deletes only if the Mac still has the text the phone saw; otherwise `{conflict:true, note}`.

On a conflict the phone keeps both texts: the later edit by `updatedAt` keeps the note and the other becomes a separate note marked "(충돌 사본)". A note open in the phone editor is never rewritten while it is open. The Worker forwards `notes` like `chats` and `meetings`; deploy it with the updated Mac daemon before shipping the phone build.

## Reproduce and move

Run `npm ci && npm test` here. From `desktop` run `cargo test --locked -p arca-relay-link -p arca-harnessd`. The relay suite builds a debug `arca-harnessd` with loopback transport enabled for this test. It launches workerd, a temporary desktop profile, a deterministic T3 engine, a synthetic phone, and an APNs receiver. It checks reconnection both before and after a run finishes, one push job per visible turn, hidden memory threads, revocation and relay request counts. Release builds require WSS. A first Cargo build also needs time to compile dependencies.

The phone receives project thread titles and conversation text, including speech submitted as ordinary project work. Private Talk sessions stay on the Mac and do not enqueue a push. Workspace paths, work-log output, changed files and reaction gestures stay on the Mac. Arca's reaction glyph under a message is derived on the phone from the message text with the desktop's rules, so nothing extra is sent. Audio playback and Talk controls remain on the desktop. A reopened thread gets a snapshot immediately and a final snapshot if a run is in progress. Clients can reopen the selected thread after a transport loss.

For a separate Cloudflare account, select its Wrangler OAuth profile/account ID, assign a new test or production Worker name, configure the Arca identity origin and APNs topic, deploy the SQLite object migrations and set the three APNs secrets. Point the Mac's `ARCA_PHONE_RELAY_WSS` and the iOS build setting `ARCA_PHONE_RELAY_URL` at the new hostname. The existing Arca sign-in and Apple bundle identifier stay the same. Reconnect clients and re-register tokens with the new service. Copy any revocation policy before enabling access in the new account. The disposable Worker can be removed from Workers & Pages by its exact name. Durable Object storage is deployment-specific.

## Free-tier request estimate

A continuously connected, idle Mac uses about 17 Durable Object request equivalents per day, including one initial upgrade and about 320 renewal messages at 20:1. The previous 285-second connection plus 3-second retry interval used about 300 upgrades a day per Mac. A successful renewal runs an identity lookup from the account object without another Worker or Account HTTP request.

Phone discovery, phone upgrades and push jobs add traffic separately. For example, 30 turns in two phone sessions, four discovery polls, one identity lookup, one push registration, and one push delivery per turn give about 133 Durable Object request equivalents per active Mac per day if notification alarms never coalesce. This includes four phone upgrades, one Install claim, and up to two Account alarms and one Install send per notification. That scenario assumes 60 incoming assistant revisions per turn before throttling, and at most six intermediate revisions in a 10-second turn afterward. The changes fit 1,000 idle or mixed-use Macs under that request model. For 1,000 Macs at that full workload the model exceeds the 100,000 daily DO request allowance. At 500 idle and 500 active it projects about 75,000/day. On a short connected fixture turn, 60 engine revisions produce two cumulative replies, one done and one completion event from the Mac. One phone send makes five incoming WS frames in all. The test also counts the delivery alarm and Install send; the later expiry alarm is outside the test window. Daily limits on Workers, DO duration and storage remain independent.

For the enhanced phone, the final reopen adds two inbound frames (0.10 DO equivalents) per completed phone turn. Each fetched thumbnail adds another two. Grouping and cards in the initial snapshot add zero requests. Each foreground phone connection refresh before its five-minute expiry adds one upgrade plus an open/list and its reply (1.10 equivalents for a successful refresh). Retries, questions and additional push jobs depend on usage. These counts do not establish production quota headroom.

Deploy the updated Worker before rolling out detailed snapshots, answers and thumbnails. The new protocol requires the updated Mac daemon as well. Local Worker tests exercise renewals and revocations using synthetic identities.

[Workers pricing](https://developers.cloudflare.com/workers/platform/pricing/) · [Durable Objects pricing](https://developers.cloudflare.com/durable-objects/platform/pricing/)

## Cloud memory

Set a separate Worker secret `WAKE_KEY` matching the web cron’s `ARCA_RELAY_WAKE_KEY`. Only the cron uses `POST /wake` with that bearer token and exactly `{account, event}`. The account object retains a receipt for 24 hours and retries delivery for up to 15 minutes. HTTP 202 means queued. The cron passes no content.

Phones can include `lang` (`ko` or `en`) in `PUT /push`. Only those registrations receive the fixed promise title and `{kind:"promise", account}`. Older registrations still receive Mac chat notifications. The isolated Worker tests run with `node --test relay.test.mjs phone-engine.test.mjs` after `npm ci`; they use Miniflare and a fake APNs receiver.
