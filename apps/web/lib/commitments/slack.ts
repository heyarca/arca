/**
 * ARCA for Teams ↔ Slack, per person. Each customer creates its own in-house
 * Slack app from SLACK_MANIFEST (ARCA-team-standard-v1: the app lives in the
 * customer's workspace, not ours). The org admin pastes its Client ID/Secret
 * into ARCA; each member then authorizes with their own Slack account and can
 * pull messages that mention them into the company board.
 */

import { createCipheriv, createDecipheriv, createHash, createHmac, randomBytes, timingSafeEqual } from "node:crypto";
import { and, eq, gt, isNull } from "drizzle-orm";

import { db } from "@/lib/db/client";
import { slackApps, slackConnections, slackGlobalApp, slackRegistrationLinks } from "@/lib/db/schema";
import { storeAllowed, supabaseSlackStore, type SlackMemoryStore } from "./slack-store";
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
      name: "Arca for Teams",
      description: "업무 기록을 읽어 회사 기억과 할 일로 정리해요. Slack에 글을 쓰지 않아요.",
      background_color: "#e8590c",
    },
    features: { bot_user: { display_name: "Arca", always_online: true } },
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

export function signState(userId: string, organizationId: string, install = false): string {
  const payload = Buffer.from(JSON.stringify({ u: userId, o: organizationId, e: Date.now() + 10 * 60_000, ...(install ? { i: 1 } : {}) })).toString("base64url");
  return `${payload}.${createHmac("sha256", key()).update(payload).digest("base64url")}`;
}

