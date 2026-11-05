import { createHmac, timingSafeEqual } from "node:crypto";
import { and, eq, inArray } from "drizzle-orm";

import { unseal } from "@/lib/commitments/slack";
import { insertMessages, messageRow } from "@/lib/commitments/slack-sync";
import { db } from "@/lib/db/client";
import { slackApps, slackConnections, slackConversationAccess, slackConversations, slackMessages } from "@/lib/db/schema";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

type Payload = {
  type: string;
  challenge?: string;
  team_id?: string;
  authorizations?: { user_id?: string; is_bot?: boolean }[];
  event?: {
    type: string;
    subtype?: string;
    channel?: string;
    channel_type?: "channel" | "group" | "im" | "mpim";
    ts?: string;
    message?: { ts: string; text?: string };
    deleted_ts?: string;
  } & Record<string, unknown>;
};

const KIND = { channel: "public", group: "private", im: "im", mpim: "mpim" } as const;

/** Slack Events API: new and edited messages after the backfill. Read-only; always answers fast. */
export async function POST(req: Request): Promise<Response> {
  const raw = await req.text();
  let body: Payload;
  try {
    body = JSON.parse(raw);
  } catch {
    return new Response("bad json", { status: 400 });
  }
  // Slack checks the Request URL before the app's signing secret reaches us.
  if (body.type === "url_verification") return Response.json({ challenge: body.challenge });

  const database = db();
  if (!database || body.type !== "event_callback" || !body.team_id) return new Response("ok");
  const [app] = await database.select().from(slackApps).where(eq(slackApps.teamId, body.team_id)).limit(1);
  if (!app?.signingSecret) return new Response("unknown team", { status: 404 });

  const ts = req.headers.get("x-slack-request-timestamp") ?? "";
  const sig = req.headers.get("x-slack-signature") ?? "";
  if (Math.abs(Date.now() / 1000 - Number(ts)) > 300) return new Response("stale", { status: 401 });
  const want = Buffer.from(`v0=${createHmac("sha256", unseal(app.signingSecret)).update(`v0:${ts}:${raw}`).digest("hex")}`);
  if (sig.length !== want.length || !timingSafeEqual(Buffer.from(sig), want)) return new Response("bad signature", { status: 401 });

  const ev = body.event;
  if (!ev || ev.type !== "message" || !ev.channel) return new Response("ok");
  const org = app.organizationId;

  if (ev.subtype === "message_deleted" && ev.deleted_ts) {
    await database.delete(slackMessages).where(and(eq(slackMessages.organizationId, org), eq(slackMessages.channelId, ev.channel), eq(slackMessages.ts, ev.deleted_ts)));
    return new Response("ok");
  }
  if (ev.subtype === "message_changed" && ev.message?.ts) {
    await database
      .update(slackMessages)
      .set({ text: String(ev.message.text ?? "").slice(0, 40000) })
      .where(and(eq(slackMessages.organizationId, org), eq(slackMessages.channelId, ev.channel), eq(slackMessages.ts, ev.message.ts)));
    return new Response("ok");
  }

  await database
    .insert(slackConversations)
    .values({ organizationId: org, channelId: ev.channel, kind: KIND[ev.channel_type ?? "channel"] ?? "private", historyDone: true })
    .onConflictDoNothing();
  // Whoever Slack delivered this to (user events) can see the conversation.
  const slackIds = (body.authorizations ?? []).filter((a) => !a.is_bot && a.user_id).map((a) => a.user_id!);
  if (slackIds.length) {
    const people = await database
      .select({ userId: slackConnections.userId })
      .from(slackConnections)
      .where(and(eq(slackConnections.organizationId, org), inArray(slackConnections.slackUserId, slackIds)));
    if (people.length) {
      await database
        .insert(slackConversationAccess)
        .values(people.map((p) => ({ organizationId: org, channelId: ev.channel!, userId: p.userId })))
        .onConflictDoNothing();
    }
  }
  const row = messageRow(org, ev.channel, ev as unknown as Parameters<typeof messageRow>[2]);
  if (row) {
    // A new message in a thread: the parent already has its replies.
    await insertMessages(database, [{ ...row, replyCount: 0, repliesDone: true }]);
  }
  return new Response("ok");
}
