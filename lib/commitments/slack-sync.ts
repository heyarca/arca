/**
 * ARCA for Teams: full Slack history into company memory, per connected person.
 *
 * Each connected member's user token lists every conversation that person can
 * see; we page through users.list → conversations.list → conversations.history
 * → conversations.replies, storing messages once per org (idempotent on
 * (channel, ts)). Progress is resumable: cursors live in the database and a
 * lease keeps two runners off the same job. A 429 stores Retry-After and the
 * job waits; the per-minute cron (and a kick right after "connect") resumes it.
 *
 * Visibility: public channels are company memory. Private channels, group DMs
 * and DMs are readable only by ARCA members who are in them
 * (slack_conversation_access) — never by other members or the admin view.
 */

import { and, eq, inArray, isNull, lt, or, sql } from "drizzle-orm";

import { db } from "@/lib/db/client";
import {
  slackApps,
  slackBackfills,
  slackConnections,
  slackConversationAccess,
  slackConversations,
  slackMessages,
  slackUsers,
} from "@/lib/db/schema";
import { ensureCommitmentSchema } from "./schema-bootstrap";
import { unseal } from "./slack";

type Db = NonNullable<ReturnType<typeof db>>;

async function ready(): Promise<Db> {
  const database = db();
  if (!database) throw new Error("DATABASE_URL is not set.");
  await ensureCommitmentSchema();
  return database;
}

export class RateLimited extends Error {
  constructor(readonly seconds: number) {
    super(`rate limited ${seconds}s`);
  }
}

type SlackResult = { ok: boolean; error?: string; response_metadata?: { next_cursor?: string } };

/** One Web API call. 429 → RateLimited(Retry-After); anything else not ok → Error(code). */
export async function slackCall<T>(method: string, token: string, params: Record<string, string>): Promise<T & SlackResult> {
  const res = await fetch(`https://slack.com/api/${method}`, {
    method: "POST",
    headers: { authorization: `Bearer ${token}`, "content-type": "application/x-www-form-urlencoded" },
    body: new URLSearchParams(params),
  });
  if (res.status === 429) throw new RateLimited(Number(res.headers.get("retry-after")) || 30);
  const data = (await res.json()) as T & SlackResult;
  if (!data.ok) throw new Error(data.error || `HTTP ${res.status}`);
  return data;
}

type RawMessage = {
  ts: string;
  thread_ts?: string;
  user?: string;
  bot_id?: string;
  username?: string;
  subtype?: string;
  text?: string;
  reply_count?: number;
  files?: { name?: string; title?: string }[];
};

/** Join/leave/topic noise is not company memory. */
const SKIP_SUBTYPES = new Set(["channel_join", "channel_leave", "group_join", "group_leave", "channel_topic", "channel_purpose", "channel_name", "bot_add", "bot_remove"]);

export function messageRow(organizationId: string, channelId: string, m: RawMessage) {
  if (m.subtype && SKIP_SUBTYPES.has(m.subtype)) return null;
  const files = (m.files ?? []).map((f) => f.title || f.name).filter(Boolean);
  const text = [m.text ?? "", files.length ? `[파일: ${files.join(", ")}]` : ""].filter(Boolean).join("\n").trim();
  if (!text) return null;
  const replies = m.thread_ts === m.ts ? (m.reply_count ?? 0) : 0;
  return {
    organizationId,
    channelId,
    ts: m.ts,
    threadTs: m.thread_ts ?? null,
    slackUserId: m.user ?? m.bot_id ?? null,
    text: text.slice(0, 40000),
    replyCount: replies,
    repliesDone: replies === 0,
    at: new Date(Number(m.ts) * 1000),
  };
}

export async function insertMessages(database: Db, rows: NonNullable<ReturnType<typeof messageRow>>[]): Promise<number> {
  if (!rows.length) return 0;
  const inserted = await database.insert(slackMessages).values(rows).onConflictDoNothing().returning({ ts: slackMessages.ts });
  return inserted.length;
}

