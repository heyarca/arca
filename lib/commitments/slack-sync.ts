/**
 * ARCA for Teams: Slack history into company memory, per connected person.
 *
 * Each connected member's user token lists every conversation that person can
 * see; we page through users.list → conversations.list → conversations.history
 * → conversations.replies and hand everything to a SlackMemoryStore (idempotent
 * on (channel, ts)). Job state (cursors, counts, a lease so two runners never
 * overlap) lives in slack_backfills. A 429 stores Retry-After and the job waits;
 * the per-minute cron and a kick right after "connect" resume it.
 *
 * Where memory may be stored is gated: until Min decides where company brains
 * live (intent/arca-teams-local-brain), only Slack teams listed in
 * ARCA_SLACK_STORE_TEAMS are stored; everyone else gets live search instead.
 *
 * Visibility: public channels are company memory. Private channels, group DMs
 * and DMs are readable only by ARCA members who are in them.
 */

import { and, eq, inArray, isNull, lt, or, sql } from "drizzle-orm";

import { db } from "@/lib/db/client";
import { slackApps, slackBackfills, slackBotBackfills, slackConnections } from "@/lib/db/schema";
import { ensureCommitmentSchema } from "./schema-bootstrap";
import { unseal } from "./slack";
import { storeAllowed, supabaseSlackStore, type ConversationKind, type MessageRow, type Reader, type SlackMemoryStore } from "./slack-store";

export { storeAllowed };

type Db = NonNullable<ReturnType<typeof db>>;

async function ready(): Promise<Db> {
  const database = db();
  if (!database) throw new Error("DATABASE_URL is not set.");
  await ensureCommitmentSchema();
  return database;
}

/** A distributed (non-Marketplace) app gets ~1 history call/minute and 15 messages:
 *  read a recent window per conversation, skip threads; live events stay complete. */
