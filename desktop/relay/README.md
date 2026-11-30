# Arca phone link

One outbound TLS WebSocket per signed-in Mac connects to a single workers.dev host. The Worker asks the existing Arca identity endpoint to verify the install credential on every connection and HTTP operation. Only the returned user ID selects the account Durable Object. Phones discover online hosts inside that object. A host accepts only list, read and send operations against its account's existing desktop-chat router. The phone uses the existing chat drawer. Chat contents pass through Cloudflare in transit. Only registrations and short-lived notification jobs are persisted. Notifications contain a fixed title and routing identifiers.

The disposable deployment is `arca-phone-link-test` on `arca-phone-link-test.arca-labs.workers.dev`. No per-host DNS records, tunnels, database subscription or Clerk tenant. WebSockets use hibernation. Macs renew sign-in after 285 seconds. External identity changes can take up to five minutes to expire an open connection. An authenticated DELETE to `/revoke?device=<device-id>` immediately rejects the target in the current account, closes its connections and removes its push registration. A revoked installation must use a fresh Arca device credential to rejoin.

## Internal test

1. Launch the phone-link build of Arca on the Mac. Finish Arca's Google sign-in in the browser with the same account as on the iPhone. The packaged engine uses the user's existing subscription. Send a short synthetic chat on the Mac so there is a thread to open.
2. Install the internal TestFlight build on iPhone, sign in, allow notifications and open the chat drawer. Select **Chats on my Mac**. Turn off Wi-Fi and lock the phone.
3. On the Mac run `desktop/relay/test-finished` from the checkout. The command uses an owner-only Unix socket and the first thread in the desktop list. HTTP 404 means the profile has no thread. HTTP 202 only means the daemon accepted a test event.
4. Check for the generic notification and tap it. Verify the matching thread opens. The existing engine automatically declines live approval requests. This build sends a notice for that event and has no interactive approval control.

The sender requires Cloudflare Worker secrets `APNS_TEAM_ID`, `APNS_KEY_ID`, `APNS_PRIVATE_KEY`. Use `npx wrangler secret put` in this directory, passing the key on stdin from its protected .p8 file. TestFlight uses the production APNs endpoint. The signed archive can carry development entitlements until Xcode re-signs for distribution. The account object queues delivery with a bounded retry window and drops obsolete tokens after an applicable HTTP 410. For a live Apple receipt, start `npx wrangler tail arca-phone-link-test --format json | jq -rc '(.logs // [])[] | .message | select(.[0] == "APNs HTTP 200")'` before triggering. This filter prints only Apple’s success status and apns-id. Never log the push URL or device token.

## Reproduce and move

Run `npm ci && npm test` here. From `desktop` run `cargo test --locked -p arca-relay-link -p arca-harnessd`. The Worker tests run workerd with synthetic identities and a test APNs service. The Rust tests cover the desktop API and stream mapping.

For a separate Cloudflare account, select its Wrangler OAuth profile/account ID, assign a new test or production Worker name, configure the Arca identity origin and APNs topic, deploy the SQLite object migrations and set the three APNs secrets. Point the Mac's `ARCA_PHONE_RELAY_WSS` and the iOS build setting `ARCA_PHONE_RELAY_URL` at the new hostname. The existing Arca sign-in and Apple bundle identifier stay the same. Reconnect clients and re-register tokens with the new service. Copy any revocation policy before enabling access in the new account. The disposable Worker can be removed from Workers & Pages by its exact name. Durable Object storage is deployment-specific.

## Cost example for 1,000 users

Assume 30 days, each Mac online for 8 hours/day, 10 five-minute phone sessions/day, 10 notifications/day, and 2,000 incoming WebSocket frames per user/day. At 285 seconds per connection, budget 102 Mac upgrades per user/day. Allow 112 more operations per user/day on the phone: 100 discovery polls, 10 upgrades and 2 identity/registration operations. The budget depends on how long the drawer is visible (it polls every 30 seconds). Free Workers allows 100,000 requests/day per account. This example budgets 214,000/day.

On Workers Paid, 1,000 × 30 × 214 = 6.42M Worker requests/month, within the 10M included. For Durable Objects, budget 214 requests, 2,000 / 20 = 100 billed message equivalents, and 40 internal requests/alarms per user/day. That is 10.62M per month. US$5 base + (10.62M − 1M) × US$0.15/M = about **US$6.44/month** before tax, assuming CPU, active duration and storage stay within the paid allowances and no other workloads consume them. At 128 MiB per active object the included 400,000 GB-s is about 3.2M active object-seconds/month. Socket hibernation matters. This excludes pre-existing Arca identity/API hosting, Apple membership and user model subscriptions. Each upgrade also calls Arca's identity API. No paid plan was activated for the 1+1 deployment.

[Workers pricing](https://developers.cloudflare.com/workers/platform/pricing/) · [Durable Objects pricing](https://developers.cloudflare.com/durable-objects/platform/pricing/)