export function conversationKind(c: { is_im?: boolean; is_mpim?: boolean; is_private?: boolean }): string {
  return c.is_im ? "im" : c.is_mpim ? "mpim" : c.is_private ? "private" : "public";
}

/* ---------- jobs ---------- */

/** (Re)start a person's backfill. A re-run keeps what is stored and fetches only what is new. */
export async function queueBackfill(userId: string, organizationId: string) {
  const database = await ready();
  const values = {
    userId,
    organizationId,
    status: "queued",
    usersCursor: null,
    usersDone: false,
    listCursor: null,
    listDone: false,
    messagesImported: 0,
    apiCalls: 0,
    rateLimitHits: 0,
    lastError: null,
    retryAfter: null,
    startedAt: new Date(),
    updatedAt: new Date(),
    finishedAt: null,
  };
  await database.insert(slackBackfills).values(values).onConflictDoUpdate({ target: slackBackfills.userId, set: values });
  // Conversations this person can see get re-checked for anything newer.
  await database
    .update(slackConversations)
    .set({ historyDone: false, historyCursor: null })
    .where(
      and(
        eq(slackConversations.organizationId, organizationId),
        inArray(
          slackConversations.channelId,
          database
            .select({ c: slackConversationAccess.channelId })
            .from(slackConversationAccess)
            .where(and(eq(slackConversationAccess.organizationId, organizationId), eq(slackConversationAccess.userId, userId))),
        ),
      ),
    );
}

export type Progress = {
  status: string;
  conversationsTotal: number;
  conversationsDone: number;
  messagesImported: number;
  storedMessages: number;
  apiCalls: number;
  rateLimitHits: number;
  lastError: string | null;
  startedAt: string | null;
  finishedAt: string | null;
};

/** Progress for one person (their conversations) or, with userId null, the whole org (counts only). */
export async function progress(organizationId: string, userId: string | null): Promise<Progress | null> {
  const database = await ready();
  const jobs = await database
    .select()
    .from(slackBackfills)
    .where(userId ? eq(slackBackfills.userId, userId) : eq(slackBackfills.organizationId, organizationId));
  if (!jobs.length) return null;
  const scope = userId
    ? sql`c.channel_id in (select channel_id from slack_conversation_access a where a.organization_id = ${organizationId} and a.user_id = ${userId})`
    : sql`true`;
  const [counts] = (await database.execute(sql`
    select count(*)::int total,
           count(*) filter (where c.history_done and not exists (
             select 1 from slack_messages m where m.organization_id = c.organization_id and m.channel_id = c.channel_id and not m.replies_done))::int done,
           (select count(*)::int from slack_messages m where m.organization_id = ${organizationId} and m.channel_id in (
             select channel_id from slack_conversations c2 where c2.organization_id = ${organizationId} and ${userId ? sql`c2.channel_id in (select channel_id from slack_conversation_access a where a.organization_id = ${organizationId} and a.user_id = ${userId})` : sql`true`})) stored
    from slack_conversations c where c.organization_id = ${organizationId} and ${scope}`)) as unknown as { total: number; done: number; stored: number }[];
  const order = ["error", "rate_limited", "running", "queued", "done"];
  const status = jobs.map((j) => j.status).sort((a, b) => order.indexOf(a) - order.indexOf(b))[0];
  return {
    status,
    conversationsTotal: counts?.total ?? 0,
    conversationsDone: counts?.done ?? 0,
    messagesImported: jobs.reduce((n, j) => n + j.messagesImported, 0),
    storedMessages: counts?.stored ?? 0,
    apiCalls: jobs.reduce((n, j) => n + j.apiCalls, 0),
    rateLimitHits: jobs.reduce((n, j) => n + j.rateLimitHits, 0),
    lastError: jobs.map((j) => j.lastError).find(Boolean) ?? null,
    startedAt: jobs.map((j) => j.startedAt.toISOString()).sort()[0] ?? null,
    finishedAt: jobs.every((j) => j.finishedAt) ? jobs.map((j) => j.finishedAt!.toISOString()).sort().at(-1)! : null,
  };
}

