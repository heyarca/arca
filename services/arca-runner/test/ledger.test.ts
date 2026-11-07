import { test } from "node:test";
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { ledgerLine, appendPending } from "../src/ledger.ts";

test("line format: KST time, pipes and newlines flattened, long text cut", () => {
  const at = new Date("2026-11-07T05:04:00Z"); // 14:04 KST
  const line = ledgerLine({ at, project: "research", task: "research 폴더\n정리 | 해줘", result: "x".repeat(300), eventId: 42 });
  assert.match(line, /^- 2026-11-07 14:04 \| Arca Max \| research \| 실행 \| research 폴더 정리 \/ 해줘 → x{1,120}… \| event:42$/);
});

test("inserts right under ## pending (newest first), keeps other lines", () => {
  const f = join(mkdtempSync(join(tmpdir(), "lg-")), "outbox.md");
  writeFileSync(f, "## pending\n- old\n");
  appendPending(f, "- new");
  assert.equal(readFileSync(f, "utf8"), "## pending\n- new\n- old\n");
});

test("creates the header when the file is missing or has none", () => {
  const dir = mkdtempSync(join(tmpdir(), "lg-"));
  appendPending(join(dir, "a.md"), "- one");
  assert.equal(readFileSync(join(dir, "a.md"), "utf8"), "## pending\n- one\n");
  writeFileSync(join(dir, "b.md"), "# notes\n");
  appendPending(join(dir, "b.md"), "- two");
  assert.equal(readFileSync(join(dir, "b.md"), "utf8"), "# notes\n\n## pending\n- two\n");
});

test("who and ref fill the actor and evidence columns", () => {
  const at = new Date("2026-11-07T05:04:00Z");
  const line = ledgerLine({ at, project: "research", task: "t", result: "r", eventId: 5, who: "슬랙 박민성", ref: "slack:C1/1.0" });
  assert.equal(line, "- 2026-11-07 14:04 | Arca Max(슬랙 박민성) | research | 실행 | t → r | event:5 slack:C1/1.0");
});
