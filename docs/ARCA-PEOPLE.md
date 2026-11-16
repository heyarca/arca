# ARCA People — note-taker + CRM in one brain

> Status: goal / scope, revision 3 (2026-11-05). Nothing below is built yet.
> Task as given: **노트테이커와 CRM을 합친다. 사람별 프로필에 만난 장소와 연락처를
> 쌓고, 메모리 쪽 로직을 사람별로 분류할수있게한다.** Plus: the connect app
> must share the ARCA account (계정연동을 ARCA 앱에서 받는 식으로).
> One line: every person ARCA meets gets one record that accumulates where you
> met, how to reach them, and what you learned, and the memory system files
> facts under that person instead of under a free-text name. The record lives
> in the ARCA account, whichever app wrote it.

## 1. What exists today (two repos, three stores, zero links)

| Where | What | Person identity | Place | Contacts |
|---|---|---|---|---|
| `heyarca/arca-connect` (iOS + App Clip + CF Worker) | `Connection` per encounter: profile, `metAt`, `place`, `note`, `email`, `phone`, `socials`, `recordingConsent`, `conversations[]` (diarized `me/them`, summary with `promises`, `about`) | `Connection.personKey` = `handle:` > `email:` > `phone:` > `name:` (computed, not stored) | yes (`place`) | yes |
| arca-app `lib/ring/store.ts` + `POST /api/ring/connect` | `RingConnection`: name, phone, email, affiliation, note, category, `location{lat,lng,label}`, `meetCount`, `history[{at,place}]`. JSONL on disk, emailed to Min. Single hard-coded owner. Unauthenticated. | none (append-only) | yes | yes |
| arca-app Brain (`lib/db/schema.ts`, `lib/brain/*`) | `memory_entries` (owner, text, kind, source, sourceRef) → consolidation → `memory_pages` (`people/<slug>`, `arcs/…`, `objects/…`) + 3 views | `people/<slug>` page, slug chosen by the LLM from a name in the text | only if the LLM wrote it in prose | only if the LLM wrote it in prose |
| arca-app note-taker (`lib/ingest.ts`, `lib/types.ts`) + `apps/arca` meetings | `Memory` with `Transcript.segments[].speaker = "speaker_0"`, `ActionItem.owner` free text, `commitments.counterpart` free text | none (anonymous speaker ids) | no | no |

Identity today, which decides how the two apps can share an account:

| | arca-app (`com.thezone.arca.voice`) | arca-connect (`app.heyarca.connect`) |
|---|---|---|
| Apple team | `Q85V836Q45` | `Q85V836Q45` (same) |
| Account | `users` row (email, `google_id`), created on the web by magic link or Google. The Swift app never holds a session. | Worker `owners` row (`handle`, `token_hash`). No account concept. |
| App credential | Device token `d1.<id>.<hmac>` from `POST /api/arca/device`, Keychain. The user pastes it into web onboarding; `claimDevice` sets `devices.user_id`. | Relay bearer token in Keychain (`app.heyarca.connect.owner`). |
| Brain `owner` | `user:<uuid>` once claimed, else `device:<id>` (`lib/brain/owner.ts`) | none |
| Sign in with Apple | entitlement absent, deferred in `lib/arca/magiclink.ts` | entitlement present, unused |

Observations that shape the goal:

- The consolidation prompt (`lib/brain/prompt.ts`) already tells the model to
  create a `people/…` stub for every named person. So "memory per person"
  half-exists, but it is prose keyed by whatever name the model picked. Two
  meetings with 김철수 and "CS Kim" produce two pages. No contact or place
  fields survive a page rewrite, because consolidation rewrites the whole body.
- arca-connect already has the CRM shape (encounter = who/when/where/how,
  consent flag, conversation attached). Its README v2 section names the next
  step: "people, encounters, conversations, promises and topics as linked
  records, keyed by `Connection.personKey`". This goal is that step, moved to
  the server so the note-taker can share it.
