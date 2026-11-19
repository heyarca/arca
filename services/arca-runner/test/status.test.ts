import { test } from "node:test";
import assert from "node:assert/strict";
import { statusContext, ledgerLinesFor } from "../src/status.ts";

const ring = { id: "ring", name: "Arca Ring", aliases: ["반지", "링"], summary: "" };

test("uses the exact project column and keeps the most recent matches across ledger files", () => {
  const row = (day: number, project: string, task: string) =>
    `- 2026-11-${String(day).padStart(2, "0")} | Max | ${project} | 실행 | ${task}`;
  const older = Array.from({ length: 23 }, (_, i) => row(24 - i, i % 2 ? "ring" : "Arca Ring", `task ${i}`));
  const unrelated = [row(27, "Arca Note", "링크 받기"), row(26, "링크", "다른 프로젝트")];
  const newest = row(25, "링", "최신 작업");
  const lines = ledgerLinesFor(ring, [...older, ...unrelated, newest].join("\n"));
  assert.deepEqual(lines, [newest, ...older.slice(0, 19)]);
});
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
