// Local end-to-end of the Slack backfill against a throwaway Postgres and a fake Slack.
// DATABASE_URL=postgres://…local… ARCA_SESSION_SECRET=… ARCA_SLACK_STORE_TEAMS=TFAKE npx tsx scripts/slack-sync-local.mts
import assert from "node:assert/strict";
import { sql } from "drizzle-orm";

import { db } from "@/lib/db/client";
import { seal } from "@/lib/commitments/slack";
import { mentionsFor } from "@/lib/commitments/slack";
import { progress, queueBackfill, runBackfills } from "@/lib/commitments/slack-sync";
import { supabaseSlackStore } from "@/lib/commitments/slack-store";

const d = db()!;
const q = async (s: string) => (await d.execute(sql.raw(s))) as unknown as Record<string, unknown>[];
const [org] = await q(`insert into organizations(name) values ('slack-e2e') returning id`);
const O = org.id as string;
const [a] = await q(`insert into users(email, organization_id) values ('a-${Date.now()}@e2e.test', '${O}') returning id`);
const [b] = await q(`insert into users(email, organization_id) values ('b-${Date.now()}@e2e.test', '${O}') returning id`);
const A = a.id as string, B = b.id as string;
await queueBackfill(A, O).then((ok) => assert.equal(ok, false, "no app yet → not allowed"));
await d.execute(sql`insert into slack_apps(organization_id, client_id, client_secret, team_id, team_domain) values (${O}, '1.2', ${seal("x")}, 'TFAKE', 'fake')`);
for (const [u, su] of [[A, "UA"], [B, "UB"]]) {
  await d.execute(sql`insert into slack_connections(user_id, organization_id, team_id, slack_user_id, access_token) values (${u}, ${O}, 'TFAKE', ${su}, ${seal("tok-" + su)})`);
}

// Fake Slack: A sees #general + a DM with B; B sees #general only. History pages of 2; one 429.
let calls = 0, throttled = false;
const T0 = Math.floor(Date.now() / 1000) - 3600; // an hour ago, inside the 14-day window
const t = (n: number) => `${T0 + n}.000100`;
const hist: Record<string, { ts: string; user: string; text: string; thread_ts?: string; reply_count?: number }[]> = {
  CGEN: [
    { ts: t(1), user: "UB", text: "<@UA> 견적서 금요일까지 부탁해요" },
    { ts: t(2), user: "UA", text: "네", thread_ts: t(2), reply_count: 1 },
    { ts: t(3), user: "UB", text: "회의는 3시" },
  ],
  DAB: [{ ts: t(4), user: "UB", text: "비밀 DM: 연봉 얘기" }],
};
globalThis.fetch = (async (url: string, init: { body: URLSearchParams; headers: Record<string, string> }) => {
  calls++;
  const method = String(url).split("/api/")[1];
  const p = Object.fromEntries(init.body);
  const who = init.headers.authorization.endsWith("UA") ? "UA" : "UB";
  if (method === "conversations.history" && p.channel === "CGEN" && !throttled) {
    throttled = true;
    return new Response("", { status: 429, headers: { "retry-after": "1" } });
  }
  const ok = (x: object) => Response.json({ ok: true, ...x });
  if (method === "users.list") return ok({ members: [{ id: "UA", real_name: "에이" }, { id: "UB", real_name: "비" }] });
  if (method === "conversations.list")
    return ok({ channels: [{ id: "CGEN", name: "general" }, ...(who === "UA" ? [{ id: "DAB", is_im: true, user: "UB" }] : [])] });
  if (method === "conversations.history") {
    const all = hist[p.channel].filter((m) => !p.oldest || m.ts > p.oldest);
    const start = Number(p.cursor ?? 0);
    const page = all.slice(start, start + 2);
    return ok({ messages: page, has_more: start + 2 < all.length, response_metadata: { next_cursor: start + 2 < all.length ? String(start + 2) : "" } });
  }
  if (method === "conversations.replies") return ok({ messages: [{ ts: t(2), user: "UA", text: "네" }, { ts: t(5), user: "UB", text: "<@UA> 스레드 답", thread_ts: t(2) }] });
  return Response.json({ ok: false, error: "unknown_method" });
}) as typeof fetch;

process.env.ARCA_SLACK_STORE_TEAMS = "TFAKE";
assert.equal(await queueBackfill(A, O), true);
let r = await runBackfills(Date.now() + 30_000, A);
let p1 = await progress(O, A);
console.log("after first run:", p1?.status, "rate-limit hits", p1?.rateLimitHits);
assert.equal(p1?.status, "rate_limited");
await new Promise((res) => setTimeout(res, 1200));
r = await runBackfills(Date.now() + 30_000, A);
p1 = await progress(O, A);
console.log("after resume:", p1?.status, `${p1?.conversationsDone}/${p1?.conversationsTotal}`, "stored", p1?.storedMessages, "calls", calls);
assert.equal(p1?.status, "done");
assert.equal(p1?.storedMessages, 5); // 3 + DM 1 + thread reply 1

