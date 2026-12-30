import { describe, expect, it, vi } from "vitest";
import { DaemonClient } from "./daemon";
import { electronConnections } from "./electronConnections";

describe("electronConnections", () => {
  it("asks the daemon, one app at a time, and asks macOS for the Mac's own calendar on request", async () => {
    const fetch = vi.fn(async () => new Response(JSON.stringify({ state: "connected" }), { status: 200, headers: { "content-type": "application/json" } }));
    const api = electronConnections(new DaemonClient({ baseUrl: "http://127.0.0.1:1234", fetch }));
    const toolkit = "GOOGLECALENDAR";
    const shown = { id: "first", generation: "version" };
    await api("check", { toolkit });
    await api("connect", { toolkit: "MACCALENDAR", attempt: "first" });
    await api("disconnect", { toolkit, shown });
    const calls = fetch.mock.calls as unknown as [string, RequestInit][];
    expect(calls.map(([url, init]) => `${init.method} ${new URL(url).pathname}`)).toEqual([
      "POST /v3/connections/check", "POST /v3/connections/connect", "POST /v3/connections/disconnect",
    ]);
    expect(calls.map(([, init]) => JSON.parse(init.body as string))).toEqual([
      { toolkit }, { toolkit: "MACCALENDAR", attempt: "first" }, { toolkit, shown },
    ]);
  });
});
