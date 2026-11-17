import { test } from "node:test";
import assert from "node:assert/strict";
import { statusContext, ledgerLinesFor } from "../src/status.ts";

const ring = { id: "ring", name: "Arca Ring", aliases: ["반지"], summary: "" };
test("collects only this project's events and matching ledger lines", () => {
  const ev = [
    { id: 1, kind: "user_msg", actor: "user", projectId: "ring", payload: { text: "반지 견적" }, refs: [], clientId: null, createdAt: "2026-11-07T01:00:00Z" },
    { id: 2, kind: "user_msg", actor: "user", projectId: "note", payload: { text: "가격" }, refs: [], clientId: null, createdAt: "2026-11-07T01:01:00Z" },
  ] as any;
  const lines = ledgerLinesFor(ring, "- 2026-11-06 | 관제 | Arca Ring | 배포 | develop 페이지\n- 2026-11-06 | 관제 | ARCA Note | 실행 | 구독");
  assert.equal(lines.length, 1);
  const c = statusContext("ring", ev, lines);
  assert.ok(c.prompt.includes("반지 견적") && !c.prompt.includes("가격"));
  assert.deepEqual(c.refs.slice(0, 1), ["event:1"]); assert.ok(c.refs[1].startsWith("ledger:"));
});
