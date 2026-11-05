# ARCA People — note-taker + CRM in one brain

> Status: goal / scope (2026-11-05). Nothing below is built yet.
> Task as given: **노트테이커와 CRM을 합친다. 사람별 프로필에 만난 장소와 연락처를
> 쌓고, 메모리 쪽 로직을 사람별로 분류할수있게한다.**
> One line: every person ARCA meets gets one record that accumulates where you
> met, how to reach them, and what you learned, and the memory system files
> facts under that person instead of under a free-text name.

## 1. What exists today (two repos, three stores, zero links)

| Where | What | Person identity | Place | Contacts |
|---|---|---|---|---|
| `heyarca/arca-connect` (iOS + App Clip + CF Worker) | `Connection` per encounter: profile, `metAt`, `place`, `note`, `email`, `phone`, `socials`, `conversations[]` (diarized `me/them`, summary with `promises`, `about`) | `Connection.personKey` = `handle:` > `email:` > `phone:` > `name:` (computed, not stored) | yes (`place`) | yes |
| arca-app `lib/ring/store.ts` + `POST /api/ring/connect` | `RingConnection`: name, phone, email, affiliation, note, category, `location{lat,lng,label}`, `meetCount`, `history[{at,place}]`. JSONL on disk, emailed to Min. Single owner. | none (append-only) | yes | yes |
| arca-app Brain (`lib/db/schema.ts`, `lib/brain/*`) | `memory_entries` (owner, text, kind, source, sourceRef) → consolidation → `memory_pages` (`people/<slug>`, `arcs/…`, `objects/…`) + 3 views | `people/<slug>` page, chosen by the LLM from a name in the text | only if the LLM wrote it in prose | only if the LLM wrote it in prose |
| arca-app note-taker (`lib/ingest.ts`, `lib/types.ts`) + `apps/arca` meetings | `Memory` with `Transcript.segments[].speaker = "speaker_0"`, `ActionItem.owner` free text, `commitments.counterpart` free text | none (anonymous speaker ids) | no | no |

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
  People belong in the brain. Audio and transcripts stay on the device as now.

## 2. Goal

One owner-scoped `people` record per real person, fed by every surface that
meets people (ring tap, App Clip exchange, web ring form, meeting recording,
chat), and a memory system where facts, encounters, promises, and pages hang
off that record.

### Definition of done

1. **One row per person.** Resolving `{handle | email | phone}` returns the
   same person across the connect app, the ring form, and the note-taker.
   Name-only matches are suggested, never auto-merged. Merging two rows is one
   API call and loses nothing (encounters, entries, page edges all move).
2. **Places and contacts accumulate.** Every meeting of that person is an
   `encounters` row with `at`, `place` (text, optional lat/lng), `via`, and the
   source it came from. Contacts (`emails[]`, `phones[]`, `socials`, `links`)
   are structured columns on the person, never only prose on a page.
3. **Memory is classified per person.** A `memory_entries` row can name the
   people it is about. Consolidation receives the people index and must route
   those entries into `people/<slug>` pages that are bound to the row (not to
   whatever the model chose to call them). Unlinked entries behave exactly as
   today.
4. **One call answers "what do I know about X".**
   `GET /api/brain/people/{id}` returns profile + encounters timeline + the
   bound `people/<slug>` page + recent linked entries + open commitments whose
   counterpart is this person.
5. **Note-taker speakers can become people.** A transcript's `speaker_N` can be
   assigned to a person (manually first). After assignment, that speaker's
   facts and action items are remembered with the person link.

## 3. Target model (brain DB, Drizzle, owner-scoped like `memory_*`)

```
people
  id uuid pk
  owner text not null                        -- lib/brain/owner.ts, same as memory_*
  slug text not null                         -- page is people/<slug>; unique (owner, slug)
  name text not null
  handle text                                -- arca-connect handle (ring.heyarca.app/c/<handle>)
  company text, role text, bio text
  emails text[] not null default '{}'
  phones text[] not null default '{}'        -- normalized digits
  links text[] not null default '{}'
  socials jsonb                              -- Shared/Socials.swift normalized map
  photo_url text, avatar int
  recording_consent boolean                  -- latest explicit answer, per person
  first_met_at timestamptz, last_met_at timestamptz, encounter_count int not null default 0
  created_at, updated_at
  index (owner, last_met_at)

person_identities                            -- Connection.personKey, as rows, so merge is a row move
  owner text not null
  kind text not null                         -- handle | email | phone | voice (later)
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
  note text
  created_at
  index (owner, person_id, at)

memory_entry_people                          -- many-to-many, so a meeting fact can be about two people
  entry_id uuid references memory_entries
  person_id uuid references people
  pk (entry_id, person_id)

memory_pages + person_id uuid null references people
                                             -- set for people/<slug> pages; consolidation may not
                                             -- create a second people/ page for a bound person
```