// Idempotent re-run: nothing new is stored twice.
await queueBackfill(A, O);
await runBackfills(Date.now() + 30_000, A);
assert.equal((await progress(O, A))?.storedMessages, 5);

// B connects later: sees #general (already read, no refetch needed) but never A's DM.
await queueBackfill(B, O);
await runBackfills(Date.now() + 30_000, B);
const forA = await mentionsFor({ userId: A, organizationId: O }, { slackUserId: "UA", accessToken: seal("tok-UA") });
const forB = await mentionsFor({ userId: B, organizationId: O }, { slackUserId: "UB", accessToken: seal("tok-UB") });
console.log("A sees", forA.map((m) => `${m.channel}: ${m.text}`), "| B sees", forB.length);
assert.ok(forA.some((m) => m.channel === "DM"));
assert.ok(forA.some((m) => m.text.includes("@에이 견적서")));
assert.ok(!forB.some((m) => m.text.includes("비밀")));
const bCounts = await supabaseSlackStore.counts(O, B);
assert.equal(bCounts.stored, 4, "B's counts exclude the DM");

// Bot side: public channels it joined + a private channel it was invited to (B is a member, A is not). Never DMs.
hist.CPRIV = [{ ts: t(6), user: "UB", text: "비공개 채널: 다음 주 런칭 일정" }];
hist.COTHER = [{ ts: t(7), user: "UB", text: "봇이 없는 채널" }];
hist.CEXT = [{ ts: t(8), user: "UX", text: "다른 회사 사람 메시지" }];
const realFetch = globalThis.fetch;
globalThis.fetch = (async (url: string, init: { body: URLSearchParams; headers: Record<string, string> }) => {
  const method = String(url).split("/api/")[1];
  const p = Object.fromEntries(init.body);
  if (init.headers.authorization.endsWith("BOT")) {
    if (method === "conversations.list") {
      assert.ok(!p.types.includes("im"), "bot never lists DMs");
      return Response.json({ ok: true, channels: [{ id: "CGEN", name: "general", is_member: true }, { id: "COTHER", name: "other", is_member: false }, { id: "CPRIV", name: "launch", is_private: true, is_member: true }, { id: "CEXT", name: "partner", is_member: true, is_ext_shared: true }] });
    }
    if (method === "conversations.members") return Response.json({ ok: true, members: ["UB", "UBOT"] });
  }
  return realFetch(url, init as never);
}) as typeof fetch;
await d.execute(sql`update slack_apps set bot_token = ${seal("tok-BOT")} where organization_id = ${O}`);
await runBackfills(Date.now() + 30_000); // auto-queues and runs the bot job
const bot = (await d.execute(sql`select status from slack_bot_backfills where organization_id = ${O}`)) as unknown as { status: string }[];
console.log("bot job:", bot[0]?.status);
assert.equal(bot[0]?.status, "done");
const conv = (await d.execute(sql`select channel_id, bot_readable from slack_conversations where organization_id = ${O} order by channel_id`)) as unknown as { channel_id: string; bot_readable: boolean }[];
console.log("bot readable:", conv.filter((c) => c.bot_readable).map((c) => c.channel_id));
assert.deepEqual(conv.filter((c) => c.bot_readable).map((c) => c.channel_id).sort(), ["CEXT", "CGEN", "CPRIV"]);
const ext = (await d.execute(sql`select count(*)::int n from slack_messages where organization_id = ${O} and channel_id = 'CEXT'`)) as unknown as { n: number }[];
assert.equal(ext[0].n, 0, "Slack Connect channel content is never stored");
const access = (await d.execute(sql`select user_id from slack_conversation_access where organization_id = ${O} and channel_id = 'CPRIV'`)) as unknown as { user_id: string }[];
assert.deepEqual(access.map((a) => a.user_id), [B], "only B (a member) can see the private channel");
const privMsg = (await d.execute(sql`select count(*)::int n from slack_messages where organization_id = ${O} and channel_id = 'CPRIV'`)) as unknown as { n: number }[];
assert.equal(privMsg[0].n, 1);

process.env.ARCA_SLACK_STORE_TEAMS = "";
assert.equal(await queueBackfill(A, O), false, "gate off → no backfill");
console.log("PASS");
process.exit(0);