export function verifyState(state: string): { userId: string; organizationId: string; install?: boolean } | null {
  const [payload, mac] = state.split(".");
  if (!payload || !mac) return null;
  const want = createHmac("sha256", key()).update(payload).digest();
  const got = Buffer.from(mac, "base64url");
  if (got.length !== want.length || !timingSafeEqual(got, want)) return null;
  const { u, o, e, i } = JSON.parse(Buffer.from(payload, "base64url").toString("utf8"));
  return Date.now() < e ? { userId: u, organizationId: o, install: i === 1 } : null;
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

export async function getGlobalApp() {
  const database = await ready();
  const [row] = await database.select().from(slackGlobalApp).where(eq(slackGlobalApp.id, "default")).limit(1);
  return row ?? null;
}

/* ---------- one-time registration links ---------- */

const hashToken = (t: string) => createHash("sha256").update(t).digest("hex");

export async function createRegistrationLink(origin: string, kind: "org" | "distributed", organizationId: string | null, createdBy: string | null) {
  const token = randomBytes(24).toString("base64url");
  await (await ready()).insert(slackRegistrationLinks).values({
    tokenHash: hashToken(token), kind, organizationId, createdBy, expiresAt: new Date(Date.now() + 24 * 3600_000),
  });
  return `${origin}/teams/slack-register/${token}`;
}

export async function registrationLink(token: string) {
  const [row] = await (await ready()).select().from(slackRegistrationLinks).where(eq(slackRegistrationLinks.tokenHash, hashToken(token))).limit(1);
  if (!row || row.usedAt || row.expiresAt < new Date()) return null;
  return row;
}

/** Uses the link once: stores the credentials sealed. Returns false if the link is gone. */
export async function redeemRegistrationLink(token: string, creds: { clientId: string; clientSecret: string; signingSecret: string; botToken?: string | null }) {
  const database = await ready();
  // Claim first, so two submits can't both use it.
  const [row] = await database
    .update(slackRegistrationLinks)
    .set({ usedAt: new Date() })
    .where(and(eq(slackRegistrationLinks.tokenHash, hashToken(token)), isNull(slackRegistrationLinks.usedAt), gt(slackRegistrationLinks.expiresAt, new Date())))
    .returning();
  if (!row) return false;
  if (row.kind === "distributed") {
    const values = { id: "default", clientId: creds.clientId, clientSecret: seal(creds.clientSecret), signingSecret: seal(creds.signingSecret), updatedAt: new Date() };
    await database.insert(slackGlobalApp).values(values).onConflictDoUpdate({ target: slackGlobalApp.id, set: values });
  } else {
    await saveSlackApp(row.organizationId!, row.createdBy!, creds.clientId, creds.clientSecret, creds.signingSecret);
    // The in-house app's bot (installed by its owner): lets ARCA join public channels for live events.
    if (creds.botToken) {
      const auth = await slack<{ user_id?: string; team_id?: string; url?: string }>("auth.test", creds.botToken, {});
      if (auth.ok) {
        await database
          .update(slackApps)
          .set({ botToken: seal(creds.botToken), botUserId: auth.user_id ?? null, botJoinedAt: null, teamId: auth.team_id ?? null, teamDomain: auth.url ? new URL(auth.url).hostname.split(".")[0] : null })
          .where(eq(slackApps.organizationId, row.organizationId!));
      }
    }
  }
  return true;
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
export async function completeOAuth(state: { userId: string; organizationId: string; install?: boolean }, code: string, origin: string) {
  // "Add to Slack": the org has no in-house app, so it gets a copy of our distributed app's credentials.
  if (state.install && !(await getSlackApp(state.organizationId))) {
    const global = await getGlobalApp();
    if (!global) throw new Error("Arca Slack 앱이 아직 준비되지 않았어요.");
    await (await ready()).insert(slackApps).values({
      organizationId: state.organizationId, clientId: global.clientId, clientSecret: global.clientSecret,
      signingSecret: global.signingSecret, createdBy: state.userId, distributed: true,
    }).onConflictDoNothing();
  }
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
 *  or someone wrote to them in a DM. Stored memory when this team may be stored
 *  here; otherwise a live search with the person's own token (nothing kept). */
export async function mentionsFor(
  member: { userId: string; organizationId: string },
  conn: { slackUserId: string; accessToken: string },
  days = 14,
  store: SlackMemoryStore = supabaseSlackStore,
): Promise<SlackItem[]> {
  const app = await getSlackApp(member.organizationId);
  const domain = app?.teamDomain ?? "app";
  const link = (channelId: string, ts: string, threadTs: string | null) =>
    `https://${domain}.slack.com/archives/${channelId}/p${ts.replace(".", "")}${threadTs && threadTs !== ts ? `?thread_ts=${threadTs}&cid=${channelId}` : ""}`;
  if (storeAllowed(app?.teamId)) {
    const [rows, names] = await Promise.all([
      store.forMe(member.organizationId, member.userId, conn.slackUserId, new Date(Date.now() - days * 86400_000), 60),
      store.names(member.organizationId),
    ]);
    return rows.map((m) => ({
      id: `${m.channelId}:${m.ts}`,
      text: readable(m.text, names),
      from: m.fromName,
      channel: m.kind === "im" ? "DM" : m.kind === "mpim" ? "그룹 DM" : m.channelName ? `#${m.channelName}` : null,
      permalink: link(m.channelId, m.ts, m.threadTs),
      at: m.at.toISOString(),
    }));
  }
  return liveMentions(conn, days);
}

type SearchMatch = { ts: string; text: string; user?: string; username?: string; permalink: string; channel?: { id: string; name?: string; is_im?: boolean } };

/** search.messages with the person's own token: mentions of them, newest first. */
async function liveMentions(conn: { slackUserId: string; accessToken: string }, days: number): Promise<SlackItem[]> {
  const token = unseal(conn.accessToken);
  const after = new Date(Date.now() - days * 86400_000).toISOString().slice(0, 10);
  const r = await slack<{ messages?: { matches?: SearchMatch[] } }>("search.messages", token, {
    query: `<@${conn.slackUserId}> after:${after}`,
    sort: "timestamp",
    sort_dir: "desc",
    count: "40",
  });
  if (!r.ok) throw new Error(`Slack 검색 실패: ${r.error}`);
  const matches = (r.messages?.matches ?? []).filter((m) => m.user !== conn.slackUserId);
  const ids = [...new Set(matches.flatMap((m) => [m.user, ...[...m.text.matchAll(/<@([A-Z0-9]+)>/g)].map((x) => x[1])]).filter(Boolean))] as string[];
  const names = new Map<string, string>();
  await Promise.all(
    ids.slice(0, 40).map(async (id) => {
      const u = await slack<{ user?: { real_name?: string; name?: string; profile?: { display_name?: string } } }>("users.info", token, { user: id });
      if (u.ok && u.user) names.set(id, u.user.profile?.display_name || u.user.real_name || u.user.name || id);
    }),
  );
  return matches.map((m) => ({
    id: `${m.channel?.id ?? ""}:${m.ts}`,
    text: readable(m.text, names),
    from: (m.user && names.get(m.user)) || m.username || null,
    channel: m.channel?.is_im ? "DM" : m.channel?.name ? `#${m.channel.name}` : null,
    permalink: m.permalink,
    at: new Date(Number(m.ts) * 1000).toISOString(),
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