export function recentOnly(app: { distributed?: boolean | null }): boolean {
  return Boolean(app.distributed) && process.env.ARCA_SLACK_MARKETPLACE_APPROVED !== "true";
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

export type RawMessage = {
  ts: string;
  thread_ts?: string;
  user?: string;
  bot_id?: string;
  subtype?: string;
  text?: string;
  reply_count?: number;
  files?: { name?: string; title?: string }[];
};

/** Join/leave/topic noise is not company memory. */
const SKIP_SUBTYPES = new Set(["channel_join", "channel_leave", "group_join", "group_leave", "channel_topic", "channel_purpose", "channel_name", "bot_add", "bot_remove"]);

export function messageRow(channelId: string, m: RawMessage): MessageRow | null {
  if (m.subtype && SKIP_SUBTYPES.has(m.subtype)) return null;
  const files = (m.files ?? []).map((f) => f.title || f.name).filter(Boolean);
  const text = [m.text ?? "", files.length ? `[파일: ${files.join(", ")}]` : ""].filter(Boolean).join("\n").trim();
  if (!text) return null;
  const replies = m.thread_ts === m.ts ? (m.reply_count ?? 0) : 0;
  return {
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

export function conversationKind(c: { is_im?: boolean; is_mpim?: boolean; is_private?: boolean; is_ext_shared?: boolean }): ConversationKind {
  // Other companies' people never agreed to Arca reading their messages.
  if (c.is_ext_shared) return "shared";
  return c.is_im ? "im" : c.is_mpim ? "mpim" : c.is_private ? "private" : "public";
}

/** DM / group-DM events from teams listed in ARCA_SLACK_DM_OWNER_ONLY_TEAMS are dropped unless
 *  someone in the conversation has linked their own Arca account (a personal-brain owner).
 *  Remove the team id to undo. Stored rows are never touched by this gate. */
export function dmDropped(teamId: string, channel: string, channelType: string | undefined, owners: number): boolean {
  const dm = channelType === "im" || channelType === "mpim" || channel.startsWith("D");
  if (!dm || owners > 0) return false;
  return (process.env.ARCA_SLACK_DM_OWNER_ONLY_TEAMS ?? "").split(",").map((s) => s.trim()).includes(teamId);
}

const FATAL = ["invalid_auth", "token_revoked", "account_inactive", "not_authed"];

/* ---------- jobs ---------- */

/** (Re)start a person's backfill. A re-run keeps what is stored and fetches only what is new.
 *  Returns false when this Slack team's memory may not be stored here. */
export async function queueBackfill(userId: string, organizationId: string, store: SlackMemoryStore = supabaseSlackStore): Promise<boolean> {
  const database = await ready();
  const [app] = await database.select({ teamId: slackApps.teamId }).from(slackApps).where(eq(slackApps.organizationId, organizationId)).limit(1);
  if (!storeAllowed(app?.teamId)) return false;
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
  await store.reopenFor(organizationId, { userId });
  return true;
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

/** Progress for one person or, with userId null, the whole org (counts only, never content). */
export async function progress(organizationId: string, userId: string | null, store: SlackMemoryStore = supabaseSlackStore): Promise<Progress | null> {
  const database = await ready();
  const jobs = await database
    .select()
    .from(slackBackfills)
    .where(userId ? eq(slackBackfills.userId, userId) : eq(slackBackfills.organizationId, organizationId));
  if (!jobs.length) return null;
  const counts = await store.counts(organizationId, userId);
  const order = ["error", "rate_limited", "running", "queued", "done"];
  return {
    status: jobs.map((j) => j.status).sort((a, b) => order.indexOf(a) - order.indexOf(b))[0],
    conversationsTotal: counts.total,
    conversationsDone: counts.done,
    messagesImported: jobs.reduce((n, j) => n + j.messagesImported, 0),
    storedMessages: counts.stored,
    apiCalls: jobs.reduce((n, j) => n + j.apiCalls, 0),
    rateLimitHits: jobs.reduce((n, j) => n + j.rateLimitHits, 0),
    lastError: jobs.map((j) => j.lastError).find(Boolean) ?? null,
    startedAt: jobs.map((j) => j.startedAt.toISOString()).sort()[0] ?? null,
    finishedAt: jobs.every((j) => j.finishedAt) ? jobs.map((j) => j.finishedAt!.toISOString()).sort().at(-1)! : null,
  };
}

/* ---------- the runner ---------- */

/** Works through pending backfills until the deadline. Safe to call concurrently. */
export async function runBackfills(deadline: number, onlyUserId?: string, store: SlackMemoryStore = supabaseSlackStore): Promise<{ jobs: number; botJoined: number }> {
  const database = await ready();
  const botJoined = await joinPublicChannels(database, deadline).catch(() => 0);
  const due = await database
    .select({ userId: slackBackfills.userId })
    .from(slackBackfills)
    .where(
      and(
        inArray(slackBackfills.status, ["queued", "running", "rate_limited"]),
        or(isNull(slackBackfills.retryAfter), lt(slackBackfills.retryAfter, new Date())),
        onlyUserId ? eq(slackBackfills.userId, onlyUserId) : undefined,
      ),
    );
  let jobs = 0;
  if (!onlyUserId) {
    // Bot side: start once for any stored team with a bot token, then resume like user jobs.
    const fresh = (await database.execute(sql`
      select a.organization_id from slack_apps a left join slack_bot_backfills b on b.organization_id = a.organization_id
      where a.bot_token is not null and b.organization_id is null`)) as unknown as { organization_id: string }[];
    for (const f of fresh) await queueBotBackfill(f.organization_id, store);
    const bots = await database
      .select({ org: slackBotBackfills.organizationId })
      .from(slackBotBackfills)
      .where(and(inArray(slackBotBackfills.status, ["queued", "running", "rate_limited"]), or(isNull(slackBotBackfills.retryAfter), lt(slackBotBackfills.retryAfter, new Date()))));
    for (const { org } of bots) {
      if (Date.now() > deadline - 5000) break;
      const [job] = await database
        .update(slackBotBackfills)
        .set({ leaseUntil: new Date(deadline + 15000), status: "running", updatedAt: new Date() })
        .where(and(eq(slackBotBackfills.organizationId, org), or(isNull(slackBotBackfills.leaseUntil), lt(slackBotBackfills.leaseUntil, new Date()))))
        .returning();
      if (!job) continue;
      jobs++;
      await runBotJob(database, store, job, deadline).finally(() =>
        database.update(slackBotBackfills).set({ leaseUntil: null, updatedAt: new Date() }).where(eq(slackBotBackfills.organizationId, org)),
      );
    }
  }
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
    await runJob(database, store, job, deadline).finally(() =>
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
type BotJob = typeof slackBotBackfills.$inferSelect;

async function runJob(database: Db, store: SlackMemoryStore, job: Job, deadline: number) {
  const [conn] = await database.select().from(slackConnections).where(eq(slackConnections.userId, job.userId)).limit(1);
  const [app] = await database.select().from(slackApps).where(eq(slackApps.organizationId, job.organizationId)).limit(1);
  const fail = (lastError: string) => database.update(slackBackfills).set({ status: "error", lastError }).where(eq(slackBackfills.userId, job.userId));
  if (!conn || !app || conn.organizationId !== job.organizationId || !storeAllowed(app.teamId)) return fail("Slack 연결이 없거나 이 팀은 기록 저장이 꺼져 있어요");
  await readAll(database, store, {
    org: job.organizationId,
    reader: { userId: job.userId },
    token: unseal(conn.accessToken),
    recent: recentOnly(app),
    deadline,
    job,
    listTypes: "public_channel,private_channel,mpim,im",
    save: (patch) => database.update(slackBackfills).set(patch).where(eq(slackBackfills.userId, job.userId)),
    rateLimitHits: sql`${slackBackfills.rateLimitHits} + 1`,
    apiCalls: (n) => sql`${slackBackfills.apiCalls} + ${n}`,
    imported: (n) => sql`${slackBackfills.messagesImported} + ${n}`,
  });
}

async function runBotJob(database: Db, store: SlackMemoryStore, job: BotJob, deadline: number) {
  const [app] = await database.select().from(slackApps).where(eq(slackApps.organizationId, job.organizationId)).limit(1);
  if (!app?.botToken || !storeAllowed(app.teamId)) {
    await database.update(slackBotBackfills).set({ status: "error", lastError: "봇 토큰이 없거나 이 팀은 기록 저장이 꺼져 있어요" }).where(eq(slackBotBackfills.organizationId, job.organizationId));
    return;
  }
  await readAll(database, store, {
    org: job.organizationId,
    reader: "bot",
    token: unseal(app.botToken),
    recent: recentOnly(app),
    deadline,
    job,
    // The bot reads public channels it joined and private channels it was invited to — never DMs.
    listTypes: "public_channel,private_channel",
    save: (patch) => database.update(slackBotBackfills).set(patch).where(eq(slackBotBackfills.organizationId, job.organizationId)),
    rateLimitHits: sql`${slackBotBackfills.rateLimitHits} + 1`,
    apiCalls: (n) => sql`${slackBotBackfills.apiCalls} + ${n}`,
    imported: (n) => sql`${slackBotBackfills.messagesImported} + ${n}`,
  });
}

type ReadCtx = {
  org: string;
  reader: Reader;
  token: string;
  recent: boolean;
  deadline: number;
  job: { usersCursor: string | null; usersDone: boolean; listCursor: string | null; listDone: boolean };
  listTypes: string;
  // ponytail: loosely typed patch shared by both job tables (same column names).
  save: (patch: Record<string, unknown>) => Promise<unknown>;
  rateLimitHits: unknown;
  apiCalls: (n: number) => unknown;
  imported: (n: number) => unknown;
};

/** users.list → conversations.list → history → replies for one reader, resumable and budgeted. */
async function readAll(database: Db, store: SlackMemoryStore, c: ReadCtx) {
  const { org, reader, job } = c;
  let calls = 0;
  let imported = 0;
  const call = <T>(method: string, params: Record<string, string>) => (calls++, slackCall<T>(method, c.token, params));
  const save = (patch: Record<string, unknown>) =>
    c.save({ ...patch, apiCalls: c.apiCalls(calls), messagesImported: c.imported(imported), updatedAt: new Date() }).then(() => ((calls = 0), (imported = 0)));
  const timeLeft = () => Date.now() < c.deadline - 8000;

  try {
    // 1. Names for people (shown instead of <@U…>).
    let cursor = job.usersCursor ?? "";
    while (!job.usersDone && timeLeft()) {
      const r = await call<{ members?: { id: string; real_name?: string; name?: string; profile?: { display_name?: string; real_name?: string } }[] }>("users.list", {
        limit: "200",
        ...(cursor ? { cursor } : {}),
      });
      await store.upsertPeople(org, (r.members ?? []).map((u) => ({ slackUserId: u.id, name: u.profile?.display_name || u.profile?.real_name || u.real_name || u.name || u.id })));
      cursor = r.response_metadata?.next_cursor ?? "";
      job.usersDone = !cursor;
      await save({ usersCursor: cursor || null, usersDone: job.usersDone });
    }

    // 2. Every conversation this reader can see.
    cursor = job.listCursor ?? "";
    while (!job.listDone && timeLeft()) {
      const r = await call<{ channels?: { id: string; name?: string; user?: string; is_im?: boolean; is_mpim?: boolean; is_private?: boolean; is_member?: boolean; is_ext_shared?: boolean }[] }>("conversations.list", {
        types: c.listTypes,
        exclude_archived: "false",
        limit: "200",
        ...(cursor ? { cursor } : {}),
      });
      // The bot can only read where it is a member.
      const chans = (r.channels ?? []).filter((ch) => reader !== "bot" || ch.is_member);
      await store.addConversations(org, reader, chans.map((ch) => ({ channelId: ch.id, name: ch.name ?? (ch.user ? `dm:${ch.user}` : null), kind: conversationKind(ch) })));
      if (reader === "bot") {
        // A private channel the bot was invited to: only ARCA members who are in it may see it.
        for (const ch of chans.filter((x) => x.is_private && !x.is_ext_shared)) await grantMembers(database, store, call, org, ch.id);
      }
      cursor = r.response_metadata?.next_cursor ?? "";
      job.listDone = !cursor;
      await save({ listCursor: cursor || null, listDone: job.listDone });
    }

    // 3. History per conversation not finished yet (org-wide: whoever can read it first).
    while (job.listDone && timeLeft()) {
      const conv = await store.nextConversation(org, reader);
      if (!conv) break;
      // A re-run without a cursor only needs what is newer than the latest stored message.
      const oldest = conv.historyCursor ? null : await store.latestTopLevelTs(org, conv.channelId);
      try {
        const r = await call<{ messages?: RawMessage[]; has_more?: boolean }>("conversations.history", {
          channel: conv.channelId,
          limit: c.recent ? "15" : "200",
          ...(conv.historyCursor ? { cursor: conv.historyCursor } : {}),
          ...(oldest ? { oldest } : {}),
        });
        const rows = (r.messages ?? []).map((m) => messageRow(conv.channelId, m)).filter((x) => x !== null);
        // Recent window: threads would cost more of the same 1/minute budget.
        imported += await store.saveMessages(org, c.recent ? rows.map((m) => ({ ...m, repliesDone: true })) : rows);
        const next = !c.recent && r.has_more ? (r.response_metadata?.next_cursor ?? "") : "";
        await store.setHistory(org, conv.channelId, { historyCursor: next || null, historyDone: !next, error: null });
      } catch (err) {
        if (err instanceof RateLimited) throw err;
        const code = err instanceof Error ? err.message : String(err);
        if (FATAL.includes(code)) throw err;
        // not_in_channel, channel_not_found, missing_scope…: note it and move on.
        await store.setHistory(org, conv.channelId, { historyCursor: null, historyDone: true, error: code });
      }
      await save({});

      // 4. Threads in what we have so far.
      while (timeLeft()) {
        const parent = await store.nextThread(org, reader);
        if (!parent) break;
        let rc = "";
        try {
          do {
            const r = await call<{ messages?: RawMessage[]; has_more?: boolean }>("conversations.replies", { channel: parent.channelId, ts: parent.ts, limit: "200", ...(rc ? { cursor: rc } : {}) });
            imported += await store.saveMessages(
              org,
              (r.messages ?? []).filter((m) => m.ts !== parent.ts).map((m) => messageRow(parent.channelId, m)).filter((x) => x !== null),
            );
            rc = r.has_more ? (r.response_metadata?.next_cursor ?? "") : "";
          } while (rc && timeLeft());
        } catch (err) {
          if (err instanceof RateLimited) throw err;
          const code = err instanceof Error ? err.message : String(err);
          if (FATAL.includes(code)) throw err;
          rc = ""; // thread_not_found etc.: skip it
        }
        if (!rc) await store.markThreadDone(org, parent.channelId, parent.ts);
        await save({});
      }
    }

    // Threads left over when a run ended mid-thread-loop and no conversation remains.
    let pendingThread = job.listDone ? await store.nextThread(org, reader) : null;
    while (pendingThread && timeLeft()) {
      const parent = pendingThread;
      let rc = "";
      try {
        do {
          const r = await call<{ messages?: RawMessage[]; has_more?: boolean }>("conversations.replies", { channel: parent.channelId, ts: parent.ts, limit: "200", ...(rc ? { cursor: rc } : {}) });
          imported += await store.saveMessages(org, (r.messages ?? []).filter((m) => m.ts !== parent.ts).map((m) => messageRow(parent.channelId, m)).filter((x) => x !== null));
          rc = r.has_more ? (r.response_metadata?.next_cursor ?? "") : "";
        } while (rc && timeLeft());
      } catch (err) {
        if (err instanceof RateLimited) throw err;
        const code = err instanceof Error ? err.message : String(err);
        if (FATAL.includes(code)) throw err;
        rc = "";
      }
      if (!rc) await store.markThreadDone(org, parent.channelId, parent.ts);
      await save({});
      pendingThread = await store.nextThread(org, reader);
    }

    const finished = job.listDone && timeLeft() && !pendingThread && !(await store.nextConversation(org, reader));
    await save(finished ? { status: "done", finishedAt: new Date(), lastError: null, retryAfter: null } : { status: "running" });
  } catch (err) {
    if (err instanceof RateLimited) {
      await save({ status: "rate_limited", retryAfter: new Date(Date.now() + err.seconds * 1000), rateLimitHits: c.rateLimitHits });
      return;
    }
    const message = err instanceof Error ? err.message : String(err);
    await save({ status: "error", lastError: message.slice(0, 300) });
  }
}

async function grantMembers(
  database: Db,
  store: SlackMemoryStore,
  call: <T>(method: string, params: Record<string, string>) => Promise<T & SlackResult>,
  org: string,
  channelId: string,
) {
  const ids: string[] = [];
  let cursor = "";
  do {
    const r = await call<{ members?: string[] }>("conversations.members", { channel: channelId, limit: "200", ...(cursor ? { cursor } : {}) });
    ids.push(...(r.members ?? []));
    cursor = r.response_metadata?.next_cursor ?? "";
  } while (cursor);
  if (!ids.length) return;
  const people = await database
    .select({ userId: slackConnections.userId })
    .from(slackConnections)
    .where(and(eq(slackConnections.organizationId, org), inArray(slackConnections.slackUserId, ids)));
  await store.grantAccess(org, channelId, people.map((p) => p.userId));
}

/** (Re)start the bot-side backfill for an org (public + invited channels). False if storage is off. */
export async function queueBotBackfill(organizationId: string, store: SlackMemoryStore = supabaseSlackStore): Promise<boolean> {
  const database = await ready();
  const [app] = await database.select().from(slackApps).where(eq(slackApps.organizationId, organizationId)).limit(1);
  if (!app?.botToken || !storeAllowed(app.teamId)) return false;
  const values = {
    organizationId, status: "queued", usersCursor: null, usersDone: false, listCursor: null, listDone: false,
    messagesImported: 0, apiCalls: 0, rateLimitHits: 0, lastError: null, retryAfter: null,
    startedAt: new Date(), updatedAt: new Date(), finishedAt: null,
  };
  await database.insert(slackBotBackfills).values(values).onConflictDoUpdate({ target: slackBotBackfills.organizationId, set: values });
  await store.reopenFor(organizationId, "bot");
  return true;
}

/** The bot backfill's state (counts only). */
export async function botProgress(organizationId: string) {
  const database = await ready();
  const [job] = await database.select().from(slackBotBackfills).where(eq(slackBotBackfills.organizationId, organizationId)).limit(1);
  if (!job) return null;
  const [r] = (await database.execute(sql`
    select count(*)::int total, count(*) filter (where history_done)::int done,
      (select count(*)::int from slack_messages m join slack_conversations c2 on c2.organization_id = m.organization_id and c2.channel_id = m.channel_id
        where m.organization_id = ${organizationId} and c2.bot_readable) stored
    from slack_conversations where organization_id = ${organizationId} and bot_readable`)) as unknown as { total: number; done: number; stored: number }[];
  return {
    status: job.status, conversationsTotal: r?.total ?? 0, conversationsDone: r?.done ?? 0, storedMessages: r?.stored ?? 0,
    apiCalls: job.apiCalls, rateLimitHits: job.rateLimitHits, lastError: job.lastError,
    startedAt: job.startedAt.toISOString(), finishedAt: job.finishedAt?.toISOString() ?? null,
  };
}

/** Removes everything Slack an org has (app, tokens, jobs, memory). Used by "등록 해제". */
export async function purgeSlack(organizationId: string, store: SlackMemoryStore = supabaseSlackStore) {
  const database = await ready();
  await store.purge(organizationId);
  await database.delete(slackBackfills).where(eq(slackBackfills.organizationId, organizationId));
  await database.delete(slackBotBackfills).where(eq(slackBotBackfills.organizationId, organizationId));
  await database.delete(slackConnections).where(eq(slackConnections.organizationId, organizationId));
  await database.delete(slackApps).where(eq(slackApps.organizationId, organizationId));
}