- ARCA-BRAIN §1 fixed the split: brain on the server, senses on devices.
  People belong in the brain. Audio and transcripts stay on the device.
- The two apps ship under one Apple team, so a shared Keychain access group is
  available. That is the cheapest honest way for the connect app to inherit
  the ARCA account without a second sign-in.
- Drizzle migrations in this repo are applied by hand; `lib/commitments/schema-bootstrap.ts`
  creates tables on first request as a mirror. New tables need the same.

## 2. Goal

One owner-scoped `people` record per real person, fed by every surface that
meets people (ring tap, App Clip exchange, web ring form, meeting recording,
chat), and a memory system where facts, encounters, promises, and pages hang
off that record. The connect app writes into the same owner as the ARCA app.

### Definition of done

1. **One account, two apps.** On a phone where the ARCA app is linked, the
   connect app's people and encounters land in that user's brain with no extra
   sign-in. Without the ARCA app, the connect app offers the same web link
   flow the ARCA app does, and ends in the same `users` row.
2. **One row per person.** Resolving `{arca owner id | handle | email | phone}`
   returns the same person across the connect app, the ring form, and the
   note-taker. Name-only matches are suggested, never auto-merged. Merging
   two rows is one API call, and every encounter, identity, entry link,
   commitment, and page bullet from the losing row is still reachable from
   the winner afterwards.
3. **Places and contacts accumulate.** Every meeting of that person is an
   `encounters` row with `at`, `place` (text, optional lat/lng), `via`, source,
   and the consent answer given at that encounter. Contacts (`emails[]`,
   `phones[]`, `socials`, `links`) are structured columns on the person, never
   only prose on a page.
4. **Memory is classified per person.** A `memory_entries` row can name the
   people it is about. Consolidation receives the people index and must route
   those entries into the one `people/<slug>` page bound to the row.
   Unlinked entries behave exactly as today.
5. **One call answers "what do I know about X".**
   `GET /api/brain/people/{id}` returns profile, encounters timeline, the
   bound page, recent linked entries, and commitments where
   `commitments.person_id = id`, split into open and closed (§5.5).
6. **Note-taker speakers can become people.** A transcript's `speaker_N` can
   be assigned to a person (manually first). After assignment, that speaker's
   facts and action items are remembered with the person link, subject to the
   consent rule (§5.1).

## 3. Account link: connect app joins the ARCA account

Chosen mechanism: **the connect app receives the ARCA app's device token
through a shared Keychain access group, and falls back to minting its own.**

```
ARCA app (com.thezone.arca.voice)          ARCA Connect (app.heyarca.connect)
  mints d1.<id>.<hmac>  ──writes──▶  Keychain group Q85V836Q45.app.heyarca.shared
  user links it on web                              │
  devices.user_id = <uuid>                          ▼
                                     reads token, sends x-arca-device
                                     resolveOwner → user:<uuid>   (same brain owner)
```

- Both targets add `keychain-access-groups` with one shared group. The ARCA
  app's `KeychainStore` writes the device token under that group in addition to
  its private item. The connect app reads it before minting.
- If no shared token exists (ARCA app not installed or not yet linked), the
  connect app mints its own via `POST /api/arca/device`, shows the same
  "paste this code on the web" flow, and the magic-link callback claims it.
  `ArcaCloudAccount.swift` moves into a shared Swift package, or is copied
  verbatim with a note, so both apps hold one implementation.
- The relay `owners` row stays as the exchange credential. After the connect
  app has both credentials it records the pairing in the brain:
  `connect_handles(owner, handle, relay_owner_id)`. This is what lets
  `/api/brain/people` know "this `fromHandle` is me" and lets the web show
  the user's ring link.
- The App Clip never holds the account. It only sends exchanges to the relay.
- Owner promotion (§5.6) runs when a device is claimed, so people written
  before linking follow the user.

