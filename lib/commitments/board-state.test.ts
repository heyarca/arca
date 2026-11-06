// node --experimental-strip-types --test lib/commitments/board-state.test.ts
import assert from "node:assert/strict";
import { it } from "node:test";

import { boardState, statusFor } from "./board-state.ts";

it("maps every Promise Packet status to one column and round-trips each column", () => {
  const all = ["detected", "proposed", "accepted", "authorized", "in_progress", "evidence_submitted", "verified"] as const;
  assert.deepEqual(all.map(boardState), ["todo", "todo", "todo", "todo", "doing", "doing", "done"]);
  for (const s of ["todo", "doing", "done"] as const) assert.equal(boardState(statusFor(s)), s);
});
