# Arca phone link

One outbound TLS WebSocket per signed-in Mac connects to a single workers.dev host. The Worker asks the existing Arca identity endpoint to verify the install credential on every connection and HTTP operation. Only the returned user ID selects the account Durable Object. Phones discover online hosts inside that object. A host accepts only list, read and send operations against its account's existing desktop-chat router. The phone uses the existing chat drawer. Chat contents pass through Cloudflare in transit. Only registrations and short-lived notification jobs are persisted. Notifications contain a fixed title and routing identifiers.

The disposable deployment is `arca-phone-link-test` on `arca-phone-link-test.arca-labs.workers.dev`. No per-host DNS records, tunnels, database subscription or Clerk tenant. WebSockets use hibernation. Macs revalidate sign-in on the open socket every 270 seconds. The relay accepts a renewal only for the same authenticated account and device before the five-minute authentication deadline. If renewal fails, the Mac closes and backs off before reconnecting. Local sign-out or expiry of the 45-second desktop lease also closes the socket. Phone sockets retain their five-minute authentication limit. An authenticated DELETE to `/revoke?device=<device-id>` immediately rejects the target in the current account, closes its connections and removes its push registration. A revoked installation must use a fresh Arca device credential to rejoin.

## Internal test

1. Launch the phone-link build of Arca on the Mac. Finish Arca's Google sign-in in the browser with the same account as on the iPhone. The packaged engine uses the user's existing subscription. Send a short synthetic chat on the Mac so there is a thread to open.
2. Install the internal TestFlight build on iPhone, sign in, allow notifications and open the chat drawer. Select **Chats on my Mac**. Turn off Wi-Fi and lock the phone.
3. On the Mac run `desktop/relay/test-finished` from the checkout. The command uses an owner-only Unix socket and the first thread in the desktop list. HTTP 404 means the profile has no thread. HTTP 202 only means the daemon accepted a test event.
4. Check for the generic notification and tap it. Verify the matching thread opens. The existing engine automatically declines live approval requests. This build sends a notice for that event and has no interactive approval control.

The sender requires Cloudflare Worker secrets `APNS_TEAM_ID`, `APNS_KEY_ID`, `APNS_PRIVATE_KEY`. Use `npx wrangler secret put` in this directory, passing the key on stdin from its protected .p8 file. TestFlight uses the production APNs endpoint. The signed archive can carry development entitlements until Xcode re-signs for distribution. The account object queues delivery with a bounded retry window and drops obsolete tokens after an applicable HTTP 410. For a live Apple receipt, start `npx wrangler tail arca-phone-link-test --format json | jq -rc '(.logs // [])[] | .message | select(.[0] == "APNs HTTP 200")'` before triggering. This filter prints only Apple’s success status and apns-id. Never log the push URL or device token.

## Reproduce and move

Run `npm ci && npm test` here. From `desktop` run `cargo test --locked -p arca-relay-link -p arca-harnessd`. The Worker tests run workerd with synthetic identities and a test APNs service. The Rust tests cover the desktop API and stream mapping.

For a separate Cloudflare account, select its Wrangler OAuth profile/account ID, assign a new test or production Worker name, configure the Arca identity origin and APNs topic, deploy the SQLite object migrations and set the three APNs secrets. Point the Mac's `ARCA_PHONE_RELAY_WSS` and the iOS build setting `ARCA_PHONE_RELAY_URL` at the new hostname. The existing Arca sign-in and Apple bundle identifier stay the same. Reconnect clients and re-register tokens with the new service. Copy any revocation policy before enabling access in the new account. The disposable Worker can be removed from Workers & Pages by its exact name. Durable Object storage is deployment-specific.

## Free-tier request estimate

A continuously connected, idle Mac uses about 17 Durable Object request equivalents per day, including one initial upgrade and about 320 renewal messages at 20:1. The previous 285-second connection plus 3-second retry interval used about 300 upgrades a day per Mac. A successful renewal runs an identity lookup from the account object without another Worker or Account HTTP request.

Phone discovery, phone upgrades and push jobs add traffic separately. For example, 30 turns in two phone sessions, four discovery polls, one identity lookup, one push registration, and one push delivery per turn give about 133 Durable Object request equivalents per active Mac per day if notification alarms never coalesce. This includes four phone upgrades, one Install claim, and up to two Account alarms and one Install send per notification. That scenario assumes 60 incoming assistant revisions per turn before throttling, and at most six intermediate revisions in a 10-second turn afterward. The changes fit 1,000 idle or mixed-use Macs under that request model. For 1,000 Macs at the full active workload, alarms and push deliveries need to be measured separately.

A Worker deploy is required for in-band renewal. Deploy the Worker before distributing the Mac update. Local Worker tests exercise renewals and revocations using synthetic identities.

[Workers pricing](https://developers.cloudflare.com/workers/platform/pricing/) · [Durable Objects pricing](https://developers.cloudflare.com/durable-objects/platform/pricing/)