Rejected:
- **Passing the token through a URL scheme** from the ARCA app to the connect
  app. Custom schemes can be claimed by other apps; the Keychain group is
  team-bound.
- **Sign in with Apple as the only bridge, now.** Apple's `sub` is stable
  across one team's apps, so both apps would get the same identity with no
  handoff. But it needs JWKS verification on the server, a `users.apple_id`
  column, a Services ID for the web, and native buttons in both apps; the
  magic-link module deferred it for those reasons. It stays the right follow-up
  for the App Store release and is listed in §8.

### 3.1 Account proof and verified pairing sync (2026-11-16)

The relay authenticates owners by their bearer token only, and that token
lives on one iPhone. To let the ARCA app manage a card, the relay also
records which ARCA account owns a card, and the ARCA server vouches for the
account with a short-lived signed **account proof**.

- **Account proof.** `POST /api/brain/connect/proof` returns
  `{proof, expiresAt}`: a compact JWT, header
  `{"alg":"ES256","typ":"JWT","kid":"<key id>"}`, claims `iss: "arca"`,
  `aud: "arca-connect-relay"`, `sub: "user:<uuid>"` (the owner string from
  `resolveOwner`), `iat`, `exp = iat + 300`, random `jti`. Only a
  signed-in ARCA account gets one: the owner must be `user:<id>` AND that
  user's e-mail must not be on the free-tier pseudo-domain `@arca.device`
  (`isFreeTier`, one read of `users` by id). The same rule holds for a
  session and for a device linked to an account. A `user:` owner alone is
  not enough: `GET /api/arca/profile` runs `ensureDeviceUser`, which gives
  every device-only install a synthetic `dev-<id>@arca.device` user and links
  the device to it, and a later real sign-in re-points the device to another
  user, which would leave relay cards bound to an account nobody can sign in
  to. No owner -> 401 `unauthorized`; a `device:`, `email:` or synthetic
  device-user owner -> 403 `sign_in_required` (for clients this 403 is the
  only source of truth for "not signed in"); the account cannot be looked up
  (no database) -> 503 `unavailable`, never a proof. The signing key is
  `ARCA_CONNECT_PROOF_KEY`, a private EC P-256 JWK with `kid`; missing or
  invalid -> 503 `connect_proof_unconfigured` (an invalid value logs
  `arca.connect.proof_key_invalid`, never the key). The answer carries
  `cache-control: no-store`. The relay holds only the public half
  (`ARCA_PROOF_KEYS`, a JWK array so a key can be rotated), so it can check a
  proof but cannot mint one. Sessions stay HS256 and their secret never
  leaves this server. `node scripts/gen-connect-proof-key.mjs` prints a new
  pair (stdout line 1: the private JWK; line 2: the public JWK array) and
  writes nothing to disk. Code: `lib/connect/proof.ts`.
- **Claim.** A card made in ARCA Connect is bound to the account once, by the
  Connect iPhone app, which holds both the relay owner token and the ARCA
  device token: it fetches a proof here and calls the relay's
  `POST /owners/claim` with both. The relay refuses a card already bound to
  another account (`claimed_by_other`). A card created from the ARCA app with
  a proof is bound from the start.
- **Sync.** `POST /api/brain/connect/sync` (same auth rules) signs a proof for
  the caller, calls the relay `GET /owners/mine` (base
  `ARCA_CONNECT_RELAY_URL`, default `https://arca-connect.arca-labs.workers.dev`,
  8 s limit), and upserts one `connect_handles` row per returned card under
  the caller (insert, or refresh `handle` after a rename). Entries with an
  invalid owner id or handle are skipped. It never deletes: pairings
  recorded by older Connect builds stay until that card is claimed. Relay
  error, non-200 or timeout -> 502 `relay_unreachable`. The answer has the
  shape of `GET /api/brain/people/connect-handle`. Code: `lib/connect/`.
- **`PUT /api/brain/people/connect-handle` stays unverified** until the
  updated Connect app is out, because older Connect builds still call it.
  After that release, verify it against the relay or remove it; `sync` is
  the verified path.

