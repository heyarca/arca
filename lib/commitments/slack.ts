/**
 * ARCA for Teams ↔ Slack, per person. Each customer creates its own in-house
 * Slack app from SLACK_MANIFEST (ARCA-team-standard-v1: the app lives in the
 * customer's workspace, not ours). The org admin pastes its Client ID/Secret
 * into ARCA; each member then authorizes with their own Slack account and can
 * pull messages that mention them into the company board.
 */

import { createCipheriv, createDecipheriv, createHash, createHmac, randomBytes, timingSafeEqual } from "node:crypto";
import { eq, sql } from "drizzle-orm";

import { db } from "@/lib/db/client";
import { slackApps, slackConnections, slackUsers } from "@/lib/db/schema";
import { ensureCommitmentSchema } from "./schema-bootstrap";

/** Read-only, everything a person can see (Min 11/5: staff pre-consented; the
 *  customer's own in-house app). Must stay a subset of the manifest's user scopes. */
export const SLACK_USER_SCOPES = [
  "search:read", "users:read", "users:read.email", "users.profile:read",
  "channels:read", "channels:history", "groups:read", "groups:history",
  "im:read", "im:history", "mpim:read", "mpim:history",
  "files:read", "reactions:read", "team:read", "usergroups:read",
  "bookmarks:read", "pins:read", "links:read", "remote_files:read", "emoji:read",
];
export const SLACK_BOT_SCOPES = [
  "channels:read", "channels:history", "channels:join", "groups:read", "groups:history",
  "im:read", "im:history", "mpim:read", "mpim:history", "users:read", "users:read.email",
  "files:read", "reactions:read", "team:read", "usergroups:read",
];
export const SLACK_MESSAGE_EVENTS = ["message.channels", "message.groups", "message.im", "message.mpim"];

export const slackEventsUrl = (origin: string) => `${origin}/api/arca/slack/events`;

export function slackRedirectUri(origin: string) {
  return `${origin}/api/arca/slack/callback`;
}

/** What the customer's Slack admin pastes into "Create app → From a manifest".
 *  No write scopes: ARCA never posts. Events stream new messages after the backfill. */
export function slackManifest(origin: string) {
  return {
    display_information: {
      name: "ARCA for Teams",
      description: "업무 기록을 읽어 회사 기억과 할 일로 정리해요. Slack에 글을 쓰지 않아요.",
      background_color: "#e8590c",
    },
    features: { bot_user: { display_name: "ARCA", always_online: true } },
    oauth_config: {
      redirect_urls: [slackRedirectUri(origin)],
      scopes: { user: SLACK_USER_SCOPES, bot: SLACK_BOT_SCOPES },
    },
    settings: {
      event_subscriptions: { request_url: slackEventsUrl(origin), user_events: SLACK_MESSAGE_EVENTS, bot_events: SLACK_MESSAGE_EVENTS },
      org_deploy_enabled: false,
      socket_mode_enabled: false,
      token_rotation_enabled: false,
    },
  };
}

/* ---------- sealing: AES-256-GCM, key derived from the session secret ---------- */

function key() {
  const secret = process.env.ARCA_SESSION_SECRET?.trim();
  if (!secret) throw new Error("ARCA_SESSION_SECRET is not set.");
  return createHash("sha256").update(`arca-slack:${secret}`).digest();
}

export function seal(plain: string): string {
  const iv = randomBytes(12);
  const c = createCipheriv("aes-256-gcm", key(), iv);
  const body = Buffer.concat([c.update(plain, "utf8"), c.final()]);
  return ["v1", iv.toString("base64url"), c.getAuthTag().toString("base64url"), body.toString("base64url")].join(".");
}

export function unseal(sealed: string): string {
  const [v, iv, tag, body] = sealed.split(".");
  if (v !== "v1") throw new Error("unknown seal");
  const d = createDecipheriv("aes-256-gcm", key(), Buffer.from(iv, "base64url"));
  d.setAuthTag(Buffer.from(tag, "base64url"));
  return Buffer.concat([d.update(Buffer.from(body, "base64url")), d.final()]).toString("utf8");
}

