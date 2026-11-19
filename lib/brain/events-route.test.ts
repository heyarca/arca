import assert from "node:assert/strict";
import { test } from "node:test";

// No URL from the caller can be used by this process.
delete process.env.DATABASE_URL;
process.env.ARCA_SESSION_SECRET = "synthetic-events-route-test";

const { issueSession } = await import("../arca/session.ts");
const { POST } = await import("../../app/api/brain/events/route.ts");

test("brain events forward only a known failure category and ignore malformed rows", async (t) => {
  const token = await issueSession({ userId: "fixture", organizationId: "fixture", email: "fixture@example.test" });
  const log = t.mock.method(console, "log", () => undefined);
  const result = await POST(new Request("http://arca.test/api/brain/events", {
    method: "POST",
    headers: { authorization: `Bearer ${token}` },
    body: JSON.stringify({ events: [
      { kind: "transcript_ready", ok: false, error: "transcription_failed" },
      { kind: "transcript_ready", ok: false, error: "synthetic private diagnostic" },
      { kind: "transcript_ready", ok: true, error: "transcription_failed" },
      { kind: "app_open", ok: false, error: "transcription_failed" },
      null,
    ] }),
  }));
  assert.equal(result.status, 200);
  assert.deepEqual(await result.json(), { accepted: 4, skipped: 1 });
  const events = log.mock.calls.map(({ arguments: [line] }) => JSON.parse(String(line).slice("arca.usage ".length)));
  assert.deepEqual(events.map(({ owner, kind, ok, error }) => ({ owner, kind, ok, error })), [
    { owner: "user:fixture", kind: "transcript_ready", ok: false, error: "transcription_failed" },
    { owner: "user:fixture", kind: "transcript_ready", ok: false, error: undefined },
    { owner: "user:fixture", kind: "transcript_ready", ok: true, error: undefined },
    { owner: "user:fixture", kind: "app_open", ok: false, error: undefined },
  ]);
});
