// Local JSON-RPC peer for the desktop RSS benchmark. Upstream supplies the wire schema.
import { randomUUID } from "node:crypto";
import { readFileSync } from "node:fs";
import { createInterface } from "node:readline";

const fixture = JSON.parse(readFileSync(new URL("./wire.json", import.meta.url), "utf8"));
if (process.argv.includes("--version")) {
  console.log("codex-cli " + fixture.responses.threadStart.thread.cliVersion);
  process.exit(0);
}
const send = message => process.stdout.write(JSON.stringify(message) + "\n");
const notify = (method, params) => send({ method, params });

for await (const line of createInterface({ input: process.stdin })) {
  const { method, id } = JSON.parse(line);
  if (id === undefined) continue;
  const reply = result => send({ id, result });
  switch (method) {
    case "initialize":
      reply({ userAgent: "codex-fixture", codexHome: process.env.HOME + "/.codex", platformFamily: "unix", platformOs: "macos" });
      break;
    case "account/read":
      reply({ account: { type: "apiKey" }, requiresOpenaiAuth: false });
      break;
    case "config/read":
      reply({ config: {}, origins: {}, layers: [] });
      break;
    case "skills/list":
      reply({ data: [] });
      break;
    case "model/list": {
      const model = fixture.responses.threadStart.model;
      reply({ data: [{ id: model, model, displayName: model, description: "Local fixture", isDefault: true,
        hidden: false, defaultReasoningEffort: "low", supportedReasoningEfforts: [{ reasoningEffort: "low", description: "low" }],
        inputModalities: ["text"], additionalSpeedTiers: [], serviceTiers: [], supportsPersonality: false }], nextCursor: null });
      break;
    }
    case "thread/start":
    case "thread/resume":
      reply(fixture.responses.threadStart);
      break;
    case "turn/start": {
      const threadId = fixture.rootThreadId;
      const turn = { ...fixture.responses.turnStart.turn, id: randomUUID() };
      const ids = { threadId, turnId: turn.id };
      const item = { id: randomUUID(), type: "agentMessage", text: "fixture reply done", phase: "final_answer" };
      reply({ turn });
      notify("turn/started", { threadId, turn });
      notify("item/started", { ...ids, item: { ...item, text: "" } });
      notify("item/agentMessage/delta", { ...ids, itemId: item.id, delta: "fixture reply" });
      setTimeout(() => {
        notify("item/agentMessage/delta", { ...ids, itemId: item.id, delta: " done" });
        notify("item/completed", { ...ids, item });
        notify("turn/completed", { threadId, turn: { ...turn, status: "completed", items: [item] } });
      }, 300);
      break;
    }
    default:
      reply({});
  }
}
