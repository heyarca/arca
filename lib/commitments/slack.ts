/**
 * ARCA for Teams ↔ Slack, per person. Each customer creates its own in-house
 * Slack app from SLACK_MANIFEST (ARCA-team-standard-v1: the app lives in the
 * customer's workspace, not ours). The org admin pastes its Client ID/Secret
 * into ARCA; each member then authorizes with their own Slack account and can
 * pull messages that mention them into the company board.
 */

import { createCipheriv, createDecipheriv, createHash, createHmac, randomBytes, timingSafeEqual } from "node:crypto";
import { eq } from "drizzle-orm";

import { db } from "@/lib/db/client";
import { slackApps, slackConnections } from "@/lib/db/schema";
import { ensureCommitmentSchema } from "./schema-bootstrap";

export const SLACK_USER_SCOPES = ["search:read", "users:read"];

export function slackRedirectUri(origin: string) {
  return `${origin}/api/arca/slack/callback`;
}

/** What the customer's Slack admin pastes into "Create app → From a manifest". */
export function slackManifest(origin: string) {
  return {
    display_information: {
      name: "ARCA for Teams",
      description: "나를 멘션한 Slack 메시지를 ARCA 회사 할 일로 가져와요.",
      background_color: "#e8590c",
    },
    oauth_config: {
      redirect_urls: [slackRedirectUri(origin)],
      scopes: { user: SLACK_USER_SCOPES },
    },
    settings: { org_deploy_enabled: false, socket_mode_enabled: false, token_rotation_enabled: false },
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

export async function saveSlackApp(organizationId: string, userId: string, clientId: string, clientSecret: string) {
  const database = await ready();
  const values = { organizationId, clientId, clientSecret: seal(clientSecret), createdBy: userId, teamId: null, teamName: null };
  await database.insert(slackApps).values(values).onConflictDoUpdate({ target: slackApps.organizationId, set: values });
  // New app credentials: tokens from the old app are for a different app.
  await database.delete(slackConnections).where(eq(slackConnections.organizationId, organizationId));
}

export async function deleteSlackApp(organizationId: string) {
  const database = await ready();
  await database.delete(slackConnections).where(eq(slackConnections.organizationId, organizationId));
  await database.delete(slackApps).where(eq(slackApps.organizationId, organizationId));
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
  if (!app.teamId) {
    await database.update(slackApps).set({ teamId: r.team.id, teamName: r.team.name ?? null }).where(eq(slackApps.organizationId, state.organizationId));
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

type SearchMatch = {
  ts: string;
  text: string;
  user?: string;
  username?: string;
  permalink: string;
  channel?: { id: string; name?: string; is_im?: boolean };
};

/** Recent messages that mention this person (newest first), not written by them. */
export async function mentionsFor(conn: { accessToken: string; slackUserId: string }, days = 14): Promise<SlackItem[]> {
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
  // Show names, not <@U…> ids.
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
    text: m.text
      .replace(/<@([A-Z0-9]+)(\|[^>]*)?>/g, (_, id) => `@${names.get(id) ?? id}`)
      .replace(/<(https?:[^|>]+)\|([^>]+)>/g, "$2")
      .replace(/<(https?:[^>]+)>/g, "$1")
      .replace(/&lt;/g, "<").replace(/&gt;/g, ">").replace(/&amp;/g, "&")
      .trim(),
    from: (m.user && names.get(m.user)) || m.username || null,
    channel: m.channel?.is_im ? "DM" : m.channel?.name ? `#${m.channel.name}` : null,
    permalink: m.permalink,
    at: new Date(Number(m.ts) * 1000).toISOString(),
  }));
}
