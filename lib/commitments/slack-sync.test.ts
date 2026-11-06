// npx tsx --test lib/commitments/slack-sync.test.ts
import assert from "node:assert/strict";
import { it } from "node:test";

import { conversationKind, dmDropped, messageRow, RateLimited, slackCall } from "./slack-sync";

it("turns a 429 into RateLimited with Slack's Retry-After", async () => {
  const real = globalThis.fetch;
  globalThis.fetch = async () => new Response("", { status: 429, headers: { "retry-after": "7" } });
  try {
    await assert.rejects(slackCall("conversations.history", "xoxp-test", { channel: "C1" }), (e) => e instanceof RateLimited && e.seconds === 7);
    globalThis.fetch = async () => Response.json({ ok: false, error: "not_in_channel" });
    await assert.rejects(slackCall("conversations.history", "xoxp-test", {}), /not_in_channel/);
  } finally {
    globalThis.fetch = real;
  }
});

it("keeps real messages, drops join noise, marks threads that still need replies", () => {
  assert.equal(messageRow("C", { ts: "1.1", subtype: "channel_join", text: "joined" }), null);
  const parent = messageRow("C", { ts: "1.2", thread_ts: "1.2", reply_count: 3, user: "U1", text: "회의 언제?" })!;
  assert.equal(parent.repliesDone, false);
  assert.equal(parent.replyCount, 3);
  const reply = messageRow("C", { ts: "1.3", thread_ts: "1.2", reply_count: 3, user: "U2", text: "내일" })!;
  assert.equal(reply.repliesDone, true);
  assert.equal(reply.threadTs, "1.2");
  assert.match(messageRow("C", { ts: "1.4", user: "U1", text: "", files: [{ name: "a.pdf" }] })!.text, /a\.pdf/);
  assert.deepEqual(["im", "mpim", "private", "public"], [{ is_im: true }, { is_mpim: true }, { is_private: true }, {}].map(conversationKind));
  assert.equal(conversationKind({ is_private: true, is_ext_shared: true }), "shared");
});

it("drops owner-less DMs only for gated teams", () => {
  process.env.ARCA_SLACK_DM_OWNER_ONLY_TEAMS = "T1, T2";
  try {
    assert.equal(dmDropped("T1", "D123", "im", 0), true);
    assert.equal(dmDropped("T2", "G9", "mpim", 0), true);
    assert.equal(dmDropped("T1", "D123", undefined, 0), true);
    assert.equal(dmDropped("T1", "D123", "im", 1), false);
    assert.equal(dmDropped("T1", "C1", "channel", 0), false);
    assert.equal(dmDropped("T3", "D123", "im", 0), false);
  } finally {
    delete process.env.ARCA_SLACK_DM_OWNER_ONLY_TEAMS;
  }
});
