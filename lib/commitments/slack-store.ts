/**
 * Where Slack company memory lives. Ingest (slack-sync.ts) and the events
 * endpoint only talk to this interface, so the destination can move — e.g. to
 * the customer's own Mac Studio (intent/arca-teams-local-brain) — without
 * touching ingest or derivation. `supabaseSlackStore` is the current one.
 *
 * Content = people names, conversation names, who can see what, messages.
 * Job bookkeeping (cursors, counts, leases in slack_backfills) is not content
 * and stays with the runner.
 */

import { and, eq, sql } from "drizzle-orm";

import { db } from "@/lib/db/client";
import { slackConversationAccess, slackConversations, slackMessages, slackUsers } from "@/lib/db/schema";
import { ensureCommitmentSchema } from "./schema-bootstrap";

/** Slack teams whose memory may be stored in this (our) database: comma-separated
 *  team ids in ARCA_SLACK_STORE_TEAMS. Unset = none, so a customer's history never
 *  lands here before Min decides where company brains live. */
export function storeAllowed(teamId: string | null | undefined): boolean {
  if (!teamId) return false;
  return (process.env.ARCA_SLACK_STORE_TEAMS ?? "").split(",").map((s) => s.trim()).includes(teamId);
}

export type MessageRow = {
  channelId: string;
  ts: string;
  threadTs: string | null;
  slackUserId: string | null;
  text: string;
  replyCount: number;
  repliesDone: boolean;
  at: Date;
};

/** "shared" = Slack Connect channel with other companies: listed, never read or stored. */
export type ConversationKind = "public" | "private" | "mpim" | "im" | "shared";

export type ForMeRow = {
  channelId: string;
  ts: string;
  threadTs: string | null;
  text: string;
  at: Date;
  fromName: string | null;
  channelName: string | null;
  kind: ConversationKind;
};

/** Who is reading: a connected person (their token) or the org's bot. */
export type Reader = { userId: string } | "bot";

export interface SlackMemoryStore {
  upsertPeople(org: string, people: { slackUserId: string; name: string }[]): Promise<void>;
  /** Conversations a reader listed. A person's listing also records that they can see them;
   *  the bot's marks them bot-readable (who may see private ones is granted separately). */
  addConversations(org: string, reader: Reader, convs: { channelId: string; name: string | null; kind: ConversationKind }[]): Promise<void>;
  /** A conversation seen via an event (known done: history came from the backfill or starts now). */
  ensureConversation(org: string, channelId: string, kind: ConversationKind): Promise<void>;
  grantAccess(org: string, channelId: string, userIds: string[]): Promise<void>;
  /** Slack Connect channels shared with other companies are never stored. */
  isExcluded(org: string, channelId: string): Promise<boolean>;
  /** Re-run: re-check everything this person can see for newer messages. */
  reopenFor(org: string, reader: Reader): Promise<void>;
  nextConversation(org: string, reader: Reader): Promise<{ channelId: string; historyCursor: string | null } | null>;
  latestTopLevelTs(org: string, channelId: string): Promise<string | null>;
  setHistory(org: string, channelId: string, state: { historyCursor: string | null; historyDone: boolean; error: string | null }): Promise<void>;
  /** Idempotent on (channel, ts); returns how many were new. */
  saveMessages(org: string, rows: MessageRow[]): Promise<number>;
  nextThread(org: string, reader: Reader): Promise<{ channelId: string; ts: string } | null>;
  markThreadDone(org: string, channelId: string, ts: string): Promise<void>;
  editMessage(org: string, channelId: string, ts: string, text: string): Promise<void>;
  deleteMessage(org: string, channelId: string, ts: string): Promise<void>;
  /** Messages for this person: mentions of them or DMs to them, only from conversations they can see. */
  forMe(org: string, userId: string, slackUserId: string, since: Date, limit: number): Promise<ForMeRow[]>;
  names(org: string): Promise<Map<string, string>>;
  /** Conversation and message counts (no content), for one person or the whole org. */
  counts(org: string, userId: string | null): Promise<{ total: number; done: number; stored: number }>;
  purge(org: string): Promise<void>;
}