## 4. Target model (brain DB, Drizzle, owner-scoped like `memory_*`)

```
people
  id uuid pk
  owner text not null                        -- lib/brain/owner.ts, same as memory_*
  slug text not null                         -- bound page is people/<slug>; unique (owner, slug)
  name text not null
  company text, role text, bio text
  emails text[] not null default '{}'
  phones text[] not null default '{}'        -- normalized digits
  links text[] not null default '{}'
  socials jsonb                              -- Shared/Socials.swift normalized map
  photo_url text, avatar int
  recording_consent boolean                  -- derived: latest non-null encounters.recording_consent
  first_met_at timestamptz, last_met_at timestamptz, encounter_count int not null default 0
  merged_into uuid references people         -- set on the losing row of a merge; row is kept
  created_at, updated_at
  index (owner, last_met_at)

person_identities                            -- Connection.personKey as rows, so merge is a row move
  owner text not null
  kind text not null                         -- arca_owner | handle | email | phone | voice (later)
  value text not null                        -- normalized
  person_id uuid not null references people
  pk (owner, kind, value)

encounters
  id uuid pk
  owner text not null
  person_id uuid not null references people
  at timestamptz not null
  place text, place_label text, lat double, lng double
  via text not null                          -- ring | card | qr | link | meeting | chat | manual
  source text not null                       -- connect | ring-web | meeting | chat | manual
  source_ref text                            -- exchange id, meeting/session id, memory id
  recording_consent boolean                  -- what they said at this encounter; null = not asked
  note text
  created_at
  index (owner, person_id, at)

memory_entry_people                          -- many-to-many, so a meeting fact can be about two people
  entry_id uuid references memory_entries
  person_id uuid references people
  pk (entry_id, person_id)

memory_pages + person_id uuid null references people
  unique (owner, person_id) where person_id is not null
                                             -- at most one bound page per person

commitments + person_id uuid null references people
  index (user_id, person_id)
                                             -- counterpart stays as the display string

connect_handles                              -- §3: which relay owner this ARCA user is
  owner text not null
  handle text not null
  relay_owner_id text not null
  linked_at timestamptz not null default now()
  pk (owner, relay_owner_id)
```

Rules on the model:

- Structured fields on `people` are the source of truth for contacts and
  places. The bound `people/<slug>` page holds what the person is like, what
  was discussed, what they said. The person API composes both; the page body
  never repeats the columns.
- `slug` is derived once from the name on creation and then frozen. Renames
  change `name`, not `slug`, so edges in other pages keep resolving.
- Identity `arca_owner:<relay owner id>` is preferred over `handle:` because
  handles are mutable on the relay (`UPDATE owners SET handle`). The relay's
  `GET /profile/:handle` gains an `ownerId` field so the receiving app can
  store both.
- The owner themself never gets a `people` row. "Me" is `profiles` /
  `connect_handles`.
- The owner (`user:` / `device:` / `email:`) is never a user-controlled input;
  it comes from `resolveOwner` on every write.

## 5. Rules

### 5.1 Consent gates memory, not contact

- `encounters.recording_consent` stores the answer given at that encounter.
  `people.recording_consent` is the latest non-null answer. (Decision: per
  encounter stored, per person derived.)
- A `remember` call whose entry links a person with `recording_consent = false`
  and whose `source` is `conversation` or `meeting` is rejected for that
  entry (`skipped`, reason `consent`). `null` (never asked) is allowed, as the
  note-taker works today, and the UI shows "consent unknown".
- Contact fields and encounters are always allowed: the person handed them
  over. Consent is about remembering what they said.
- Applies to steps 2b, 2c and 4 below. Enforced on the server, so a client
  cannot forget it.

### 5.2 Who may create a person row

- **Encounter-sourced** writers (connect app, ring form, speaker assignment,
  manual) may create a row even without handle/email/phone, because a human
  recorded a real meeting. A row with no identities is marked by having zero
  `person_identities` rows, and the people list shows it as unverified.
