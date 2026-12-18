# Arca DM relay (design + tested code, not deployed)

Connect's messenger needs one authenticated channel between two Arca accounts. Nothing existing fits:

- `apps/desktop/relay` (phone link) routes a phone to **its own account's** Mac. Its Durable Object is keyed by one account, so two accounts can never meet in it.
- `arca-connect/server` (ring card relay) is anonymous exchange of contact cards, not conversations, and has no Arca-account session.
- `data/useRelay.ts` is the GitHub-repo meeting sync, unrelated.

So this directory holds the minimal new service. **Nothing here is deployed and no account was created.**

## Shape

- Cloudflare Worker + one Durable Object (SQLite) **per conversation**, and one small `KeyBox` per account.
- Auth: every request carries the existing `x-arca-device` credential; the Worker asks the existing Arca identity endpoint (`/api/arca/me`, same call the phone link makes) and uses only the returned `userId`. No new accounts, no new sign-in.
- Conversation id = SHA-256 of the two account ids, sorted, so both people reach the same object.
- Consent: the person who starts a chat may leave **one** introduction; the other must `accept` before anything else flows. Either side can `block`.
- Delivery: `POST /c/:id/messages` (idempotent by `clientId`), `GET /c/:id/messages?after=<seq>` for history/catch-up, a read-only WebSocket `GET /c/:id/socket` for live `message` and `read` events, `POST /c/:id/read` for receipts.
- Typing and online dots are not in this slice: they need presence, which costs a Durable Object request per heartbeat. Add as socket frames when wanted.

## End-to-end encryption (e2e.mjs)

ECDH P-256 per account, public key published to `KeyBox`; both sides derive an AES-256-GCM key and seal each message (`{text}` or `{card}`) with the conversation id as bound data. The relay stores `envelope` + `nonce` only: names, text, cards and attachments metadata are never visible to it (the test asserts the stored JSON contains no plaintext).

Known limits, stated on purpose: one static key per account (no forward secrecy, no per-device keys), and no key fingerprints shown, so a hostile relay could swap a published key. Show safety numbers on the trainer card and move to a ratchet (or MLS) before anything sensitive.

## Tests

`npm ci && npm test` here (miniflare/workerd). Two synthetic identities cover: identity admission, consent and block, ordering, idempotent resend, read receipts, live socket push, a third account being refused, oversized/malformed envelopes, ciphertext-only storage and decrypt/wrong-conversation failure.

## What deploying needs (Min's decision)

1. A Cloudflare account/profile to host `arca-dm-relay` (the phone-link test Worker lives in `arca-labs`; same account is fine). Free-tier DO requests are shared with it.
2. `wrangler deploy` here (migrations are in `wrangler.jsonc`); no secrets are required.
3. The Mac needs `liveTransport()` in `apps/desktop/src/data/connectTransport.ts` to return a transport that calls these routes (sign with the device credential the daemon already holds), generates/stores the key pair, and publishes the public key. The screen already runs against that interface; today it returns `null`, which is why Connect shows tagged samples.
4. Product decisions: how people find each other (handle, ring tap, invite link carrying the account id) and where to show safety numbers.
