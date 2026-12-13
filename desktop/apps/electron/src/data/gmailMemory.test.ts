import { describe, expect, it, vi } from "vitest";
import { DaemonClient } from "./daemon";
import { electronGmailMemory } from "./electronGmailMemory";

describe("electron Gmail Memory", () => {
  it("uses narrow daemon routes with only opaque scope and selection handles", async () => {
    const fetch = vi.fn<typeof globalThis.fetch>(async () => Response.json({ saved: [], summaries: [] }));
    const api = electronGmailMemory(new DaemonClient({ baseUrl: "http://127.0.0.1:1234", fetch }));
    await api.status();
    await api.preview("scope");
    await api.cancel("ticket");
    await api.import("ticket", ["selection"]);
    await api.analyze("scope", "providerScope", ["record"]);
    await api.remove();
    expect(fetch.mock.calls.map(([url, init]) => [new URL(String(url)).pathname, init?.method, init?.body && JSON.parse(String(init.body))])).toEqual([
      ["/v3/memory/gmail", "GET", undefined],
      ["/v3/memory/gmail/preview", "POST", { scope: "scope" }],
      ["/v3/memory/gmail/cancel", "POST", { ticket: "ticket" }],
      ["/v3/memory/gmail/import", "POST", { ticket: "ticket", selected: ["selection"] }],
      ["/v3/memory/gmail/analyze", "POST", { scope: "scope", model: "providerScope", selected: ["record"] }],
      ["/v3/memory/gmail/remove", "POST", {}],
    ]);
  });
});
