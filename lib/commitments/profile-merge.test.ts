// node --experimental-strip-types --test lib/commitments/profile-merge.test.ts
import assert from "node:assert/strict";
import { describe, it } from "node:test";

import { mergeGoogleIntoProfile } from "./profile-merge.ts";

const google = { name: "박민성", picture: "https://example.com/p.jpg" };

describe("mergeGoogleIntoProfile", () => {
  it("fills an empty profile from Google and records the source", () => {
    const out = mergeGoogleIntoProfile(null, google);
    assert.equal(out?.displayName, "박민성");
    assert.equal(out?.avatarUrl, "https://example.com/p.jpg");
    assert.deepEqual(out?.sources.map((s) => s.kind), ["google"]);
  });

  it("keeps a name the user edited, fills only the empty photo", () => {
    const out = mergeGoogleIntoProfile({ displayName: "민성", avatarUrl: null, sources: [] }, google);
    assert.equal(out?.displayName, "민성");
    assert.equal(out?.avatarUrl, "https://example.com/p.jpg");
  });

  it("does nothing when every cell is already filled", () => {
    const full = { displayName: "민성", avatarUrl: "https://x/y.png", sources: [] };
    assert.equal(mergeGoogleIntoProfile(full, google), null);
  });
});