- **Prose-sourced** names (consolidation) never create rows. A `people/<slug>`
  page with `person_id = null` is a suggestion. The people list shows these as
  "heard of, not met" with a one-tap "this is …" that binds the page to an
  existing row, or creates a row from it after the user confirms.
- Auto-match only on `arca_owner`, `handle`, `email`, `phone`. A name match
  against an existing row is returned as `suggestions[]` on the create
  response and shown for review. Never merged silently.

### 5.3 Public intake is append-only

`POST /api/ring/connect` stays unauthenticated (it is a public form). On the
people side it may only:

- create a new row when no identity matches, or
- append an `encounters` row and union new `emails[]` / `phones[]` / `links[]`
  into an existing row.

It never overwrites `name`, `company`, `role`, `bio`, `photo_url`,
`recording_consent`, or any existing array element, and never touches pages or
entries. Honeypot and rate limit stay. The owner is the `users` row whose
email equals `RING_OWNER.email`; if none exists the route keeps today's
JSONL and email only.

### 5.4 Merge loses nothing

`POST /api/brain/people/merge {winner, loser}`, in one transaction:

1. Move `person_identities`, `encounters`, `memory_entry_people`,
   `commitments.person_id` from loser to winner.
2. Recompute winner's `first_met_at`, `last_met_at`, `encounter_count`,
   `recording_consent`; union the contact arrays.
3. If the loser has a bound page: append its `body` bullets and `summary`
   under the winner's page body with a `merged from people/<loser-slug>`
   marker, union `edges`, then delete the loser page. Rewrite every other
   page's `edges` and `→ people/<loser-slug>` mentions to the winner slug.
4. Insert a `memory_entries` row (`source: brain`, `kind: fact`) saying the two
   names are one person, so the next consolidation rewrites the merged page
   cleanly instead of leaving the concatenation.
5. Set `loser.merged_into = winner.id`. The loser row stays; reads of
   `/people/{loser}` return the winner.

### 5.5 Commitments per person

- `commitments.person_id` is set when the counterpart is a known person
  (speaker assignment, connect conversation, or manual pick). `counterpart`
  text remains for display.
- Promises from `Conversation.Summary.promises` (connect) become
  `commitments` rows with `status: detected`, `source_kind: conversation`,
  `person_id` set. This reuses the Promise Packet lifecycle rather than a
  second status model on `memory_entries`.
- In the person API, **open** = status in
  `accepted | authorized | in_progress | evidence_submitted`;
  **proposed** = `detected | proposed`; **closed** = `verified`.

### 5.6 Owner promotion on device claim

`claimDevice` (`lib/arca/identity.ts`) today only sets `devices.user_id`;
brain rows written before linking stay under `device:<id>` forever
(ARCA-BRAIN §2 called this v2). For people this would split one user's CRM
across apps, so claim-time promotion ships with step 1, as one function
`promoteOwner(from: "device:<id>", to: "user:<uuid>")` run inside one
transaction at the end of `claimDevice`.

A plain `UPDATE … SET owner` is not enough: the second device a user links,
or a device that consolidated before its account did, already shares keys
with the target owner. Every table with an owner-scoped key gets a rule, and
the steps run in this order so that later steps see fewer collisions:

