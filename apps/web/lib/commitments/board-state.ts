import type { commitments } from "@/lib/db/schema";

export type CommitmentStatus = (typeof commitments.$inferSelect)["status"];
export type BoardState = "todo" | "doing" | "done";

/** Board column for a Promise Packet status (see board.ts). */
export function boardState(status: CommitmentStatus): BoardState {
  if (status === "verified") return "done";
  if (status === "in_progress" || status === "evidence_submitted") return "doing";
  return "todo";
}

/** Status written when a card moves to a column. */
export function statusFor(state: BoardState): CommitmentStatus {
  return state === "done" ? "verified" : state === "doing" ? "in_progress" : "accepted";
}
