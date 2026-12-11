import { describe, expect, it } from "vitest";
import { meetingReady, ownerMatches } from "./meetingAlerts";

const owner = { userId: "user-1", organizationId: "org-1" };

describe("ownerMatches", () => {
  it("accepts the unchanged record and rejects another owner or a broken one", () => {
    expect(ownerMatches(JSON.stringify({ owner }), owner)).toBe(true);
    expect(ownerMatches(JSON.stringify({ owner: { userId: "user-2", organizationId: "org-1" } }), owner)).toBe(false);
    expect(ownerMatches(null, owner)).toBe(false);
    expect(ownerMatches("not json", owner)).toBe(false);
    expect(ownerMatches(JSON.stringify({ owner }), null)).toBe(false);
  });

  it("keeps a signed-out alert valid while nobody signs in", () => {
    expect(ownerMatches(null, null)).toBe(true);
    expect(ownerMatches(undefined, null)).toBe(true);
  });
});

describe("meetingReady", () => {
  it("requires the daemon detail to name the alert's meeting", () => {
    expect(meetingReady("m-1", { meeting: { id: "m-1" } })).toBe(true);
    expect(meetingReady("m-1", { meeting: { id: "m-2" } })).toBe(false);
    expect(meetingReady("m-1", { code: "notFound" })).toBe(false);
    expect(meetingReady("m-1", null)).toBe(false);
  });
});
