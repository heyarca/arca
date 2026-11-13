import { test } from "node:test";
import assert from "node:assert/strict";
import { parseRoute, route, routePrompt, type Project } from "../src/router.ts";

const P: Project[] = [
  { id: "ring", name: "Arca Ring", aliases: ["반지", "링"], summary: "스마트링 하드웨어" },
  { id: "note", name: "ARCA Note", aliases: ["노트앱", "결제"], summary: "iOS 회의록 앱" },
];

test("prompt lists every project id", () => {
  const p = routePrompt("반지 견적 보내", P);
  assert.ok(p.includes("ring") && p.includes("note") && p.includes("반지 견적 보내"));
});

test("parse valid, unknown id, junk", () => {
  assert.deepEqual(parseRoute('{"projectId":"ring","confidence":0.9,"mode":"work"}', P), { projectId: "ring", confidence: 0.9, mode: "work" });
  assert.deepEqual(parseRoute('```json\n{"projectId":"zzz","confidence":0.8,"mode":"answer"}\n```', P), { projectId: null, confidence: 0.8, mode: "answer" });
  assert.deepEqual(parseRoute("모르겠어요", P), { projectId: null, confidence: 0, mode: "answer" });
});

test("route uses haiku", async () => {
  let model = "";
  const r = await route("노트앱 가격", P, async (_p, m) => { model = m; return '{"projectId":"note","confidence":0.7,"mode":"answer"}'; });
  assert.equal(model, "haiku"); assert.equal(r.projectId, "note");
});
