import assert from "node:assert/strict";
import { test } from "node:test";

import {
  CHERIE_ACCOUNTS,
  OWNER_EXEMPT,
  anthropicTextStream,
  chatCapText,
  isChatTurn,
  isExemptEmail,
  limitConfigFrom,
  monthStartKst,
  nextResetKst,
  over,
  transcribeCapBody,
} from "./monthly-limits-logic.ts";
import { transcribeBackend } from "./studio.ts";
import { clientIp, decideEnrollment, enrollIpHash, positiveInt, utcDayStart } from "./enroll-logic.ts";

test("caps: 300 min + 50 chats by default, env overrides, 0 switches off, junk falls back", () => {
  const d = limitConfigFrom({});
  assert.equal(d.transcribeSeconds, 18_000);
  assert.equal(d.chatTurns, 50);
  assert.equal(limitConfigFrom({ ARCA_CAP_TRANSCRIBE_MINUTES: "120" }).transcribeSeconds, 7_200);
  assert.equal(limitConfigFrom({ ARCA_CAP_TRANSCRIBE_MINUTES: "0" }).transcribeSeconds, 0);
  assert.equal(limitConfigFrom({ ARCA_CAP_TRANSCRIBE_MINUTES: "-3" }).transcribeSeconds, 18_000);
  assert.equal(limitConfigFrom({ ARCA_CAP_CHAT_TURNS: "30" }).chatTurns, 30);
  assert.equal(limitConfigFrom({ ARCA_CAP_CHAT_TURNS: "0" }).chatTurns, 0);
  assert.equal(limitConfigFrom({ ARCA_CAP_CHAT_TURNS: "many" }).chatTurns, 50);
  // PR #49's hours knob still works when the minutes knob is unset
  assert.equal(limitConfigFrom({ ARCA_TRANSCRIBE_FREE_HOURS: "10" }).transcribeSeconds, 36_000);
  assert.equal(limitConfigFrom({ ARCA_TRANSCRIBE_FREE_HOURS: "10", ARCA_CAP_TRANSCRIBE_MINUTES: "300" }).transcribeSeconds, 18_000);
});

test("over means used >= cap, and a 0 cap never denies", () => {
  assert.equal(over(17_999, 18_000), false);
  assert.equal(over(18_000, 18_000), true);
  assert.equal(over(49, 50), false);
  assert.equal(over(50, 50), true);
  assert.equal(over(999, 0), false);
});

test("exempt: Min always; Cherie by default, capped when the flag is 0", () => {
  const def = limitConfigFrom({}).exempt;
  assert.equal(isExemptEmail("me@thezonebio.com", def), true);
  assert.equal(isExemptEmail("ME@TheZoneBio.com", def), true);
  assert.equal(isExemptEmail("dev-e4e9742e-1c5d-45ad-8b9f-4f7bd57670b4@arca.device", def), true);
  assert.equal(isExemptEmail("lilyloves@cheriexx.com", def), true);
  assert.equal(isExemptEmail("dev-a232b89b-b085-42e9-a296-62d8b9df4b6a@arca.device", def), true);
  assert.equal(isExemptEmail("dev-0e34c5e5-eba1-43b1-b06a-1ce55bfc475f@arca.device", def), false);
  assert.equal(isExemptEmail("hkson0826@gmail.com", def), false);
  assert.equal(isExemptEmail("x@notcheriexx.com", def), false);
  assert.equal(isExemptEmail("", def), false);

  const cfg = limitConfigFrom({ ARCA_CAP_CHERIE_EXEMPT: "0" });
  assert.equal(cfg.cherieExempt, false);
  assert.equal(isExemptEmail("lilyloves@cheriexx.com", cfg.exempt), false);
  assert.equal(isExemptEmail("dev-8fd99012-5968-4102-8178-4d82d2c4dfe3@arca.device", cfg.exempt), false);
  assert.equal(isExemptEmail("me@thezonebio.com", cfg.exempt), true);
  assert.equal(cfg.exempt.length, OWNER_EXEMPT.length);
  assert.equal(def.length, OWNER_EXEMPT.length + CHERIE_ACCOUNTS.length);
});

test("exempt: env adds entries (both knobs) without dropping defaults", () => {
  const cfg = limitConfigFrom({ ARCA_CAP_EXEMPT: " Friend@Example.com, @partner.io ,", ARCA_TRANSCRIBE_CAP_EXEMPT: "old@x.com" });
  assert.equal(isExemptEmail("friend@example.com", cfg.exempt), true);
  assert.equal(isExemptEmail("a@partner.io", cfg.exempt), true);
  assert.equal(isExemptEmail("old@x.com", cfg.exempt), true);
  assert.equal(isExemptEmail("me@thezonebio.com", cfg.exempt), true);
});

test("month window starts at KST midnight on the 1st; reset date is next 1st", () => {
  assert.equal(monthStartKst(new Date("2026-11-10T14:30:00Z")).toISOString(), "2026-10-31T15:00:00.000Z");
  assert.equal(monthStartKst(new Date("2026-10-31T15:10:00Z")).toISOString(), "2026-10-31T15:00:00.000Z");
  assert.equal(monthStartKst(new Date("2026-10-31T14:50:00Z")).toISOString(), "2026-09-30T15:00:00.000Z");
  assert.equal(nextResetKst(new Date("2026-11-12T07:00:00Z")), "2026-12-01");
  assert.equal(nextResetKst(new Date("2026-12-31T16:00:00Z")), "2027-02-01");
});