/* ---------- the runner ---------- */

/** Works through pending backfills until the deadline. Safe to call concurrently. */
export async function runBackfills(deadline: number, onlyUserId?: string): Promise<{ jobs: number; botJoined: number }> {
  const database = await ready();
  const botJoined = await joinPublicChannels(database, deadline).catch(() => 0);
  const now = new Date();
  const due = await database
    .select({ userId: slackBackfills.userId })
    .from(slackBackfills)
    .where(
      and(
        inArray(slackBackfills.status, ["queued", "running", "rate_limited"]),
        or(isNull(slackBackfills.retryAfter), lt(slackBackfills.retryAfter, now)),
        onlyUserId ? eq(slackBackfills.userId, onlyUserId) : undefined,
      ),
    );
  let jobs = 0;
  for (const { userId } of due) {
    if (Date.now() > deadline - 5000) break;
    // Lease: whoever sets lease_until first owns this job for the slice.
    const [job] = await database
      .update(slackBackfills)
      .set({ leaseUntil: new Date(deadline + 15000), status: "running", updatedAt: new Date() })
      .where(and(eq(slackBackfills.userId, userId), or(isNull(slackBackfills.leaseUntil), lt(slackBackfills.leaseUntil, new Date()))))
      .returning();
    if (!job) continue;
    jobs++;
    await runJob(database, job, deadline).finally(() =>
      database.update(slackBackfills).set({ leaseUntil: null, updatedAt: new Date() }).where(eq(slackBackfills.userId, userId)),
    );
  }
  return { jobs, botJoined };
}

/** The bot joins every public channel once (channels:join), so bot message events cover them. */
async function joinPublicChannels(database: Db, deadline: number): Promise<number> {
  const apps = await database.select().from(slackApps).where(and(isNull(slackApps.botJoinedAt), sql`${slackApps.botToken} is not null`));
  let joined = 0;
  for (const app of apps) {
    const token = unseal(app.botToken!);
    let cursor = "";
    try {
      do {
        const r = await slackCall<{ channels?: { id: string; is_member?: boolean; is_archived?: boolean }[] }>("conversations.list", token, {
          types: "public_channel",
          exclude_archived: "true",
          limit: "200",
          ...(cursor ? { cursor } : {}),
        });
        for (const c of r.channels ?? []) {
          if (c.is_member || c.is_archived) continue;
          if (Date.now() > deadline - 20000) return joined;
          await slackCall("conversations.join", token, { channel: c.id });
          joined++;
        }
        cursor = r.response_metadata?.next_cursor ?? "";
      } while (cursor);
      await database.update(slackApps).set({ botJoinedAt: new Date() }).where(eq(slackApps.organizationId, app.organizationId));
    } catch (err) {
      if (!(err instanceof RateLimited)) throw err;
      return joined; // next run continues
    }
  }
  return joined;
}

type Job = typeof slackBackfills.$inferSelect;

