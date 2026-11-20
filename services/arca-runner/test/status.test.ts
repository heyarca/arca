import { test } from "node:test";
import assert from "node:assert/strict";
import { ledgerLinesFor } from "../src/status.ts";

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
