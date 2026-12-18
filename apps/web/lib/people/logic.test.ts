// node --experimental-strip-types --test lib/people/logic.test.ts
// Pure-logic coverage for docs/ARCA-PEOPLE.md §4–§5 — no database.

import assert from "node:assert/strict";
import { describe, it } from "node:test";

import {
  blockedByConsent,
  commitmentBucket,
  guardBoundDeletes,
  identitiesOf,
  mergeIntake,
  mergePageContent,
  nameKey,
  normalizeEmail,
  normalizeHandle,
  normalizePhone,
  renderPeopleIndex,
  rewriteEdges,
  rewriteSlugRefs,
  rollupEncounters,
  slugSegment,
  uniquePersonSlug,
  type PersonFields,
} from "./logic.ts";

const base: PersonFields = {
  name: "Sora Lee",
  company: "Voyager",
  role: "Partner",
  bio: null,
  photoUrl: null,
  avatar: null,
  emails: ["sora@voyager.vc"],
  phones: [],
  links: [],
  socials: null,
};

describe("identity normalization", () => {
  it("folds email case and rejects junk", () => {
    assert.equal(normalizeEmail("  Sora@Voyager.VC "), "sora@voyager.vc");
    assert.equal(normalizeEmail("not-an-email"), null);
    assert.equal(normalizeEmail(""), null);
  });

  it("treats a Korean local number and its +82 form as one phone", () => {
    assert.equal(normalizePhone("010-1234-5678"), "821012345678");
    assert.equal(normalizePhone("+82 10-1234-5678"), "821012345678");
    assert.equal(normalizePhone("+1 (415) 555-0100"), "14155550100");
  });

  it("rejects free text that merely contains a number", () => {
    assert.equal(normalizePhone("call 010-1234-5678"), null);
    assert.equal(normalizePhone("010-1234-5678 ext. 12"), null);
    assert.equal(normalizePhone("(02) 123.4567"), "8221234567");
  });

  it("rejects phones too short to identify anyone", () => {
    assert.equal(normalizePhone("12345"), null);
    assert.equal(normalizePhone(null), null);
  });

  it("uses arca-connect's handle grammar", () => {
    assert.equal(normalizeHandle("Jiwoo"), "jiwoo");
    assert.equal(normalizeHandle("-bad"), null);
    assert.equal(normalizeHandle("a".repeat(33)), null);
  });

  it("returns identities in match-priority order without duplicates", () => {
    const ids = identitiesOf({
      arcaOwner: "6F1C2B9E-1111-4222-8333-944455556666",
      handle: "sora",
      emails: ["Sora@voyager.vc", "sora@voyager.vc"],
      phones: ["010-1234-5678", "+82 10 1234 5678"],
    });
    assert.deepEqual(ids, [
      { kind: "arca_owner", value: "6f1c2b9e-1111-4222-8333-944455556666" },
      { kind: "handle", value: "sora" },
      { kind: "email", value: "sora@voyager.vc" },
      { kind: "phone", value: "821012345678" },
    ]);
  });

  it("drops a malformed relay owner id", () => {
    assert.deepEqual(identitiesOf({ arcaOwner: "owner-1" }), []);
  });
});

describe("slugs", () => {
  it("keeps Korean and folds punctuation", () => {
    assert.equal(slugSegment("김철수"), "김철수");
    assert.equal(slugSegment("Kim C.S."), "kim-c-s");
    assert.equal(slugSegment("  Jiwoo   Kim "), "jiwoo-kim");
  });

  it("falls back when a name has no slug characters", () => {
    assert.equal(slugSegment("🙂"), "person");
  });

  it("suffixes until free, counting page slugs as taken", () => {
    const taken = new Set(["people/kim-cs", "people/kim-cs-2"]);
    assert.equal(uniquePersonSlug("Kim CS", taken), "people/kim-cs-3");
    assert.equal(uniquePersonSlug("Sora", taken), "people/sora");
  });

  it("keeps even the largest suffix inside the 80-char slug limit", () => {
    const base = uniquePersonSlug("x".repeat(200), new Set());
    // Occupy base, -2 … -9998 so the helper must reach its last candidate.
    const taken = new Set([base, ...Array.from({ length: 9_997 }, (_, i) => `${base}-${i + 2}`)]);
    const last = uniquePersonSlug("x".repeat(200), taken);
    assert.equal(last, `${base}-9999`);
    assert.ok(last.length <= 80, `slug too long: ${last.length}`);
    taken.add(last);
    assert.throws(() => uniquePersonSlug("x".repeat(200), taken), /no free slug/);
  });

  it("rewrites whole slug references only", () => {
    const text = "→ people/kim and → people/kim-cs, also people/kim.";
    assert.equal(rewriteSlugRefs(text, "people/kim", "people/kim-2"), "→ people/kim-2 and → people/kim-cs, also people/kim-2.");
  });

  it("leaves deeper pages under the same prefix alone", () => {
    assert.equal(rewriteSlugRefs("→ people/kim/team, → people/kim", "people/kim", "people/kim-2"), "→ people/kim/team, → people/kim-2");
  });

  it("rewrites edges without duplicates or self-edges", () => {
    assert.deepEqual(rewriteEdges(["people/a", "people/b", "people/c"], "people/a", "people/b", "people/c"), ["people/b"]);
  });
});