| Table, key | On collision between `from` and `to` |
|---|---|
| `person_identities (owner, kind, value)` | Same real identity on both sides means the same person. Run the §5.4 merge with the `to` row as winner and the `from` row as loser, across owners. Do this first. |
| `people (owner, slug)` | After step 1, a remaining slug clash is two rows with no shared identity. Re-slug the `from` row with a numeric suffix (`kim-cs-2`), rename its bound page to the new slug, rewrite `→ people/…` mentions and `edges` in the `from` owner's pages, and record a merge suggestion. This is the one exception to the frozen-slug rule. |
| `memory_pages (owner, slug)` | §5.4 step 3 page merge, `to` page as winner, including bound people pages whose person just merged. |
| `memory_pages (owner, person_id)` partial unique | Cannot collide after the two steps above: a person has one bound page per owner, and merged people already merged their pages. Assert, do not handle. |
| `memory_views (owner, name)` | Keep the `to` row, delete the `from` row. Views are derived from pages and entries, which all moved, so nothing is lost. Promotion ends by inserting one `memory_entries` row (`source: brain`) stating that the device's memory joined the account and by queuing a run-now consolidation for `to`, so the three views are rewritten with the merged page index. |
| `connect_handles (owner, relay_owner_id)` | Delete the `from` row; the pairing is already recorded. |
| `memory_entry_people (entry_id, person_id)` | No owner column. When people merged in step 1, links were moved with `ON CONFLICT DO NOTHING`. |
| `memory_entries`, `encounters`, `memory_runs` | Surrogate keys. Plain `UPDATE owner`. |

Then the plain `UPDATE owner` runs on every remaining `from` row in every
table above. Idempotent by construction: a second claim of the same device
finds no `from` rows and does nothing. A device re-claimed to a different
account finds nothing either, because its rows already belong to the first
account; moving them again is not promotion and is not done here.

Callers today are the magic-link callback and `POST /api/arca/device/link`,
both per-request, so the work stays bounded by one device's history.

### 5.7 Consolidation binds, never duplicates

- Input gains a people index: `[{id, slug, name, aliases[]}]` for the owner,
  plus `person_ids` on each buffer entry that has links.
- Prompt rule (added to ARCA-BRAIN §5 and copied to `lib/brain/prompt.ts`):
  an entry that carries a person goes to that person's slug and no other
  `people/` slug. The index is material, not instruction, same as the buffer.
