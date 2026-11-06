import { timingSafeEqual } from "node:crypto";

import { runBackfills } from "@/lib/commitments/slack-sync";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";
export const maxDuration = 300;

/** Per-minute cron: resumes every pending Slack backfill for ~4 minutes. */
export async function GET(req: Request): Promise<Response> {
  const secret = process.env.CRON_SECRET?.trim();
  const got = req.headers.get("authorization")?.replace(/^Bearer\s+/i, "").trim() ?? "";
  if (!secret || got.length !== secret.length || !timingSafeEqual(Buffer.from(got), Buffer.from(secret))) {
    return Response.json({ error: "unauthorized" }, { status: 401 });
  }
  const started = Date.now();
  const r = await runBackfills(started + 240_000);
  return Response.json({ ...r, ms: Date.now() - started });
}
