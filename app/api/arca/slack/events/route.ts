import { createHmac, timingSafeEqual } from "node:crypto";
import { and, eq, inArray } from "drizzle-orm";

import { unseal } from "@/lib/commitments/slack";
import { storeAllowed, supabaseSlackStore } from "@/lib/commitments/slack-store";
import { dmDropped, messageRow, type RawMessage } from "@/lib/commitments/slack-sync";
import { db } from "@/lib/db/client";
import { slackApps, slackConnections } from "@/lib/db/schema";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

type Payload = {
  type: string;
  challenge?: string;
  team_id?: string;
  authorizations?: { user_id?: string; is_bot?: boolean }[];
  event?: RawMessage & {
    type: string;
    channel?: string;
    channel_type?: "channel" | "group" | "im" | "mpim";
    message?: { ts: string; text?: string };
    deleted_ts?: string;
  };
};

const KIND = { channel: "public", group: "private", im: "im", mpim: "mpim" } as const;
const store = supabaseSlackStore;

function signingSecret(app: { signingSecret: string | null }) {
  return app.signingSecret ? unseal(app.signingSecret) : null;
}

/** Slack Events API: new, edited and deleted messages after the backfill. Read-only; answers fast. */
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
  const secret = app ? signingSecret(app) : null;
  if (!app || !secret) return new Response("unknown team", { status: 404 });

  const ts = req.headers.get("x-slack-request-timestamp") ?? "";
  const sig = req.headers.get("x-slack-signature") ?? "";
  if (Math.abs(Date.now() / 1000 - Number(ts)) > 300) return new Response("stale", { status: 401 });
  const want = Buffer.from(`v0=${createHmac("sha256", secret).update(`v0:${ts}:${raw}`).digest("hex")}`);
  if (sig.length !== want.length || !timingSafeEqual(Buffer.from(sig), want)) return new Response("bad signature", { status: 401 });

  const ev = body.event;
  // Not stored here until Min decides where this team's company brain lives.
  if (!ev || ev.type !== "message" || !ev.channel || !storeAllowed(app.teamId)) return new Response("ok");
  const org = app.organizationId;

  if (await store.isExcluded(org, ev.channel)) return new Response("ok");

  // Whoever Slack delivered this to (user events) can see the conversation.
  const slackIds = (body.authorizations ?? []).filter((a) => !a.is_bot && a.user_id).map((a) => a.user_id!);
  const people = slackIds.length
    ? await database
        .select({ userId: slackConnections.userId })
        .from(slackConnections)
        .where(and(eq(slackConnections.organizationId, org), inArray(slackConnections.slackUserId, slackIds)))
    : [];
  // No personal-brain owner: a DM is not stored, edited or deleted here (Min decides first).
  if (dmDropped(app.teamId ?? "", ev.channel, ev.channel_type, people.length)) return new Response("ok");

  if (ev.subtype === "message_deleted" && ev.deleted_ts) {
    await store.deleteMessage(org, ev.channel, ev.deleted_ts);
    return new Response("ok");
  }
  if (ev.subtype === "message_changed" && ev.message?.ts) {
    await store.editMessage(org, ev.channel, ev.message.ts, String(ev.message.text ?? ""));
    return new Response("ok");
  }

  await store.ensureConversation(org, ev.channel, KIND[ev.channel_type ?? "channel"] ?? "private");
  if (people.length) await store.grantAccess(org, ev.channel, people.map((p) => p.userId));
  const row = messageRow(ev.channel, ev);
  // A new message in a thread: the parent already has its replies.
  if (row) await store.saveMessages(org, [{ ...row, replyCount: 0, repliesDone: true }]);
  return new Response("ok");
}
