/**
 * Usage records — the traction instrument, now durable.
 *
 * Every model call already passes through this server, so this log *is* the
 * "how many people actually use it, how much" number. It used to be a
 * single-line JSON console log because Vercel's filesystem is ephemeral and
 * there was no database to lose it to; now there is one (see `lib/db`), and
 * `record` writes into `usage_events` scoped by device/user/organization so
 * quota checks (`lib/arca/quota.ts`) can query it.
 *
 * Falls back to the old console-log behavior when `DATABASE_URL` isn't set,
 * matching the rest of this repo's "works with zero keys, upgrades the
 * moment a key is present" posture.
 */

import { and, eq } from "drizzle-orm";

import { db } from "@/lib/db/client";
import type { DbTransaction } from "@/lib/db/lock";
import { usageEvents } from "@/lib/db/schema";

export type UsageKind =
  | "chat"
  | "transcribe"
  | "delegate"
  | "app_open"
  | "meeting_captured"
  | "proposal_shown"
  | "proposal_approved"
  | "proposal_rejected"
  | "task_tossed"
  | "loop_closed"
  | "auto_executed"
  | "realtime"
  | "chat_turn"
  | "recording_started"
  | "transcript_ready"
  | "action_plan_ready"
  | "execution_failed";

/** Traction kinds emitted by the apps through POST /api/brain/events —
 *  aggregated by lib/brain/metrics.ts for the IR-Day dashboard. */
export const TRACTION_KINDS: ReadonlySet<UsageKind> = new Set<UsageKind>([
  "app_open",
  "meeting_captured",
  "proposal_shown",
  "proposal_approved",
  "proposal_rejected",
  "task_tossed",
  "loop_closed",
  "auto_executed",
  "chat_turn",
  "recording_started",
  "transcript_ready",
  "action_plan_ready",
  "execution_failed",
]);

export interface UsageEvent {
  at: string;
  deviceId?: string;
  /** Set once a request is tenant-authenticated (Phase 2 session). */
  userId?: string;
  organizationId?: string;
  /** ARCA Brain owner (`user:` / `device:` / `email:`) — set by traction
   *  events so metrics.ts can cut usage per person. */
  owner?: string;
  kind: UsageKind;
  /** Model that served it, for cost attribution. */
  model?: string;
  inputTokens?: number;
  outputTokens?: number;
  /** Audio length for transcription, so "time spent with ARCA" is computable. */
  audioSeconds?: number;
  ok: boolean;
  /** Present when `ok` is false. Short — no request bodies. */
  error?: string;
}

/**
 * Records one event.
 *
 * Still emitted as a single-line `arca.usage` JSON log first — cheap,
 * synchronous with the request, and useful for `vercel logs` debugging even
 * once the DB is the source of truth for quota/billing. A telemetry failure
 * (including the DB write) must never take down the request that produced it.
 */
export async function record(event: Omit<UsageEvent, "at">): Promise<void> {
  const full: UsageEvent = { at: new Date().toISOString(), ...event };
  try {
    console.log(`arca.usage ${JSON.stringify(full)}`);
  } catch {
    /* ignore */
  }

  const database = db();
  if (!database) return;
  try {
    await database.insert(usageEvents).values({
      at: new Date(full.at),
      deviceId: full.deviceId,
      userId: full.userId,
      organizationId: full.organizationId,
      owner: full.owner,
      kind: full.kind,
      model: full.model,
      inputTokens: full.inputTokens,
      outputTokens: full.outputTokens,
      audioSeconds: full.audioSeconds,
      ok: full.ok,
      error: full.error,
    });
  } catch (err) {
    console.error("arca.usage.db_write_failed", err instanceof Error ? err.message : err);
  }
}

// `ok` cannot be null in the existing schema. Mark a reserved row explicitly
// so monthly accounting can distinguish pending from known failure.
export const USAGE_PENDING = "arca:pending";
export type UsageAttempt = Pick<UsageEvent, "owner" | "deviceId" | "userId" | "organizationId" | "kind" | "model"> & { id: number };

export async function beginUsageAttempt(tx: DbTransaction, event: Omit<UsageAttempt, "id"> & { at: Date }): Promise<UsageAttempt> {
  const [{ id }] = await tx.insert(usageEvents).values({ ...event, ok: false, error: USAGE_PENDING }).returning({ id: usageEvents.id });
  const { at: _at, ...scope } = event;
  return { ...scope, id };
}

type AttemptOutcome = {
  ok: true;
  model?: string;
  audioSeconds?: number;
  inputTokens?: number;
  outputTokens?: number;
} | { ok: false; error: string };

export async function finishUsageAttempt(attempt: UsageAttempt, outcome: AttemptOutcome): Promise<boolean> {
  const database = db();
  if (!database) return false;
  const values = outcome.ok
    ? { ...outcome, error: null, model: outcome.model ?? attempt.model, audioSeconds: outcome.audioSeconds ?? null }
    : { ok: false, error: `failed: ${outcome.error}`.slice(0, 200), audioSeconds: null };
  try {
    const [row] = await database.update(usageEvents).set(values)
      .where(and(eq(usageEvents.id, attempt.id), eq(usageEvents.error, USAGE_PENDING)))
      .returning({ at: usageEvents.at });
    if (!row) return false;
    const { id: _id, ...event } = attempt;
    console.log(`arca.usage ${JSON.stringify({ ...event, ...values, at: row.at })}`);
    return true;
  } catch (err) {
    console.error("arca.usage.finalize_failed", err instanceof Error ? err.message : err);
    return false;
  }
}
