// DB-backed coverage for docs/ARCA-PEOPLE.md §5 — identity matching,
// append-only public intake, encounters, consent, merge, page binding,
// owner promotion, and the conversation writer.
//
// Needs a disposable Postgres: PEOPLE_TEST_DATABASE_URL must point at a
// database this suite may wipe. Skipped (not failed) without it, so
// `npm run test:people` stays green on machines with no Postgres.
//
//   PEOPLE_TEST_DATABASE_URL=postgres://… \
//   node --experimental-strip-types --import ./scripts/test-alias.mjs --test lib/people/store.test.ts

import assert from "node:assert/strict";
import { after, before, beforeEach, describe, it } from "node:test";

const URL_ = process.env.PEOPLE_TEST_DATABASE_URL?.trim();
const skip = !URL_ ? "PEOPLE_TEST_DATABASE_URL not set" : false;
if (URL_) process.env.DATABASE_URL = URL_;

type Mods = {
  db: typeof import("../db/client.ts");
  schema: typeof import("../db/schema.ts");
  store: typeof import("./store.ts");
  promote: typeof import("./promote.ts");
  writers: typeof import("./writers.ts");
  bootstrap: typeof import("./schema-bootstrap.ts");
  orm: typeof import("drizzle-orm");
};
let m: Mods;
let client: NonNullable<ReturnType<Mods["db"]["db"]>>;

const OWNER = "user:00000000-0000-4000-8000-000000000001";
const USER_ID = "00000000-0000-4000-8000-000000000001";
const ORG_ID = "00000000-0000-4000-8000-0000000000aa";
const DEVICE = "device:dev-1";
const RELAY_SORA = "6f1c2b9e-1111-4222-8333-944455556666";

async function wipe() {
  await client.execute(m.orm.sql.raw(`
    truncate memory_entry_people, encounters, person_identities, connect_handles,
             commitment_nodes, commitments, memory_pages, memory_views, memory_runs, memory_entries,
             people, devices, users, organizations restart identity cascade
  `));
  await client.insert(m.schema.organizations).values({ id: ORG_ID, name: "t" });
  await client.insert(m.schema.users).values({ id: USER_ID, email: "me@thezonebio.com", organizationId: ORG_ID });
}

const tx = <T>(fn: (t: Parameters<Parameters<typeof client.transaction>[0]>[0]) => Promise<T>) => client.transaction(fn);