async function ready() {
  const database = db();
  if (!database) throw new Error("DATABASE_URL is not set.");
  await ensureCommitmentSchema();
  return database;
}

const visibleTo = (org: string, userId: string) =>
  sql`select channel_id from slack_conversation_access a where a.organization_id = ${org} and a.user_id = ${userId}`;
const readable = (org: string, reader: Reader) =>
  reader === "bot" ? sql`select channel_id from slack_conversations b where b.organization_id = ${org} and b.bot_readable` : visibleTo(org, reader.userId);

export const supabaseSlackStore: SlackMemoryStore = {
  async upsertPeople(org, people) {
    if (!people.length) return;
    await (await ready())
      .insert(slackUsers)
      .values(people.map((p) => ({ organizationId: org, ...p })))
      .onConflictDoUpdate({ target: [slackUsers.organizationId, slackUsers.slackUserId], set: { name: sql`excluded.name` } });
  },

  async addConversations(org, reader, convs) {
    if (!convs.length) return;
    const database = await ready();
    if (reader === "bot") {
      await database
        .insert(slackConversations)
        .values(convs.map((c) => ({ organizationId: org, ...c, botReadable: true })))
        .onConflictDoUpdate({ target: [slackConversations.organizationId, slackConversations.channelId], set: { botReadable: true } });
      return;
    }
    await database.insert(slackConversations).values(convs.map((c) => ({ organizationId: org, ...c }))).onConflictDoNothing();
    await database
      .insert(slackConversationAccess)
      .values(convs.map((c) => ({ organizationId: org, channelId: c.channelId, userId: reader.userId })))
      .onConflictDoNothing();
  },

  async ensureConversation(org, channelId, kind) {
    await (await ready()).insert(slackConversations).values({ organizationId: org, channelId, kind, historyDone: true }).onConflictDoNothing();
  },

  async grantAccess(org, channelId, userIds) {
    if (!userIds.length) return;
    await (await ready())
      .insert(slackConversationAccess)
      .values(userIds.map((userId) => ({ organizationId: org, channelId, userId })))
      .onConflictDoNothing();
  },

  async isExcluded(org, channelId) {
    const [c] = await (await ready())
      .select({ kind: slackConversations.kind })
      .from(slackConversations)
      .where(and(eq(slackConversations.organizationId, org), eq(slackConversations.channelId, channelId)))
      .limit(1);
    return c?.kind === "shared";
  },

  async reopenFor(org, reader) {
    await (await ready())
      .update(slackConversations)
      .set({ historyDone: false, historyCursor: null })
      .where(and(eq(slackConversations.organizationId, org), sql`${slackConversations.channelId} in (${readable(org, reader)})`));
  },

  async nextConversation(org, reader) {
    const [c] = await (await ready())
      .select({ channelId: slackConversations.channelId, historyCursor: slackConversations.historyCursor })
      .from(slackConversations)
      .where(and(eq(slackConversations.organizationId, org), eq(slackConversations.historyDone, false), sql`${slackConversations.kind} <> 'shared'`, sql`${slackConversations.channelId} in (${readable(org, reader)})`))
      .limit(1);
    return c ?? null;
  },

  async latestTopLevelTs(org, channelId) {
    const [r] = (await (await ready()).execute(
      sql`select max(ts) ts from slack_messages where organization_id = ${org} and channel_id = ${channelId} and (thread_ts is null or thread_ts = ts)`,
    )) as unknown as { ts: string | null }[];
    return r?.ts ?? null;
  },

  async setHistory(org, channelId, state) {
    await (await ready())
      .update(slackConversations)
      .set({ ...state, updatedAt: new Date() })
      .where(and(eq(slackConversations.organizationId, org), eq(slackConversations.channelId, channelId)));
  },

  async saveMessages(org, rows) {
    if (!rows.length) return 0;
    const inserted = await (await ready())
      .insert(slackMessages)
      .values(rows.map((r) => ({ organizationId: org, ...r })))
      .onConflictDoNothing()
      .returning({ ts: slackMessages.ts });
    return inserted.length;
  },

  async nextThread(org, reader) {
    const [p] = await (await ready())
      .select({ channelId: slackMessages.channelId, ts: slackMessages.ts })
      .from(slackMessages)
      .where(and(eq(slackMessages.organizationId, org), eq(slackMessages.repliesDone, false), sql`${slackMessages.channelId} in (${readable(org, reader)})`))
      .limit(1);
    return p ?? null;
  },

  async markThreadDone(org, channelId, ts) {
    await (await ready())
      .update(slackMessages)
      .set({ repliesDone: true })
      .where(and(eq(slackMessages.organizationId, org), eq(slackMessages.channelId, channelId), eq(slackMessages.ts, ts)));
  },

  async editMessage(org, channelId, ts, text) {
    await (await ready())
      .update(slackMessages)
      .set({ text: text.slice(0, 40000) })
      .where(and(eq(slackMessages.organizationId, org), eq(slackMessages.channelId, channelId), eq(slackMessages.ts, ts)));
  },

  async deleteMessage(org, channelId, ts) {
    await (await ready())
      .delete(slackMessages)
      .where(and(eq(slackMessages.organizationId, org), eq(slackMessages.channelId, channelId), eq(slackMessages.ts, ts)));
  },

  async forMe(org, userId, slackUserId, since, limit) {
    const rows = (await (await ready()).execute(sql`
      select m.channel_id, m.ts, m.thread_ts, m.text, m.at, u.name as from_name, c.name as channel_name, c.kind
      from slack_messages m
      join slack_conversations c on c.organization_id = m.organization_id and c.channel_id = m.channel_id
      left join slack_users u on u.organization_id = m.organization_id and u.slack_user_id = m.slack_user_id
      where m.organization_id = ${org} and m.at >= ${since.toISOString()}::timestamptz
        and m.slack_user_id is distinct from ${slackUserId}
        and (m.text like ${`%<@${slackUserId}>%`} or c.kind = 'im')
        and (c.kind = 'public' or m.channel_id in (${visibleTo(org, userId)}))
      order by m.at desc limit ${limit}`)) as unknown as {
      channel_id: string; ts: string; thread_ts: string | null; text: string; at: Date | string; from_name: string | null; channel_name: string | null; kind: ConversationKind;
    }[];
    return rows.map((r) => ({
      channelId: r.channel_id, ts: r.ts, threadTs: r.thread_ts, text: r.text, at: new Date(r.at), fromName: r.from_name, channelName: r.channel_name, kind: r.kind,
    }));
  },

  async names(org) {
    const rows = await (await ready()).select().from(slackUsers).where(eq(slackUsers.organizationId, org));
    return new Map(rows.map((u) => [u.slackUserId, u.name]));
  },

  async counts(org, userId) {
    const scope = userId ? sql`c.channel_id in (${visibleTo(org, userId)})` : sql`true`;
    const [r] = (await (await ready()).execute(sql`
      select count(*)::int total,
             count(*) filter (where c.history_done and not exists (
               select 1 from slack_messages m where m.organization_id = c.organization_id and m.channel_id = c.channel_id and not m.replies_done))::int done,
             (select count(*)::int from slack_messages m where m.organization_id = ${org}
                and ${userId ? sql`m.channel_id in (${visibleTo(org, userId)})` : sql`true`}) stored
      from slack_conversations c where c.organization_id = ${org} and ${scope}`)) as unknown as { total: number; done: number; stored: number }[];
    return { total: r?.total ?? 0, done: r?.done ?? 0, stored: r?.stored ?? 0 };
  },

  async purge(org) {
    const database = await ready();
    await database.delete(slackMessages).where(eq(slackMessages.organizationId, org));
    await database.delete(slackConversationAccess).where(eq(slackConversationAccess.organizationId, org));
    await database.delete(slackConversations).where(eq(slackConversations.organizationId, org));
    await database.delete(slackUsers).where(eq(slackUsers.organizationId, org));
  },
};

