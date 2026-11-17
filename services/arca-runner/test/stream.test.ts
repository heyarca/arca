import { test } from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { parseStreamLine } from "../src/stream.ts";

test("parses init, text, tools, result and skips tool_result", () => {
  const steps = readFileSync(new URL("./fixtures/stream.jsonl", import.meta.url), "utf8").trim().split("\n").map(parseStreamLine).filter(Boolean);
  assert.deepEqual(steps, [
    { kind: "init", model: "claude-sonnet-5" },
    { kind: "text", text: "README를 고칠게요." },
    { kind: "tool", name: "Edit", summary: "/tmp/r/README.md" },
    { kind: "tool", name: "Bash", summary: "git commit -am 'add hello'" },
    { kind: "result", ok: true, text: "README에 Hello 섹션을 추가하고 커밋했어요.", costUsd: 0.012 },
  ]);
  assert.equal(parseStreamLine("not json"), null);
});
