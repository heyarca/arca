import { expect, it } from "vitest";
import { normalizeCatalog, type ProviderCatalog } from "./providerCatalog";

const codex: ProviderCatalog["providers"][number] = { instanceId: "codex", driver: "codex", displayName: "Codex", enabled: true, installed: true, status: "ready",
  auth: { status: "authenticated", type: "chatgpt" }, models: [{ slug: "gpt", name: "GPT-6.2 Sol" }] };
const read = (change: Partial<typeof codex>) => normalizeCatalog({ providers: [{ ...codex, ...change }], defaultRuntimeMode: "full-access" })[0]!;

it("keeps a sign-in usable but says it is still being checked while nobody knows how it is paid for", () => {
  const open = read({ subscription: null, meetingSubscription: null });
  expect(open).toMatchObject({ available: true, state: "checking", authStatus: "authenticated" });
  expect(open).not.toHaveProperty("subscription");
  expect(open).not.toHaveProperty("meetingSubscription");
  expect(read({ subscription: true })).toMatchObject({ available: true, state: "ready", subscription: true });
  expect(read({ subscription: false })).toMatchObject({ available: true, state: "ready", subscription: false });
  expect(read({ subscription: null, enabled: false }).state).toBe("disabled");
});