async function runJob(database: Db, job: Job, deadline: number) {
  const [conn] = await database.select().from(slackConnections).where(eq(slackConnections.userId, job.userId)).limit(1);
  if (!conn || conn.organizationId !== job.organizationId) {
    await database.update(slackBackfills).set({ status: "error", lastError: "Slack 연결이 없어요" }).where(eq(slackBackfills.userId, job.userId));
    return;
  }
  const token = unseal(conn.accessToken);
  const org = job.organizationId;
  let calls = 0;
  let imported = 0;
  const call = <T>(method: string, params: Record<string, string>) => (calls++, slackCall<T>(method, token, params));
  const save = (patch: Partial<Job>) =>
    database
      .update(slackBackfills)
      .set({ ...patch, apiCalls: sql`${slackBackfills.apiCalls} + ${calls}`, messagesImported: sql`${slackBackfills.messagesImported} + ${imported}`, updatedAt: new Date() })
      .where(eq(slackBackfills.userId, job.userId))
      .then(() => ((calls = 0), (imported = 0)));
  const timeLeft = () => Date.now() < deadline - 8000;

  try {
    // 1. Names for people (shown instead of <@U…>).
    let cursor = job.usersCursor ?? "";
    while (!job.usersDone && timeLeft()) {
      const r = await call<{ members?: { id: string; deleted?: boolean; real_name?: string; name?: string; profile?: { display_name?: string; real_name?: string } }[] }>(
        "users.list",
        { limit: "200", ...(cursor ? { cursor } : {}) },
      );
      const rows = (r.members ?? []).map((u) => ({ organizationId: org, slackUserId: u.id, name: u.profile?.display_name || u.profile?.real_name || u.real_name || u.name || u.id }));
      if (rows.length) await database.insert(slackUsers).values(rows).onConflictDoUpdate({ target: [slackUsers.organizationId, slackUsers.slackUserId], set: { name: sql`excluded.name` } });
      cursor = r.response_metadata?.next_cursor ?? "";
      job.usersDone = !cursor;
      await save({ usersCursor: cursor || null, usersDone: job.usersDone });
    }

    // 2. Every conversation this person can see.
    cursor = job.listCursor ?? "";
    while (!job.listDone && timeLeft()) {
      const r = await call<{ channels?: { id: string; name?: string; user?: string; is_im?: boolean; is_mpim?: boolean; is_private?: boolean }[] }>("conversations.list", {
        types: "public_channel,private_channel,mpim,im",
        exclude_archived: "false",
        limit: "200",
        ...(cursor ? { cursor } : {}),
      });
      const chans = r.channels ?? [];
      if (chans.length) {
        await database
          .insert(slackConversations)
          .values(chans.map((c) => ({ organizationId: org, channelId: c.id, name: c.name ?? (c.user ? `dm:${c.user}` : null), kind: conversationKind(c) })))
          .onConflictDoNothing();
        await database
          .insert(slackConversationAccess)
          .values(chans.map((c) => ({ organizationId: org, channelId: c.id, userId: job.userId })))
          .onConflictDoNothing();
      }
      cursor = r.response_metadata?.next_cursor ?? "";
      job.listDone = !cursor;
      await save({ listCursor: cursor || null, listDone: job.listDone });
    }

    // 3. History, oldest-first per conversation not finished yet (org-wide: one reader fetches it).
    while (job.listDone && timeLeft()) {
      const [conv] = await database
        .select()
        .from(slackConversations)
        .where(
          and(
            eq(slackConversations.organizationId, org),
            eq(slackConversations.historyDone, false),
            inArray(
              slackConversations.channelId,
              database.select({ c: slackConversationAccess.channelId }).from(slackConversationAccess).where(and(eq(slackConversationAccess.organizationId, org), eq(slackConversationAccess.userId, job.userId))),
            ),
          ),
        )
        .limit(1);
      if (!conv) break;
      // A re-run without a cursor only needs what is newer than the latest stored message.
      let oldest = "";
      if (!conv.historyCursor) {
        const [latest] = (await database.execute(
          sql`select max(ts) ts from slack_messages where organization_id = ${org} and channel_id = ${conv.channelId} and (thread_ts is null or thread_ts = ts)`,
        )) as unknown as { ts: string | null }[];
        oldest = latest?.ts ?? "";
      }
      try {
        const r = await call<{ messages?: RawMessage[]; has_more?: boolean }>("conversations.history", {
          channel: conv.channelId,
          limit: "200",
          ...(conv.historyCursor ? { cursor: conv.historyCursor } : {}),
          ...(oldest ? { oldest } : {}),
        });
        imported += await insertMessages(database, (r.messages ?? []).map((m) => messageRow(org, conv.channelId, m)).filter((x) => x !== null));
        const next = r.has_more ? (r.response_metadata?.next_cursor ?? "") : "";
        await database
          .update(slackConversations)
          .set({ historyCursor: next || null, historyDone: !next, error: null, updatedAt: new Date() })
          .where(and(eq(slackConversations.organizationId, org), eq(slackConversations.channelId, conv.channelId)));
      } catch (err) {
        if (err instanceof RateLimited) throw err;
        const code = err instanceof Error ? err.message : String(err);
        if (["invalid_auth", "token_revoked", "account_inactive", "not_authed"].includes(code)) throw err;
        // not_in_channel, channel_not_found, missing_scope…: note it and move on.
        await database
          .update(slackConversations)
          .set({ historyDone: true, error: code, updatedAt: new Date() })
          .where(and(eq(slackConversations.organizationId, org), eq(slackConversations.channelId, conv.channelId)));
      }
      await save({});

      // 4. Threads in what we have so far.
      while (timeLeft()) {
        const [parent] = await database
          .select({ channelId: slackMessages.channelId, ts: slackMessages.ts })
          .from(slackMessages)
          .innerJoin(slackConversationAccess, and(eq(slackConversationAccess.organizationId, slackMessages.organizationId), eq(slackConversationAccess.channelId, slackMessages.channelId)))
          .where(and(eq(slackMessages.organizationId, org), eq(slackMessages.repliesDone, false), eq(slackConversationAccess.userId, job.userId)))
          .limit(1);
        if (!parent) break;
        let rc = "";
        try {
          do {
            const r = await call<{ messages?: RawMessage[]; has_more?: boolean }>("conversations.replies", { channel: parent.channelId, ts: parent.ts, limit: "200", ...(rc ? { cursor: rc } : {}) });
            const rows = (r.messages ?? []).filter((m) => m.ts !== parent.ts).map((m) => messageRow(org, parent.channelId, m)).filter((x) => x !== null);
            imported += await insertMessages(database, rows);
            rc = r.has_more ? (r.response_metadata?.next_cursor ?? "") : "";
          } while (rc && timeLeft());
        } catch (err) {
          if (err instanceof RateLimited) throw err;
          const code = err instanceof Error ? err.message : String(err);
          if (["invalid_auth", "token_revoked", "account_inactive", "not_authed"].includes(code)) throw err;
          rc = ""; // thread_not_found etc.: skip it
        }
        if (!rc) {
          await database
            .update(slackMessages)
            .set({ repliesDone: true })
            .where(and(eq(slackMessages.organizationId, org), eq(slackMessages.channelId, parent.channelId), eq(slackMessages.ts, parent.ts)));
        }
        await save({});
      }
    }

    const finished = job.listDone && timeLeft();
    await save(finished ? { status: "done", finishedAt: new Date(), lastError: null, retryAfter: null } : { status: "running" });
  } catch (err) {
    if (err instanceof RateLimited) {
      await save({ status: "rate_limited", retryAfter: new Date(Date.now() + err.seconds * 1000), rateLimitHits: sql`${slackBackfills.rateLimitHits} + 1` as unknown as number });
      return;
    }
    const message = err instanceof Error ? err.message : String(err);
    await save({ status: "error", lastError: message.slice(0, 300) });
  }
}

/** Removes everything Slack an org has (app, tokens, memory). Used by "등록 해제". */
export async function purgeSlack(organizationId: string) {
  const database = await ready();
  await database.delete(slackMessages).where(eq(slackMessages.organizationId, organizationId));
  await database.delete(slackConversationAccess).where(eq(slackConversationAccess.organizationId, organizationId));
  await database.delete(slackConversations).where(eq(slackConversations.organizationId, organizationId));
  await database.delete(slackUsers).where(eq(slackUsers.organizationId, organizationId));
  await database.delete(slackBackfills).where(eq(slackBackfills.organizationId, organizationId));
  await database.delete(slackConnections).where(eq(slackConnections.organizationId, organizationId));
  await database.delete(slackApps).where(eq(slackApps.organizationId, organizationId));
}