describe("people store (Postgres)", { skip }, () => {
  before(async () => {
    m = {
      db: await import("../db/client.ts"),
      schema: await import("../db/schema.ts"),
      store: await import("./store.ts"),
      promote: await import("./promote.ts"),
      writers: await import("./writers.ts"),
      bootstrap: await import("./schema-bootstrap.ts"),
      orm: await import("drizzle-orm"),
    };
    client = m.db.db()!;
    await m.bootstrap.ensurePeopleSchema();
  });
  beforeEach(wipe);
  after(async () => {
    // postgres.js keeps the process alive until the pool ends.
    const raw = (client as unknown as { $client: { end: () => Promise<void> } }).$client;
    await raw.end();
  });

  describe("bootstrap", () => {
    it("is idempotent on an already-migrated database", async () => {
      for (const s of m.bootstrap.PEOPLE_SCHEMA_STATEMENTS) await client.execute(m.orm.sql.raw(s));
    });
  });

  describe("upsertPerson", () => {
    it("matches the same person by any identity, not by name", async () => {
      const a = await tx((t) => m.store.upsertPerson(t, OWNER, { name: "Sora Lee", emails: ["sora@voyager.vc"] }, "trusted"));
      assert.equal(a.created, true);
      assert.equal(a.person.slug, "people/sora-lee");

      const b = await tx((t) =>
        m.store.upsertPerson(t, OWNER, { name: "Sora Lee", emails: ["SORA@voyager.vc"], phones: ["010-1234-5678"] }, "trusted"),
      );
      assert.equal(b.created, false);
      assert.equal(b.person.id, a.person.id);
      assert.deepEqual(b.person.phones, ["821012345678"]);
      assert.equal(b.person.slug, "people/sora-lee", "a match never re-slugs");

      const c = await tx((t) => m.store.upsertPerson(t, OWNER, { name: "Sora Lee" }, "trusted"));
      assert.equal(c.created, true, "a bare name never auto-matches");
      assert.equal(c.person.slug, "people/sora-lee-2");
      assert.deepEqual(c.suggestions.map((s) => s.personId), [a.person.id]);
    });

    it("prefers the relay owner id over a renamed handle", async () => {
      const a = await tx((t) => m.store.upsertPerson(t, OWNER, { name: "Sora", arcaOwner: RELAY_SORA, handle: "sora" }, "trusted"));
      const b = await tx((t) => m.store.upsertPerson(t, OWNER, { name: "Sora", arcaOwner: RELAY_SORA, handle: "sora-vc" }, "trusted"));
      assert.equal(b.person.id, a.person.id);
      const ids = await client.select().from(m.schema.personIdentities).where(m.orm.eq(m.schema.personIdentities.personId, a.person.id));
      assert.deepEqual(ids.map((i) => `${i.kind}:${i.value}`).sort(), [`arca_owner:${RELAY_SORA}`, "handle:sora", "handle:sora-vc"]);
    });

    it("reports, but does not merge, two rows that both match", async () => {
      const a = await tx((t) => m.store.upsertPerson(t, OWNER, { name: "A", emails: ["a@x.io"] }, "trusted"));
      const b = await tx((t) => m.store.upsertPerson(t, OWNER, { name: "B", phones: ["010-1111-2222"] }, "trusted"));
      const c = await tx((t) => m.store.upsertPerson(t, OWNER, { name: "A", emails: ["a@x.io"], phones: ["010-1111-2222"] }, "trusted"));
      assert.equal(c.person.id, a.person.id);
      assert.deepEqual(c.conflicts, [b.person.id]);
    });

    it("never lets a page slug consolidation wrote be taken by a new row", async () => {
      await client.insert(m.schema.memoryPages).values({ owner: OWNER, slug: "people/kim-cs", title: "김철수", summary: "s", body: "b" });
      const r = await tx((t) => m.store.upsertPerson(t, OWNER, { name: "Kim CS" }, "trusted"));
      assert.equal(r.person.slug, "people/kim-cs-2");
    });
  });

  describe("public intake (§5.3)", () => {
    it("appends contacts and never overwrites card fields or consent", async () => {
      const a = await tx((t) =>
        m.store.upsertPerson(t, OWNER, { name: "Sora Lee", company: "Voyager", emails: ["sora@voyager.vc"] }, "trusted"),
      );
      await tx((t) =>
        m.store.addEncounter(t, OWNER, a.person.id, { at: new Date("2026-11-01"), via: "ring", source: "connect", recordingConsent: false }),
      );
      const b = await tx((t) =>
        m.store.upsertPerson(t, OWNER, { name: "Attacker", company: "Evil", emails: ["sora@voyager.vc", "extra@x.io"] }, "public"),
      );
      assert.equal(b.person.id, a.person.id);
      assert.equal(b.person.name, "Sora Lee");
      assert.equal(b.person.company, "Voyager");
      assert.equal(b.person.recordingConsent, false);
      assert.deepEqual(b.person.emails, ["sora@voyager.vc", "extra@x.io"]);
    });

    it("ringWebIntake writes to the ring owner's account, idempotently", async () => {
      const input = { id: "ring-1", name: "Jiwoo", email: "jiwoo@toss.im", occurredAt: "2026-11-05T03:00:00Z", location: { label: "SoMa" } };
      assert.equal(await m.writers.ringWebIntake(input, "ME@thezonebio.com"), true);
      assert.equal(await m.writers.ringWebIntake(input, "me@thezonebio.com"), true);
      const list = (await m.store.listPeople(client, OWNER)).people;
      assert.equal(list.length, 1);
      assert.equal(list[0].encounterCount, 1, "same ring id is one encounter");
      assert.equal(list[0].lastPlace, "SoMa");
      assert.equal(list[0].recordingConsent, null);
    });

    it("ringWebIntake records nothing without an owner account", async () => {
      const input = { id: "ring-2", name: "X", email: "x@x.io", occurredAt: "2026-11-05T03:00:00Z" };
      assert.equal(await m.writers.ringWebIntake(input, "nobody@example.com"), false);
      assert.equal((await client.select().from(m.schema.people)).length, 0);
    });
  });

  describe("encounters and consent (§5.1)", () => {
    it("dedupes replays and rolls up the latest answer", async () => {
      const { person } = await tx((t) => m.store.upsertPerson(t, OWNER, { name: "Sora" }, "trusted"));
      const e1 = await tx((t) =>
        m.store.addEncounter(t, OWNER, person.id, { at: new Date("2026-11-01"), via: "ring", source: "connect", sourceRef: "x1", recordingConsent: true }),
      );
      const e1b = await tx((t) =>
        m.store.addEncounter(t, OWNER, person.id, { at: new Date("2026-11-01"), via: "ring", source: "connect", sourceRef: "x1", recordingConsent: true }),
      );
      assert.equal(e1.created, true);
      assert.equal(e1b.created, false);
      assert.equal(e1b.encounter.id, e1.encounter.id);
      await tx((t) =>
        m.store.addEncounter(t, OWNER, person.id, { at: new Date("2026-11-03"), via: "ring", source: "connect", sourceRef: "x2", recordingConsent: false }),
      );
      await tx((t) => m.store.addEncounter(t, OWNER, person.id, { at: new Date("2026-11-04"), via: "meeting", source: "meeting" }));
      const live = await m.store.resolveLive(client, OWNER, person.id);
      assert.equal(live?.encounterCount, 3);
      assert.equal(live?.recordingConsent, false);
      assert.equal(live?.firstMetAt?.toISOString(), "2026-11-01T00:00:00.000Z");
    });

    it("rejects an unknown via or source", async () => {
      const { person } = await tx((t) => m.store.upsertPerson(t, OWNER, { name: "Sora" }, "trusted"));
      await assert.rejects(
        tx((t) => m.store.addEncounter(t, OWNER, person.id, { at: new Date(), via: "telepathy", source: "connect" })),
        /unknown via/,
      );
      await assert.rejects(
        tx((t) => m.store.addEncounter(t, OWNER, person.id, { at: new Date(), via: "ring", source: "carrier-pigeon" })),
        /unknown source/,
      );
    });
  });

  describe("recordConversation", () => {
    async function sora(consent: boolean | null) {
      const { person } = await tx((t) => m.store.upsertPerson(t, OWNER, { name: "Sora", arcaOwner: RELAY_SORA }, "trusted"));
      if (consent !== null) {
        await tx((t) =>
          m.store.addEncounter(t, OWNER, person.id, { at: new Date("2026-11-01"), via: "ring", source: "connect", sourceRef: "ex-1", recordingConsent: consent }),
        );
      }
      return person;
    }
    const convo = {
      conversationId: "c-1",
      startedAt: new Date("2026-11-05T05:00:00Z"),
      place: "YC dinner",
      title: "Seed round",
      topics: ["pricing", "hiring"],
      promises: [
        { who: "me" as const, what: "Send the deck", when: "Friday" },
        { who: "them" as const, what: "Intro to Jiwoo" },
      ],
      about: { role: "Partner at Voyager", interests: ["devtools"], howMet: "YC dinner" },
      recordingConsent: null,
    };

    it("files facts, 'them' promises and 'me' commitments under the person", async () => {
      const person = await sora(true);
      const r = await tx((t) => m.writers.recordConversation(t, OWNER, USER_ID, person.id, convo));
      assert.equal(r.blockedByConsent, false);
      assert.equal(r.remembered, 5);
      assert.equal(r.commitmentIds.length, 1);
      const detail = await m.store.personDetail(client, OWNER, person.id, USER_ID);
      assert.equal(detail!.entries.length, 5);
      assert.ok(detail!.entries.some((e) => e.text.includes("Intro to Jiwoo")));
      assert.equal(detail!.commitments.proposed.length, 1);
      assert.equal(detail!.commitments.proposed[0].title, "Send the deck");
      assert.equal(detail!.encounters.length, 2);
    });

    it("is idempotent on conversationId", async () => {
      const person = await sora(true);
      await tx((t) => m.writers.recordConversation(t, OWNER, USER_ID, person.id, convo));
      const again = await tx((t) => m.writers.recordConversation(t, OWNER, USER_ID, person.id, convo));
      assert.equal(again.remembered, 0);
      const rows = await client.select().from(m.schema.commitments);
      assert.equal(rows.length, 1);
      const encounterRows = await client.select().from(m.schema.encounters);
      assert.equal(encounterRows.length, 2);
    });

    it("keeps only the encounter when the person said no", async () => {
      const person = await sora(false);
      const r = await tx((t) => m.writers.recordConversation(t, OWNER, USER_ID, person.id, convo));
      assert.equal(r.blockedByConsent, true);
      assert.equal((await client.select().from(m.schema.memoryEntries)).length, 0);
      assert.equal((await client.select().from(m.schema.commitments)).length, 0);
      assert.equal((await client.select().from(m.schema.encounters)).length, 2);
    });

    it("a 'no' given at this conversation applies to it", async () => {
      const person = await sora(true);
      const r = await tx((t) => m.writers.recordConversation(t, OWNER, USER_ID, person.id, { ...convo, recordingConsent: false }));
      assert.equal(r.blockedByConsent, true);
      assert.equal((await m.store.resolveLive(client, OWNER, person.id))?.recordingConsent, false);
    });

    it("keeps 'me' promises as memory for a device-only owner", async () => {
      const { person } = await tx((t) => m.store.upsertPerson(t, DEVICE, { name: "Sora" }, "trusted"));
      const r = await tx((t) => m.writers.recordConversation(t, DEVICE, null, person.id, convo));
      assert.equal(r.commitmentIds.length, 0);
      const kinds = (await client.select().from(m.schema.memoryEntries)).map((e) => e.kind);
      assert.ok(kinds.includes("commitment"));
    });
  });

  describe("merge (§5.4)", () => {
    it("moves everything, keeps the loser row, and merges pages", async () => {
      const a = (await tx((t) => m.store.upsertPerson(t, OWNER, { name: "김철수", emails: ["cs@toss.im"] }, "trusted"))).person;
      const b = (await tx((t) => m.store.upsertPerson(t, OWNER, { name: "CS Kim", phones: ["010-2222-3333"] }, "trusted"))).person;
      await tx((t) => m.store.addEncounter(t, OWNER, a.id, { at: new Date("2026-11-01"), via: "ring", source: "connect", sourceRef: "e-a" }));
      await tx((t) => m.store.addEncounter(t, OWNER, b.id, { at: new Date("2026-11-02"), via: "meeting", source: "meeting", sourceRef: "e-b" }));
      await client.insert(m.schema.memoryPages).values([
        { owner: OWNER, slug: a.slug, title: "김철수", summary: "Toss 디자이너.", body: "- 모션", personId: a.id },
        { owner: OWNER, slug: b.slug, title: "CS Kim", summary: "Met at YC.", body: "- likes coffee", personId: b.id },
        { owner: OWNER, slug: "arcs/2026-11-02-yc", title: "YC", summary: "s", body: `→ ${b.slug} 만남`, edges: [b.slug] },
      ]);
      const [entry] = await client.insert(m.schema.memoryEntries).values({ owner: OWNER, text: "CS likes coffee" }).returning();
      await m.store.linkEntry(client, entry.id, [b.id]);
      const [commitment] = await client
        .insert(m.schema.commitments)
        .values({ userId: USER_ID, title: "t", outcome: "o", personId: b.id })
        .returning();

      const r = await tx((t) => m.store.mergePeople(t, OWNER, a.id, b.id, USER_ID));
      assert.equal(r.winner.id, a.id);
      assert.equal(r.winner.encounterCount, 2);
      assert.deepEqual(r.winner.phones, ["821022223333"]);

      // Loser row kept, and old links resolve to the winner.
      assert.equal((await m.store.resolveLive(client, OWNER, b.id))?.id, a.id);
      // Identities, entry link, commitment all moved.
      assert.ok((await m.store.findByIdentities(client, OWNER, { phones: ["01022223333"] }))[0].id === a.id);
      const detail = await m.store.personDetail(client, OWNER, b.id, USER_ID);
      assert.ok(detail!.entries.some((e) => e.text === "CS likes coffee"));
      assert.ok(detail!.entries.some((e) => e.text.includes("같은 사람")), "merge leaves a rebuild entry");
      assert.equal(detail!.commitments.proposed[0].id, commitment.id);
      // Page content carried, loser page gone, references repointed.
      assert.match(detail!.page!.body, /likes coffee/);
      assert.match(detail!.page!.body, /merged from people\/cs-kim/);
      const pages = await client.select().from(m.schema.memoryPages).where(m.orm.eq(m.schema.memoryPages.owner, OWNER));
      assert.equal(pages.some((p) => p.slug === b.slug), false);
      const arc = pages.find((p) => p.slug === "arcs/2026-11-02-yc")!;
      assert.deepEqual(arc.edges, [a.slug]);
      assert.match(arc.body, new RegExp(`→ ${a.slug} 만남`));
    });

    it("refuses to merge a person into themself", async () => {
      const a = (await tx((t) => m.store.upsertPerson(t, OWNER, { name: "A" }, "trusted"))).person;
      await assert.rejects(tx((t) => m.store.mergePeople(t, OWNER, a.id, a.id, USER_ID)), /themself/);
    });

    it("adopts the loser's page when the winner has none", async () => {
      const a = (await tx((t) => m.store.upsertPerson(t, OWNER, { name: "Alpha" }, "trusted"))).person;
      const b = (await tx((t) => m.store.upsertPerson(t, OWNER, { name: "Beta" }, "trusted"))).person;
      await client.insert(m.schema.memoryPages).values({ owner: OWNER, slug: b.slug, title: "Beta", summary: "s", body: "- b", personId: b.id });
      await tx((t) => m.store.mergePeople(t, OWNER, a.id, b.id, USER_ID));
      const detail = await m.store.personDetail(client, OWNER, a.id, USER_ID);
      assert.equal(detail!.page?.slug, a.slug);
      assert.match(detail!.page!.body, /- b/);
    });
  });

  describe("bindPage (§5.2)", () => {
    it("binds an unbound page and the person adopts its slug", async () => {
      await client.insert(m.schema.memoryPages).values({ owner: OWNER, slug: "people/kim-cs", title: "김철수", summary: "s", body: "b" });
      const p = (await tx((t) => m.store.upsertPerson(t, OWNER, { name: "Chulsoo Kim", emails: ["cs@x.io"] }, "trusted"))).person;
      const bound = await tx((t) => m.store.bindPage(t, OWNER, p.id, "people/kim-cs"));
      assert.equal(bound.slug, "people/kim-cs");
      assert.equal((await m.store.unboundPeoplePages(client, OWNER)).length, 0);
    });

    it("merges into the person's page when they already have one", async () => {
      const p = (await tx((t) => m.store.upsertPerson(t, OWNER, { name: "Sora" }, "trusted"))).person;
      await client.insert(m.schema.memoryPages).values([
        { owner: OWNER, slug: p.slug, title: "Sora", summary: "s", body: "- one", personId: p.id },
        { owner: OWNER, slug: "people/소라", title: "소라", summary: "s2", body: "- two" },
      ]);
      await tx((t) => m.store.bindPage(t, OWNER, p.id, "people/소라"));
      const d = await m.store.personDetail(client, OWNER, p.id, null);
      assert.equal(d!.page?.slug, p.slug);
      assert.match(d!.page!.body, /- two/);
    });

    it("refuses a page bound to someone else", async () => {
      const a = (await tx((t) => m.store.upsertPerson(t, OWNER, { name: "A" }, "trusted"))).person;
      const b = (await tx((t) => m.store.upsertPerson(t, OWNER, { name: "B" }, "trusted"))).person;
      await client.insert(m.schema.memoryPages).values({ owner: OWNER, slug: a.slug, title: "A", summary: "s", body: "b", personId: a.id });
      await assert.rejects(tx((t) => m.store.bindPage(t, OWNER, b.id, a.slug)), /another person/);
    });
  });

  describe("owner promotion (§5.6)", () => {
    async function seedViews(owner: string, text: string) {
      await client.insert(m.schema.memoryViews).values(
        ["essentials", "threads", "recent"].map((name) => ({ owner, name, body: `${text} ${name}` })),
      );
    }

    it("survives colliding views, slugs, identities and pages", async () => {
      // Account side: Sora (by email) with a page, Kim (no identity) with a page, views.
      const accSora = (await tx((t) => m.store.upsertPerson(t, OWNER, { name: "Sora", emails: ["sora@v.vc"] }, "trusted"))).person;
      const accKim = (await tx((t) => m.store.upsertPerson(t, OWNER, { name: "Kim" }, "trusted"))).person;
      await client.insert(m.schema.memoryPages).values([
        { owner: OWNER, slug: accSora.slug, title: "Sora", summary: "acc", body: "- acc sora", personId: accSora.id },
        { owner: OWNER, slug: accKim.slug, title: "Kim", summary: "acc", body: "- acc kim", personId: accKim.id },
        { owner: OWNER, slug: "objects/notion", title: "Notion", summary: "acc", body: "- acc notion" },
      ]);
      await seedViews(OWNER, "acc");
      await client.insert(m.schema.connectHandles).values({ owner: OWNER, handle: "min", relayOwnerId: RELAY_SORA });

      // Device side: same Sora (same email) with a page, a DIFFERENT Kim, a
      // clashing plain page, views, a handle pairing, an entry, an encounter.
      const devSora = (await tx((t) => m.store.upsertPerson(t, DEVICE, { name: "소라", emails: ["Sora@v.vc"] }, "trusted"))).person;
      const devKim = (await tx((t) => m.store.upsertPerson(t, DEVICE, { name: "Kim", phones: ["010-5555-6666"] }, "trusted"))).person;
      await tx((t) => m.store.addEncounter(t, DEVICE, devSora.id, { at: new Date("2026-11-03"), via: "ring", source: "connect", sourceRef: "d1" }));
      await client.insert(m.schema.memoryPages).values([
        { owner: DEVICE, slug: devSora.slug, title: "소라", summary: "dev", body: "- dev sora", personId: devSora.id },
        { owner: DEVICE, slug: devKim.slug, title: "Kim", summary: "dev", body: "- dev kim", personId: devKim.id },
        { owner: DEVICE, slug: "objects/notion", title: "Notion", summary: "dev", body: `- dev notion → ${devKim.slug}`, edges: [devKim.slug] },
      ]);
      await seedViews(DEVICE, "dev");
      await client.insert(m.schema.connectHandles).values({ owner: DEVICE, handle: "min", relayOwnerId: RELAY_SORA });
      const [entry] = await client.insert(m.schema.memoryEntries).values({ owner: DEVICE, text: "dev fact" }).returning();
      await m.store.linkEntry(client, entry.id, [devSora.id]);

      const r = await m.promote.promoteOwner(client, DEVICE, OWNER, USER_ID);
      assert.equal(r.peopleMerged, 1, "Sora shares an email");
      assert.equal(r.peopleResluged, 1, "the two Kims are different people");
      assert.equal(r.moved, true);

      const leftover = await client.execute<{ n: string }>(m.orm.sql`
        select (select count(*) from people where owner = ${DEVICE})
             + (select count(*) from memory_pages where owner = ${DEVICE})
             + (select count(*) from memory_views where owner = ${DEVICE})
             + (select count(*) from memory_entries where owner = ${DEVICE})
             + (select count(*) from encounters where owner = ${DEVICE})
             + (select count(*) from person_identities where owner = ${DEVICE})
             + (select count(*) from connect_handles where owner = ${DEVICE}) as n`);
      assert.equal(Number(leftover[0].n), 0, "nothing left under the device owner");

      const views = await client.select().from(m.schema.memoryViews).where(m.orm.eq(m.schema.memoryViews.owner, OWNER));
      assert.deepEqual(views.map((v) => v.body).sort(), ["acc essentials", "acc recent", "acc threads"]);

      const sora = await m.store.personDetail(client, OWNER, devSora.id, USER_ID);
      assert.equal(sora!.person.id, accSora.id);
      assert.match(sora!.page!.body, /dev sora/);
      assert.ok(sora!.entries.some((e) => e.text === "dev fact"));
      assert.equal(sora!.encounters.length, 1);

      const kims = (await m.store.listPeople(client, OWNER)).people.filter((p) => p.name === "Kim");
      assert.equal(kims.length, 2);
      const movedKim = kims.find((k) => k.id === devKim.id)!;
      assert.equal(movedKim.slug, "people/kim-2");
      const movedKimDetail = await m.store.personDetail(client, OWNER, devKim.id, USER_ID);
      assert.equal(movedKimDetail!.page?.slug, "people/kim-2");
      assert.match(movedKimDetail!.page!.body, /dev kim/);

      const notion = (await client.select().from(m.schema.memoryPages).where(m.orm.eq(m.schema.memoryPages.owner, OWNER)))
        .find((p) => p.slug === "objects/notion")!;
      assert.match(notion.body, /acc notion/);
      assert.match(notion.body, /dev notion → people\/kim-2/, "device page refs follow the re-slug");
      assert.deepEqual(notion.edges, ["people/kim-2"]);

      const handles = await client.select().from(m.schema.connectHandles);
      assert.equal(handles.length, 1);

      const promoteEntry = await client.execute<{ n: string }>(
        m.orm.sql`select count(*) as n from memory_entries where owner = ${OWNER} and source_ref = ${`promote:${DEVICE}`}`,
      );
      assert.equal(Number(promoteEntry[0].n), 1);
    });

    it("is a no-op the second time", async () => {
      await tx((t) => m.store.upsertPerson(t, DEVICE, { name: "Sora", emails: ["s@v.vc"] }, "trusted"));
      await m.promote.promoteOwner(client, DEVICE, OWNER, USER_ID);
      const before = (await client.select().from(m.schema.memoryEntries)).length;
      const again = await m.promote.promoteOwner(client, DEVICE, OWNER, USER_ID);
      assert.equal(again.moved, false);
      assert.equal((await client.select().from(m.schema.memoryEntries)).length, before);
    });

    it("claimDevice runs promotion", async () => {
      await tx((t) => m.store.upsertPerson(t, "device:dev-claim", { name: "Jiwoo", emails: ["j@toss.im"] }, "trusted"));
      const { claimDevice } = await import("../arca/identity.ts");
      await claimDevice("dev-claim", USER_ID, ORG_ID);
      const list = (await m.store.listPeople(client, OWNER)).people;
      assert.deepEqual(list.map((p) => p.name), ["Jiwoo"]);
    });
  });

  describe("consolidation (§5.7)", () => {
    /** Stands in for the model: records the prompt, returns a fixed tool call. */
    function fakeModel(input: unknown) {
      const seen: { system?: string; user?: string } = {};
      const client = {
        messages: {
          create: async (req: { system: string; messages: { content: string }[] }) => {
            seen.system = req.system;
            seen.user = req.messages[0].content;
            return { stop_reason: "tool_use", content: [{ type: "tool_use", name: "write_memory", input }] };
          },
        },
      };
      return { client, seen };
    }

    it("sees people and links, keeps bindings, refuses bound deletes", async () => {
      const kim = (await tx((t) => m.store.upsertPerson(t, OWNER, { name: "김철수", emails: ["cs@toss.im"] }, "trusted"))).person;
      const sora = (await tx((t) => m.store.upsertPerson(t, OWNER, { name: "Sora" }, "trusted"))).person;
      await client.insert(m.schema.memoryPages).values({ owner: OWNER, slug: kim.slug, title: "김철수", summary: "s", body: "- old", personId: kim.id });
      const [e] = await client.insert(m.schema.memoryEntries).values({ owner: OWNER, text: "CS가 모션 레퍼런스를 원함", source: "meeting" }).returning();
      await m.store.linkEntry(client, e.id, [kim.id]);

      const { client: model, seen } = fakeModel({
        pages: [
          { slug: kim.slug, title: "김철수", summary: "Toss 디자이너", body: "- 모션 레퍼런스 원함", edges: [] },
          { slug: sora.slug, title: "Sora", summary: "VC", body: "- first page", edges: [] },
          { slug: "people/heard-of", title: "Heard Of", summary: "s", body: "- b", edges: [] },
        ],
        views: { recent: "r" },
        delete_slugs: [kim.slug],
      });
      const { consolidateOwnerNow } = await import("../brain/consolidate.ts");
      const r = await consolidateOwnerNow(client, model as never, OWNER);
      assert.equal(r.ok, true, r.error);
      assert.match(r.error ?? "", /refused to delete bound person page/);

      assert.match(seen.system!, /사람 페이지는 사람 인덱스를 따른다/);
      assert.match(seen.user!, /## 사람 인덱스\n- people\/김철수 — 김철수/);
      assert.match(seen.user!, /CS가 모션 레퍼런스를 원함 \{사람: people\/김철수\}/);

      const pages = await client.select().from(m.schema.memoryPages).where(m.orm.eq(m.schema.memoryPages.owner, OWNER));
      const by = new Map(pages.map((p) => [p.slug, p]));
      assert.equal(by.get(kim.slug)?.personId, kim.id, "rewrite keeps the binding, delete was refused");
      assert.equal(by.get(kim.slug)?.body, "- 모션 레퍼런스 원함");
      assert.equal(by.get(sora.slug)?.personId, sora.id, "a met person's first page is created bound");
      assert.equal(by.get("people/heard-of")?.personId, null, "a prose name stays unbound");
      assert.equal((await client.select().from(m.schema.people)).length, 2, "consolidation never creates people");
    });
  });

  describe("review fixes", () => {
    it("rollups serialize: concurrent encounters count every row", async () => {
      const { person } = await tx((t) => m.store.upsertPerson(t, OWNER, { name: "Sora" }, "trusted"));
      // Separate connections, as separate serverless instances would use;
      // the app pool's single connection would serialize them by itself.
      const postgres = (await import("postgres")).default;
      const { drizzle } = await import("drizzle-orm/postgres-js");
      const conns = Array.from({ length: 8 }, () => postgres(URL_!, { prepare: false, max: 1 }));
      try {
        await Promise.all(
          conns.map((c, i) =>
            drizzle(c, { schema: m.schema }).transaction(async (t) => {
              await t.execute(m.orm.sql`select pg_sleep(0.05)`);
              return m.store.addEncounter(t as never, OWNER, person.id, {
                at: new Date(Date.UTC(2026, 10, 1 + i)),
                via: "ring",
                source: "connect",
                sourceRef: `c-${i}`,
                recordingConsent: i === 7 ? false : true,
              });
            }),
          ),
        );
      } finally {
        await Promise.all(conns.map((c) => c.end()));
      }
      const live = await m.store.resolveLive(client, OWNER, person.id);
      assert.equal(live?.encounterCount, 8);
      assert.equal(live?.recordingConsent, false, "the latest answer wins");
    });

    it("patch refuses a contact that identifies someone else", async () => {
      const a = (await tx((t) => m.store.upsertPerson(t, OWNER, { name: "A", emails: ["a@x.io"] }, "trusted"))).person;
      const b = (await tx((t) => m.store.upsertPerson(t, OWNER, { name: "B" }, "trusted"))).person;
      await assert.rejects(tx((t) => m.store.patchPerson(t, OWNER, b.id, { emails: ["a@x.io"] })), /belongs to another person/);
      const bAfter = await m.store.resolveLive(client, OWNER, b.id);
      assert.deepEqual(bAfter?.emails, [], "nothing was written");
      assert.equal((await m.store.findByIdentities(client, OWNER, { emails: ["a@x.io"] }))[0].id, a.id);
    });

    it("search runs in SQL across every row and pages", async () => {
      for (let i = 0; i < 5; i++) await tx((t) => m.store.upsertPerson(t, OWNER, { name: `Filler ${i}` }, "trusted"));
      await tx((t) => m.store.upsertPerson(t, OWNER, { name: "Needle", emails: ["needle@hay.io"] }, "trusted"));
      const first = await m.store.listPeople(client, OWNER, undefined, 0, 2);
      assert.equal(first.people.length, 2);
      assert.equal(first.nextOffset, 2);
      const byEmail = await m.store.listPeople(client, OWNER, "HAY.IO", 0, 2);
      assert.deepEqual(byEmail.people.map((p) => p.name), ["Needle"]);
      assert.equal(byEmail.nextOffset, null);
      const literal = await m.store.listPeople(client, OWNER, "%", 0, 50);
      assert.equal(literal.people.length, 0, "% is matched literally, not as a wildcard");
    });

    it("the owner's own card never becomes a person", async () => {
      await client.insert(m.schema.connectHandles).values({ owner: OWNER, handle: "min", relayOwnerId: RELAY_SORA });
      await assert.rejects(tx((t) => m.store.upsertPerson(t, OWNER, { name: "Min", handle: "min" }, "trusted")), /that card is yours/);
      await assert.rejects(tx((t) => m.store.upsertPerson(t, OWNER, { name: "Min", arcaOwner: RELAY_SORA }, "trusted")), /that card is yours/);
    });

    it("concurrent same-name creates each get their own slug", async () => {
      // The app's pool has one connection (lib/db/client.ts), which would run
      // these one after another. Production is many serverless instances, so
      // race them on separate connections the way those instances would.
      const postgres = (await import("postgres")).default;
      const { drizzle } = await import("drizzle-orm/postgres-js");
      const conns = Array.from({ length: 6 }, () => postgres(URL_!, { prepare: false, max: 1 }));
      try {
        const dbs = conns.map((c) => drizzle(c, { schema: m.schema }));
        const rows = await Promise.all(
          dbs.map((d) => d.transaction(async (t) => {
            // Hold every transaction open until all have started, so their
            // slug reads overlap instead of finishing one by one.
            await t.execute(m.orm.sql`select pg_sleep(0.05)`);
            return m.store.upsertPerson(t as never, OWNER, { name: "Kim" }, "trusted");
          })),
        );
        const slugs = rows.map((r) => r.person.slug).sort();
        assert.equal(new Set(slugs).size, 6, `duplicate slugs: ${slugs}`);
        assert.ok(slugs.includes("people/kim"));
      } finally {
        await Promise.all(conns.map((c) => c.end()));
      }
    });

    it("promotion survives a page already named like a staging slug", async () => {
      await client.insert(m.schema.memoryPages).values([
        { owner: OWNER, slug: "objects/foo", title: "F", summary: "acc", body: "- acc" },
        { owner: OWNER, slug: "objects/foo-merging-1", title: "F1", summary: "taken", body: "- unrelated" },
        { owner: DEVICE, slug: "objects/foo", title: "F", summary: "dev", body: "- dev" },
      ]);
      const r = await m.promote.promoteOwner(client, DEVICE, OWNER, USER_ID);
      assert.equal(r.pagesMerged, 1);
      const pages = await client.select().from(m.schema.memoryPages).where(m.orm.eq(m.schema.memoryPages.owner, OWNER));
      const by = new Map(pages.map((p) => [p.slug, p]));
      assert.match(by.get("objects/foo")!.body, /- dev/);
      assert.equal(by.get("objects/foo-merging-1")!.body, "- unrelated", "the unrelated page is untouched");
    });

    it("a page-only promotion still queues a rebuild", async () => {
      await client.insert(m.schema.memoryPages).values([
        { owner: OWNER, slug: "objects/notion", title: "N", summary: "acc", body: "- acc" },
        { owner: DEVICE, slug: "objects/notion", title: "N", summary: "dev", body: "- dev" },
      ]);
      const r = await m.promote.promoteOwner(client, DEVICE, OWNER, USER_ID);
      assert.equal(r.pagesMerged, 1);
      assert.equal(r.moved, true);
    });
  });

  describe("patchPerson", () => {
    it("keeps the identity index in step with edited contacts", async () => {
      const p = (await tx((t) => m.store.upsertPerson(t, OWNER, { name: "Sora", emails: ["old@v.vc"] }, "trusted"))).person;
      await tx((t) => m.store.patchPerson(t, OWNER, p.id, { emails: ["new@v.vc"], name: "Sora Lee" }));
      assert.equal((await m.store.findByIdentities(client, OWNER, { emails: ["old@v.vc"] })).length, 0);
      const found = await m.store.findByIdentities(client, OWNER, { emails: ["new@v.vc"] });
      assert.equal(found[0].id, p.id);
      assert.equal(found[0].name, "Sora Lee");
      assert.equal(found[0].slug, p.slug, "slug is frozen on rename");
    });
  });
});