/* ---------- OAuth state: who is connecting, signed, 10 minutes ---------- */

export function signState(userId: string, organizationId: string): string {
  const payload = Buffer.from(JSON.stringify({ u: userId, o: organizationId, e: Date.now() + 10 * 60_000 })).toString("base64url");
  return `${payload}.${createHmac("sha256", key()).update(payload).digest("base64url")}`;
}

export function verifyState(state: string): { userId: string; organizationId: string } | null {
  const [payload, mac] = state.split(".");
  if (!payload || !mac) return null;
  const want = createHmac("sha256", key()).update(payload).digest();
  const got = Buffer.from(mac, "base64url");
  if (got.length !== want.length || !timingSafeEqual(got, want)) return null;
  const { u, o, e } = JSON.parse(Buffer.from(payload, "base64url").toString("utf8"));
  return Date.now() < e ? { userId: u, organizationId: o } : null;
}

/* ---------- storage ---------- */

async function ready() {
  const database = db();
  if (!database) throw new Error("DATABASE_URL is not set.");
  await ensureCommitmentSchema();
  return database;
}

export async function getSlackApp(organizationId: string) {
  const database = await ready();
  const [row] = await database.select().from(slackApps).where(eq(slackApps.organizationId, organizationId)).limit(1);
  return row ?? null;
}

export async function saveSlackApp(organizationId: string, userId: string, clientId: string, clientSecret: string, signingSecret: string | null) {
  const database = await ready();
  const values = {
    organizationId, clientId, clientSecret: seal(clientSecret), signingSecret: signingSecret ? seal(signingSecret) : null,
    createdBy: userId, teamId: null, teamName: null, teamDomain: null, botToken: null, botUserId: null, botJoinedAt: null,
  };
  await database.insert(slackApps).values(values).onConflictDoUpdate({ target: slackApps.organizationId, set: values });
  // New app credentials: tokens from the old app are for a different app.
  await database.delete(slackConnections).where(eq(slackConnections.organizationId, organizationId));
}

export async function getConnection(userId: string) {
  const database = await ready();
  const [row] = await database.select().from(slackConnections).where(eq(slackConnections.userId, userId)).limit(1);
  return row ?? null;
}

export async function deleteConnection(userId: string) {
  const database = await ready();
  await database.delete(slackConnections).where(eq(slackConnections.userId, userId));
}

/* ---------- Slack Web API ---------- */

async function slack<T>(method: string, token: string | null, params: Record<string, string>): Promise<T & { ok: boolean; error?: string }> {
  const res = await fetch(`https://slack.com/api/${method}`, {
    method: "POST",
    headers: { "content-type": "application/x-www-form-urlencoded", ...(token ? { authorization: `Bearer ${token}` } : {}) },
    body: new URLSearchParams(params),
  });
  return res.json();
}

/** The OAuth redirect: trade the code for this person's user token and keep it sealed. */
export async function completeOAuth(state: { userId: string; organizationId: string }, code: string, origin: string) {
  const app = await getSlackApp(state.organizationId);
  if (!app) throw new Error("이 팀에는 아직 Slack 앱이 등록되지 않았어요.");
  const r = await slack<{
    access_token?: string;
    bot_user_id?: string;
    authed_user?: { id: string; access_token?: string; scope?: string };
    team?: { id: string; name?: string };
  }>("oauth.v2.access", null, {
    client_id: app.clientId,
    client_secret: unseal(app.clientSecret),
    code,
    redirect_uri: slackRedirectUri(origin),
  });
  const token = r.authed_user?.access_token;
  if (!r.ok || !token || !r.authed_user || !r.team) throw new Error(`Slack 연결 실패: ${r.error ?? "토큰 없음"}`);
  // One workspace per org: the first connection names it, later ones must match.
  if (app.teamId && app.teamId !== r.team.id) throw new Error("이 팀에 등록된 Slack 워크스페이스가 아니에요.");
  const database = await ready();
  // The admin's connect also installs the bot: keep its token for channels:join.
  if (r.access_token && r.bot_user_id) {
    await database
      .update(slackApps)
      .set({ botToken: seal(r.access_token), botUserId: r.bot_user_id, botJoinedAt: null })
      .where(eq(slackApps.organizationId, state.organizationId));
  }
  if (!app.teamId || !app.teamDomain) {
    // Domain for permalinks (https://<domain>.slack.com/archives/…).
    const t = await slack<{ team?: { domain?: string } }>("team.info", token, {});
    await database
      .update(slackApps)
      .set({ teamId: r.team.id, teamName: r.team.name ?? null, teamDomain: t.team?.domain ?? null })
      .where(eq(slackApps.organizationId, state.organizationId));
  }
  const values = {
    userId: state.userId,
    organizationId: state.organizationId,
    teamId: r.team.id,
    teamName: r.team.name ?? null,
    slackUserId: r.authed_user.id,
    accessToken: seal(token),
    scope: r.authed_user.scope ?? null,
  };
  await database.insert(slackConnections).values(values).onConflictDoUpdate({ target: slackConnections.userId, set: values });
  return { teamName: r.team.name ?? null };
}