test("chat turn = streamed user message; router, tool rounds, summaries are not", () => {
  const user = { role: "user", content: [{ type: "text", text: "이번 주 할 일 알려줘" }] };
  assert.equal(isChatTurn({ stream: true, messages: [user] }), true);
  assert.equal(isChatTurn({ stream: true, messages: [{ role: "user", content: "hi" }] }), true);
  assert.equal(isChatTurn({ stream: true, messages: [{ role: "user", content: [{ type: "image", source: {} }] }] }), true);
  // ChatRouter: forced tool, not streamed
  assert.equal(isChatTurn({ tool_choice: { type: "tool", name: "route" }, messages: [user] }), false);
  // forced tool even if streamed
  assert.equal(isChatTurn({ stream: true, tool_choice: { type: "tool", name: "x" }, messages: [user] }), false);
  // tool-result continuation round of the same turn
  const toolRound = { role: "user", content: [{ type: "tool_result", tool_use_id: "t1", content: "ok" }] };
  assert.equal(isChatTurn({ stream: true, messages: [user, { role: "assistant", content: [] }, toolRound] }), false);
  // summaries / memory extraction / ClaudeChat one-shots are not streamed
  assert.equal(isChatTurn({ messages: [user] }), false);
  assert.equal(isChatTurn({ stream: true, messages: [] }), false);
  assert.equal(isChatTurn({ stream: true, messages: [{ role: "assistant", content: "x" }] }), false);
});

test("transcribe cap body: 402 shape, KO+EN, says audio stays on device", () => {
  const body = transcribeCapBody(18_200.4, 18_000, new Date("2026-11-12T07:00:00Z"));
  assert.equal(body.error.code, "transcribe_monthly_cap");
  assert.match(body.error.message, /이번 달 무료 한도를 다 썼어요/);
  assert.match(body.error.message, /300분/);
  assert.match(body.error.message, /기기에 그대로/);
  assert.match(body.error.message, /stays on this device/);
  assert.equal(body.usedSeconds, 18_200);
  assert.equal(body.resetsOn, "2026-12-01");
});

test("chat cap reply is a valid Anthropic SSE text stream", () => {
  const text = chatCapText(50, 50, new Date("2026-11-12T07:00:00Z"));
  assert.match(text, /이번 달 무료 한도를 다 썼어요/);
  assert.match(text, /50/);
  const sse = anthropicTextStream(text);
  const events = sse.trim().split("\n\n").map((b) => JSON.parse(b.split("\n")[1].slice(6)));
  assert.deepEqual(events.map((e) => e.type), [
    "message_start", "content_block_start", "content_block_delta", "content_block_stop", "message_delta", "message_stop",
  ]);
  assert.equal(events[2].delta.text, text);
  assert.equal(events[4].delta.stop_reason, "end_turn");
});

test("transcribe backend flag: openai unless explicitly studio", () => {
  assert.equal(transcribeBackend({}), "openai");
  assert.equal(transcribeBackend({ ARCA_TRANSCRIBE_BACKEND: "Studio " }), "studio");
  assert.equal(transcribeBackend({ ARCA_TRANSCRIBE_BACKEND: "whatever" }), "openai");
});

test("enroll: a known device always renews; new ones hit per-IP then global limits", () => {
  const base = { perIpLimit: 10, perDayLimit: 100 };
  assert.equal(decideEnrollment({ ...base, known: true, perIpToday: 99, totalToday: 999 }), "admit");
  assert.equal(decideEnrollment({ ...base, known: false, perIpToday: 0, totalToday: 0 }), "admit");
  assert.equal(decideEnrollment({ ...base, known: false, perIpToday: 9, totalToday: 50 }), "admit");
  assert.equal(decideEnrollment({ ...base, known: false, perIpToday: 10, totalToday: 50 }), "ip_limited");
  assert.equal(decideEnrollment({ ...base, known: false, perIpToday: 0, totalToday: 100 }), "day_limited");
});

test("enroll: ip hash is per-day, peppered, and absent without an ip", () => {
  const d1 = new Date("2026-11-11T01:00:00Z");
  const d1b = new Date("2026-11-11T23:00:00Z");
  const d2 = new Date("2026-11-12T01:00:00Z");
  const a = enrollIpHash("1.2.3.4", "s", d1);
  assert.equal(a, enrollIpHash("1.2.3.4", "s", d1b));
  assert.notEqual(a, enrollIpHash("1.2.3.4", "s", d2));
  assert.notEqual(a, enrollIpHash("1.2.3.4", "t", d1));
  assert.notEqual(a, enrollIpHash("1.2.3.5", "s", d1));
  assert.equal(enrollIpHash(null, "s", d1), null);
  assert.equal(utcDayStart(d1b).toISOString(), "2026-11-11T00:00:00.000Z");
});

test("enroll: client ip prefers x-real-ip, then the first forwarded hop", () => {
  assert.equal(clientIp(new Headers({ "x-real-ip": "9.9.9.9", "x-forwarded-for": "1.1.1.1" })), "9.9.9.9");
  assert.equal(clientIp(new Headers({ "x-forwarded-for": " 1.1.1.1 , 2.2.2.2" })), "1.1.1.1");
  assert.equal(clientIp(new Headers()), null);
  assert.equal(positiveInt("7", 3), 7);
  assert.equal(positiveInt("0", 3), 3);
  assert.equal(positiveInt(undefined, 3), 3);
});