Rules:

- Structured fields on `people` are the source of truth for contacts and
  places. The `people/<slug>` page holds what the person is like, what was
  discussed, what they said. The person API composes both; the page body never
  repeats the columns.
- `slug` is derived once from the name on creation and then frozen. Renames
  change `name`, not `slug`, so edges in other pages keep resolving.
- Merge keeps the older row's id and slug, moves identities, encounters,
  entry links, rewrites `edges` in pages that pointed at the losing slug, and
  soft-deletes the losing page.

## 4. Order of work

Each step is shippable and testable with curl before the next starts.

1. **Schema + people API (server only).** Tables above, migration under
   `drizzle/`, `POST /api/brain/people` (upsert by identity),
   `GET /api/brain/people`, `GET /api/brain/people/{id}`,
   `POST /api/brain/people/{id}/encounters`, `POST /api/brain/people/merge`.
   Tests in `lib/brain/*.test.ts` style for identity resolution and merge.
2. **Writers.** (a) `POST /api/ring/connect` mirrors each submission into
   `people` + `encounters` for the configured owner, keeping the JSONL and the
   email. (b) arca-connect app: after an exchange is saved and after a
   conversation summary comes back, call the people and remember APIs with the
   person link. Local JSON stays the offline cache, as it does for `Store`
   today. (c) Promises from `Conversation.Summary.promises` become
   `memory_entries` of kind `commitment` linked to the person.
3. **Memory per person.** `POST /api/brain/remember` accepts
   `people: [{id} | {handle} | {email} | {name}]` per entry and resolves them.
   Consolidation input gains the people index (id, slug, name, aliases).
   Prompt rule added to `docs/ARCA-BRAIN.md` §5 and copied to
   `lib/brain/prompt.ts`: entries that carry a person must land on that
   person's bound page; a new name gets a new `people/` page and the server
   creates the row from it. `GET /api/brain/context` and `/search` accept
   `person=`.
4. **Note-taker speakers.** `Memory.transcript.speakers[]` gains an optional
   `personId`. Web and `apps/arca` get a "who is speaker 2" picker backed by
   `GET /api/brain/people`. On assignment, the memory's action items owned by
   that speaker and the facts extracted from their lines are remembered with
   the link, and an `encounters` row (`via: meeting`, `source_ref: memory id`)
   is written. Voice matching (embedding per person, `person_identities.kind =
   voice`) is a later step and is already called out in arca-connect's v2 notes.
5. **Surfaces.** Web `/arca/people` list and person page (profile, timeline of
   places, contacts, page body, open promises). arca-connect person detail
   reads the server record when signed in. `apps/arca` people tab reuses the
   same endpoint through `BrainClient.swift`.

## 5. Not in scope

- Voice-based speaker identification. Manual assignment ships first.
- Replacing the arca-connect relay (`server/`). The Worker stays the exchange
  and inbox transport; it still stores nothing after pickup.
- Importing the user's existing address book or email history.
- Multi-owner sharing of a person (team CRM). People are owner-scoped like
  every other brain row.

## 6. Open decisions (need an answer before step 2b)

1. **Identity bridge between arca-connect and the brain.** The connect app
   today has its own `owners` (handle + token hash) on the Worker and no
   arca-app login. Cheapest path: the connect app enrolls a device token via
   `POST /api/arca/device` like `apps/arca` does, and `owner` resolves the same
   way (`lib/brain/owner.ts`). Alternative: map `handle` to an arca-app user,
   which needs a sign-in in the connect app.
2. **Owner for the public ring form.** `POST /api/ring/connect` is
   unauthenticated intake for Min only. Either keep it as a fixed owner string
   from config or retire it once the connect app covers the flow.
3. **Consent gate.** `recording_consent` is per person and latest-wins, or per
   encounter. Per person is simpler and matches arca-connect's prompt. Facts
   from a conversation must not be remembered when the person's answer is no.
4. **Who owns the slug.** Server-generated from name (proposed) vs. the model
   proposing one during consolidation. Server-generated keeps merge and edges
   deterministic.

## 7. Risks

- **Entity resolution by name.** 김철수 in a meeting and `kim-cs` from a ring
  tap are the same person only with evidence. Auto-merge on handle/email/phone,
  suggest on name, never on name alone.
- **Page rewrites dropping structure.** Already mitigated by keeping contacts
  and places in columns, not prose.
- **Prompt injection through names and bios.** Person data comes from
  strangers' phones. The consolidation prompt already treats buffer text as
  material, not instruction; the people index must get the same framing.
- **Three clients.** Web, `apps/arca`, and arca-connect all write. Steps 1 and
  3 are server-only so the contract is fixed before any client moves.