export type SlackItem = { id: string; text: string; from: string | null; channel: string | null; permalink: string; at: string };

/** Messages from the last two weeks that are for this person: they mention them,
 *  or someone wrote to them in a DM. Only conversations they can see. */
export async function mentionsFor(member: { userId: string; organizationId: string }, conn: { slackUserId: string }, days = 14): Promise<SlackItem[]> {
  const database = await ready();
  const app = await getSlackApp(member.organizationId);
  const since = new Date(Date.now() - days * 86400_000);
  const rows = (await database.execute(sql`
    select m.channel_id, m.ts, m.thread_ts, m.text, m.at, m.slack_user_id, u.name as from_name, c.name as channel_name, c.kind
    from slack_messages m
    join slack_conversations c on c.organization_id = m.organization_id and c.channel_id = m.channel_id
    left join slack_users u on u.organization_id = m.organization_id and u.slack_user_id = m.slack_user_id
    where m.organization_id = ${member.organizationId} and m.at >= ${since.toISOString()}::timestamptz
      and m.slack_user_id is distinct from ${conn.slackUserId}
      and (m.text like ${`%<@${conn.slackUserId}>%`} or c.kind = 'im')
      and (c.kind = 'public' or exists (select 1 from slack_conversation_access a
            where a.organization_id = m.organization_id and a.channel_id = m.channel_id and a.user_id = ${member.userId}))
    order by m.at desc limit 60`)) as unknown as {
    channel_id: string; ts: string; thread_ts: string | null; text: string; at: Date | string; from_name: string | null; channel_name: string | null; kind: string;
  }[];
  const names = new Map(
    (await database.select().from(slackUsers).where(eq(slackUsers.organizationId, member.organizationId))).map((u) => [u.slackUserId, u.name]),
  );
  const domain = app?.teamDomain ?? "app";
  return rows.map((m) => ({
    id: `${m.channel_id}:${m.ts}`,
    text: readable(m.text, names),
    from: m.from_name,
    channel: m.kind === "im" ? "DM" : m.kind === "mpim" ? "그룹 DM" : m.channel_name ? `#${m.channel_name}` : null,
    permalink: `https://${domain}.slack.com/archives/${m.channel_id}/p${m.ts.replace(".", "")}${m.thread_ts && m.thread_ts !== m.ts ? `?thread_ts=${m.thread_ts}&cid=${m.channel_id}` : ""}`,
    at: new Date(m.at).toISOString(),
  }));
}

/** Slack mrkdwn → plain text: <@U…> to names, links to their labels. */
export function readable(text: string, names: Map<string, string>) {
  return text
    .replace(/<@([A-Z0-9]+)(\|[^>]*)?>/g, (_, id) => `@${names.get(id) ?? id}`)
    .replace(/<#[A-Z0-9]+\|([^>]+)>/g, "#$1")
    .replace(/<!(here|channel|everyone)>/g, "@$1")
    .replace(/<(https?:[^|>]+)\|([^>]+)>/g, "$2")
    .replace(/<(https?:[^>]+)>/g, "$1")
    .replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&amp;/g, "&")
    .trim();
}