- Server guards after the model returns: a page written to a bound slug keeps
  its `person_id` (the upsert's `set` does not touch it); a bound slug in
  `delete_slugs` is ignored and recorded in `memory_runs.error`; a new
  `people/` slug is written unbound (§5.2).

## 6. Order of work

Each step is shippable and testable before the next starts.

0. **Account link** (§3). Shared Keychain group in both `project.yml`s and
   entitlements; `ArcaCloudAccount` reads the shared item first; connect app
   gains the ARCA Cloud section (link code, status from `/api/arca/me`).
   Relay: `GET /profile/:handle` returns `ownerId`. Verify on two real installs
   that `/api/arca/me` answers `linked: true` with the same `userId` from both
   apps.
1. **Schema + people API (server only).** Tables above as `drizzle/0008_people.sql`
   plus a `CREATE IF NOT EXISTS` bootstrap mirroring it. Routes:
   `POST /api/brain/people` (create-or-match by identity, returns
   `suggestions[]`), `GET /api/brain/people`, `GET /api/brain/people/{id}`,
   `PATCH /api/brain/people/{id}`, `POST /api/brain/people/{id}/encounters`,
   `POST /api/brain/people/merge`, `POST /api/brain/people/{id}/bind-page`.
   Owner promotion in `claimDevice` (§5.6). Tests in the `lib/brain/*.test.ts`
   style for identity resolution, append-only intake, merge, consent gate.
2. **Writers.**
   (a) `POST /api/ring/connect` mirrors each submission under §5.3, keeping
   the JSONL and the email.
   (b) connect app: after an inbox item is merged into `Store`, and after a
   conversation summary comes back, POST the person (identities
   `arca_owner`/`handle`/`email`/`phone`), the encounter (with
   `recording_consent` from the exchange), and the summary's `about` as
   entries linked to the person. Entries are skipped by the server when
   consent is `false` (§5.1). Local JSON stays the offline cache, as it is
   for `Store` today.
   (c) `Conversation.Summary.promises` → `commitments` rows per §5.5.
3. **Memory per person.** `POST /api/brain/remember` accepts
   `people: [{id} | {handle} | {email} | {phone}]` per entry and resolves
   them; unresolvable refs are ignored and reported. Consolidation per §5.7.
   `GET /api/brain/context` and `/search` accept `person=`.
4. **Note-taker speakers.** `Memory.transcript.speakers[]` gains an optional
   `personId`. Web and `apps/arca` get a "who is speaker 2" picker backed by
   `GET /api/brain/people`. On assignment: an `encounters` row
   (`via: meeting`, `source_ref: memory id`, `recording_consent: null`), the
   speaker's action items become commitments with `person_id`, and the facts
   extracted from their lines are remembered with the link. The consent gate
   applies. Voice matching (`person_identities.kind = voice`) is later and is
   already named in arca-connect's v2 notes.
5. **Surfaces.** Web `/arca/people` list and person page (profile, timeline
   of places, contacts, page body, open and proposed commitments, merge
   suggestions, unbound people pages). arca-connect person detail reads the
   server record when linked. `apps/arca` people tab reuses the same endpoint
   through `BrainClient.swift`.

## 7. Not in scope

- Voice-based speaker identification. Manual assignment ships first.
- Replacing the arca-connect relay (`server/`). The Worker stays the exchange
  and inbox transport; it still stores nothing after pickup. Its only change
  is `ownerId` in the profile response.
- Importing the user's existing address book or email history.
- Multi-owner sharing of a person (team CRM). People are owner-scoped like
  every other brain row.
- Sign in with Apple (follow-up, §8).

## 8. Open decisions

Resolved in this revision: consent (per encounter stored, per person derived,
server-enforced), slug ownership (server-generated, frozen), ring-form owner
(`RING_OWNER.email` → `users`), the account bridge (Keychain group + device
token, §3).

Still open:

1. **Sign in with Apple timing.** Ship it with the App Store release of either
   app, or earlier if the web paste flow proves too awkward for connect-only
   users. Either way the device-token path stays as the fallback.
2. **Retire the web ring form?** Once the connect app's `ring.heyarca.app/c/<handle>`
   covers every tap, `POST /api/ring/connect` and `thezonebio.com/arcaconnect`
   can go. Keep until then.

## 9. Risks

- **Entity resolution by name.** 김철수 in a meeting and `kim-cs` from a ring
  tap are the same person only with evidence. Auto-merge on owner id, handle,
  email, phone; suggest on name; never on name alone.
- **Page rewrites dropping structure.** Mitigated by keeping contacts and
  places in columns, not prose, and by the bound-slug guard (§5.7).
- **Prompt injection through names and bios.** Person data comes from
  strangers' phones. The consolidation prompt already treats buffer text as
  material, not instruction; the people index gets the same framing.
- **Shared Keychain mistakes.** A wrong access group silently falls back to
  minting a second token, which looks like "works but two devices". The step 0
  check (same `userId` from both apps) is the guard.
- **Three clients.** Web, `apps/arca`, and arca-connect all write. Steps 1 and
  3 are server-only so the contract is fixed before any client moves.

## 10. Review log

Revision 2 addressed cubic review on PR #2:

| Finding | Where |
|---|---|
| Person API cannot return open commitments | §4 `commitments.person_id`, §5.5 |
| Consent rule not applied in writer steps | §5.1, steps 2b, 2c, 4 |
| No uniqueness on `(owner, person_id)` for pages | §4 partial unique index |
| Merge drops losing page content | §5.4 |
| Public ring form could overwrite via upsert | §5.3 |
| Consolidation creating rows from LLM names | §5.2, §5.7 |

Added beyond the review: account bridge (§3), owner promotion on claim (§5.6),
mutable-handle identity (§4 rules), by-hand migration bootstrap (step 1).

Revision 3 addressed cubic's second pass:

| Finding | Where |
|---|---|
| Promotion aborts on `memory_views (owner, name)` and the new unique keys | §5.6 per-table collision table, ordered steps, one transaction |
