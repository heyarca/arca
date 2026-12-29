import { describe, expect, it, vi } from "vitest";
import { DaemonClient } from "./daemon";
import { electronConnections } from "./electronConnections";

describe("electronConnections", () => {
  it("asks the daemon, one app at a time, and asks macOS for the Mac's own calendar on request", async () => {
    const fetch = vi.fn(async () => new Response(JSON.stringify({ state: "connected" }), { status: 200, headers: { "content-type": "application/json" } }));
    const api = electronConnections(new DaemonClient({ baseUrl: "http://127.0.0.1:1234", fetch }));
    await api.check("GMAIL");
    await api.connect("SLACK");
    await api.disconnect("GOOGLECALENDAR");
    await api.allowMacCalendar?.();
    const calls = fetch.mock.calls as unknown as [string, RequestInit][];
    expect(calls.map(([url, init]) => `${init.method} ${new URL(url).pathname}`)).toEqual([
      "POST /v3/connections/check", "POST /v3/connections/connect", "POST /v3/connections/disconnect", "POST /v3/chat/calendar-access",
    ]);
    expect(JSON.parse(calls[0]![1].body as string)).toEqual({ toolkit: "GMAIL" });
  });
});
