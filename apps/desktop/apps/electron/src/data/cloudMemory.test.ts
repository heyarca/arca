import { expect, it, vi } from "vitest";
import { DaemonClient } from "./daemon";
import { electronCloudMemory } from "./electronCloudMemory";
import { localMeetings } from "./meetings";

it("uses the local checkpoint, explicit writes and exact text downloads", async () => {
  const fetch = vi.fn<typeof globalThis.fetch>(async url => String(url).includes("format=md")
    ? new Response("# Memory\n") : new Response('{"records":[]}'));
  const client = new DaemonClient({ baseUrl: "http://127.0.0.1:9/private", fetch });
  const save = vi.fn(async () => "saved" as const);
  const api = electronCloudMemory(client, save);
  const { signal } = new AbortController();
  await api.status();
  expect(fetch).toHaveBeenCalledOnce();
  await api.enable();
  await api.enable(true);
  await api.disable(false);
  await api.disable(true);
  await api.reads(signal);
  await api.export("md", signal);
  await api.export("json", signal);
  await localMeetings(client).deviceOnly!("id/1", true);
  expect(fetch.mock.calls.map(([url, init]) => [init?.method, String(url).split("/private")[1], init?.body])).toEqual([
    ["GET", "/v3/memory/cloud", undefined],
    ["PUT", "/v3/memory/cloud", '{"takeover":false}'],
    ["PUT", "/v3/memory/cloud", '{"takeover":true}'],
    ["DELETE", "/v3/memory/cloud", '{"everything":false}'],
    ["DELETE", "/v3/memory/cloud", '{"everything":true}'],
    ["GET", "/v3/memory/cloud/reads", undefined],
    ["GET", "/v3/memory/cloud/export?format=md", undefined],
    ["GET", "/v3/memory/cloud/export?format=json", undefined],
    ["POST", "/v3/meetings/id%2F1/device-only", '{"on":true}'],
  ]);
  expect(save.mock.calls).toEqual([[{ kind: "memory", format: "md", text: "# Memory\n" }],
    [{ kind: "memory", format: "json", text: '{"records":[]}' }]]);
});

it("does not open the save dialog after the window leaves the account", async () => {
  const controller = new AbortController();
  const client = new DaemonClient({ baseUrl: "http://127.0.0.1:9", fetch: async () => {
    controller.abort();
    return new Response("previous account");
  } });
  const save = vi.fn();
  await expect(electronCloudMemory(client, save).export("md", controller.signal)).rejects.toMatchObject({ name: "AbortError" });
  expect(save).not.toHaveBeenCalled();
});
