import { describe, expect, it, vi } from "vitest";
import { DaemonClient } from "./daemon";
import { electronMemoryImport } from "./electronMemoryImport";

describe("electronMemoryImport", () => {
  it("talks to the fixed daemon routes and nothing else", async () => {
    const answers: Record<string, unknown> = {
      "/v3/memory/import/slack/connect": { url: "https://connect.example/slack" },
      "/v3/memory/documents": { documents: [{ eventId: "e1", title: "Pilot" }] },
    };
    const transport = vi.fn<typeof fetch>(async (url) => Response.json(answers[new URL(String(url)).pathname] ?? {}));
    const api = electronMemoryImport(new DaemonClient({ baseUrl: "http://127.0.0.1:1234", fetch: transport }));
    await api.scan("obsidian");
    await api.scan("notes", true);
    await api.status();
    await api.start(["drive", "slack"]);
    await api.start();
    await api.cancel();
    expect(await api.slackConnectUrl()).toBe("https://connect.example/slack");
    expect(await api.search("a b&c")).toEqual([{ eventId: "e1", title: "Pilot" }]);
    const base = "http://127.0.0.1:1234/v3/memory";
    expect(transport.mock.calls.map(([url, init]) => [String(url), init?.method])).toEqual([
      [`${base}/import/scan?source=obsidian`, "GET"],
      [`${base}/import/scan?source=notes&ask=1`, "GET"],
      [`${base}/import`, "GET"],
      [`${base}/import`, "POST"],
      [`${base}/import`, "POST"],
      [`${base}/import/cancel`, "POST"],
      [`${base}/import/slack/connect`, "POST"],
      [`${base}/documents?q=a%20b%26c`, "GET"],
    ]);
    expect(JSON.parse(String(transport.mock.calls[3]?.[1]?.body))).toEqual({ sources: ["drive", "slack"] });
    expect(JSON.parse(String(transport.mock.calls[4]?.[1]?.body))).toEqual({});
  });
});
