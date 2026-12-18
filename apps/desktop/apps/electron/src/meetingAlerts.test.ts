import { describe, expect, it, vi } from "vitest";
import { meetingAlertCopy, meetingAlertTarget, meetingReady, ownerMatches } from "./meetingAlerts";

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

describe("meetingAlertTarget", () => {
  const base = "http://127.0.0.1:1234";
  const current = async () => JSON.stringify({ owner });

  it("opens an existing meeting and leaves a deleted one alone", async () => {
    expect(await meetingAlertTarget("m-1", "failed", base, owner, current,
      async () => Response.json({ meeting: { id: "m-1" } }))).toEqual({ kind: "recording", id: "m-1" });
    expect(await meetingAlertTarget("m-1", "failed", base, owner, current,
      async () => new Response(null, { status: 404 }))).toBeNull();
  });

  it("opens recovery only when this is the recording the recovery button would process", async () => {
    const fetcher = vi.fn<typeof fetch>(async () => Response.json({ recoverable: true, recoverableSessionId: "m-1" }));
    expect(await meetingAlertTarget("m-1", "interrupted", base, owner, current, fetcher)).toEqual({ kind: "recovery" });
    expect(fetcher).toHaveBeenCalledWith(`${base}/v3/meetings/capture/status`, expect.objectContaining({ method: "POST", body: "{}" }));
    expect(await meetingAlertTarget("m-2", "interrupted", base, owner, current, fetcher)).toBeNull();
  });

  it("rejects an owner switch during the request and does not fetch for the wrong owner", async () => {
    const load = vi.fn().mockResolvedValueOnce(await current()).mockResolvedValue(null);
    const fetcher = vi.fn<typeof fetch>(async () => Response.json({ meeting: { id: "m-1" } }));
    expect(await meetingAlertTarget("m-1", "notes", base, owner, load, fetcher)).toBeNull();
    expect(await meetingAlertTarget("m-1", "notes", base, owner, load, fetcher)).toBeNull();
    expect(fetcher).toHaveBeenCalledTimes(1);
  });

  it("has generic copy that directs the person to recording recovery", () => {
    expect(meetingAlertCopy("interrupted", false)).toBe("Recording stopped unexpectedly. Check Recordings for recoverable audio.");
    expect(meetingAlertCopy("failed", false)).toBe("A meeting could not be processed.");
  });
});