describe("mergeIntake", () => {
  it("public intake only adds new contact elements", () => {
    const next = mergeIntake(
      base,
      { name: "Someone Else", company: "Evil Inc", emails: ["new@x.io", "SORA@voyager.vc"], phones: ["010-9999-0000"] },
      "public",
    );
    assert.equal(next.name, "Sora Lee");
    assert.equal(next.company, "Voyager");
    assert.deepEqual(next.emails, ["sora@voyager.vc", "new@x.io"]);
    assert.deepEqual(next.phones, ["821099990000"]);
  });

  it("trusted intake replaces non-empty fields and keeps the rest", () => {
    const next = mergeIntake(base, { name: "Sora", company: "", role: "GP", socials: { x: "https://x.com/sora" } }, "trusted");
    assert.equal(next.name, "Sora Lee", "intake never renames");
    assert.equal(next.company, "Voyager");
    assert.equal(next.role, "GP");
    assert.deepEqual(next.socials, { x: "https://x.com/sora" });
  });

  it("drops malformed contacts instead of storing them", () => {
    const next = mergeIntake(base, { emails: ["nope"], phones: ["12"] }, "trusted");
    assert.deepEqual(next.emails, ["sora@voyager.vc"]);
    assert.deepEqual(next.phones, []);
  });
});

describe("nameKey", () => {
  it("meets on spacing and case only", () => {
    assert.equal(nameKey("Kim CS"), nameKey("kim  cs."));
    assert.notEqual(nameKey("Kim CS"), nameKey("Kim CJ"));
  });
});

describe("consent", () => {
  it("rolls up to the latest non-null answer", () => {
    const r = rollupEncounters([
      { at: new Date("2026-11-01T00:00:00Z"), recordingConsent: true },
      { at: new Date("2026-11-03T00:00:00Z"), recordingConsent: false },
      { at: new Date("2026-11-04T00:00:00Z"), recordingConsent: null },
    ]);
    assert.equal(r.recordingConsent, false);
    assert.equal(r.encounterCount, 3);
    assert.equal(r.firstMetAt?.toISOString(), "2026-11-01T00:00:00.000Z");
    assert.equal(r.lastMetAt?.toISOString(), "2026-11-04T00:00:00.000Z");
  });

  it("an empty history has no consent and no dates", () => {
    assert.deepEqual(rollupEncounters([]), { firstMetAt: null, lastMetAt: null, encounterCount: 0, recordingConsent: null });
  });

  it("blocks only what someone said, only when they said no", () => {
    assert.equal(blockedByConsent("conversation", [true, false]), true);
    assert.equal(blockedByConsent("meeting", [null]), false);
    assert.equal(blockedByConsent("manual", [false]), false);
    assert.equal(blockedByConsent("chat", [false]), false);
  });
});

describe("commitmentBucket", () => {
  it("matches the spec's open / proposed / closed split", () => {
    for (const s of ["accepted", "authorized", "in_progress", "evidence_submitted"]) assert.equal(commitmentBucket(s), "open");
    for (const s of ["detected", "proposed"]) assert.equal(commitmentBucket(s), "proposed");
    assert.equal(commitmentBucket("verified"), "closed");
  });
});

describe("mergePageContent", () => {
  it("keeps the loser's summary and body under a marker", () => {
    const merged = mergePageContent(
      { slug: "people/kim-cs", title: "김철수", summary: "Toss 디자이너.", body: "- 모션 레퍼런스 요청", edges: ["objects/toss"] },
      { slug: "people/cs-kim", title: "CS Kim", summary: "Met at YC dinner.", body: "- likes people/cs-kim jokes", edges: ["people/kim-cs", "arcs/2026-11-01-yc"] },
    );
    assert.equal(merged.slug, "people/kim-cs");
    assert.match(merged.body, /— merged from people\/cs-kim —/);
    assert.match(merged.body, /Met at YC dinner\./);
    assert.match(merged.body, /likes people\/kim-cs jokes/);
    assert.deepEqual(merged.edges, ["objects/toss", "arcs/2026-11-01-yc"]);
  });

  it("repoints references to the loser in every kept field", () => {
    const merged = mergePageContent(
      { slug: "people/a", title: "A", summary: "Same as people/b.", body: "- see people/b", edges: [] },
      { slug: "people/b", title: "B", summary: "Alias of people/b.", body: "- b", edges: [] },
    );
    // The provenance marker names the loser on purpose; nothing else may.
    const withoutMarker = merged.body.replace("— merged from people/b —", "");
    assert.doesNotMatch(withoutMarker, /people\/b(?![-a-z])/);
    assert.doesNotMatch(merged.summary, /people\/b(?![-a-z])/);
    assert.match(merged.body, /— merged from people\/b —/);
  });
});

describe("consolidation guard", () => {
  it("refuses to delete bound people pages", () => {
    const r = guardBoundDeletes(["people/kim-cs", "arcs/old"], new Set(["people/kim-cs"]));
    assert.deepEqual(r.deleteSlugs, ["arcs/old"]);
    assert.equal(r.errors.length, 1);
  });

  it("renders the people index with aliases", () => {
    assert.equal(
      renderPeopleIndex([{ slug: "people/kim-cs", name: "김철수", company: "Toss", aliases: ["CS Kim", "김철수"] }]),
      "- people/kim-cs — 김철수 (Toss, CS Kim)",
    );
    assert.equal(renderPeopleIndex([]), "(없음)");
  });
});
