import { expect, it } from "vitest";
import { agentMark, modelShort } from "../data/modelNames";

it("reads a model's name short, with the right provider mark", () => {
  expect(modelShort("claude-opus-5-5")).toBe("Opus 5.5");
  expect(modelShort("openai-sub/gpt-6.2-sol")).toBe("GPT-6.2 Sol");
  expect([agentMark({ provider: "claudeAgent", model: "claude-opus-5-5" }), agentMark({ provider: "codex", model: "gpt-6.2-sol" })]).toEqual(["claude", "openai"]);
});
