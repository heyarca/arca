import { test } from "node:test";
import assert from "node:assert/strict";
import { Relay } from "../src/relay.ts";
import { runPairedRelay } from "../src/session.ts";
import type { Cursor } from "../src/cursor.ts";
import type { MaxEventInput, MaxEventRow } from "../src/types.ts";

const PROOF = `${"x".repeat(42)}A`;
const A = `v1.${"a".repeat(64)}`;
const B = `v1.${"b".repeat(64)}`;
const row = (id: number, kind: MaxEventRow["kind"] = "user_msg"): MaxEventRow => ({
  id, kind, actor: "fixture", projectId: "fictional", payload: kind === "user_msg" ? { text: "/status fictional" } : { workerId: `w-${id}` }, refs: [], clientId: null, createdAt: "",
});

for (const phase of ["before ack", "after ack", "during retry", "restart"] as const) {
  test(`same-token relink ${phase}: replies and metadata stay in their claim`, async () => {
    let current = phase === "restart" ? B : A;
    const cursors = new Map<string, number>([[A, 2]]);
    const writes: { scope: string; body: MaxEventInput }[] = [];
    const attempts: { scope: string; body: MaxEventInput }[] = [];
    const bBootstrapPages: number[] = [];
    const old = [row(1, "worker_done"), row(2, "worker_done")];
    const existing = Array.from({ length: 401 }, (_, i) => row(101 + i, i === 0 ? "worker_done" : "user_msg"));
    const makeResponse = (body: unknown, status = 200) => new Response(JSON.stringify(body), { status, headers: { "x-arca-max-scope": current } });
    const fetchStub: typeof fetch = async (input, init) => {
      const url = new URL(String(input));
      const headers = new Headers(init?.headers);
      assert.equal(headers.get("authorization"), "Bearer same-synthetic-token");
      assert.equal(headers.get("x-arca-max-runner"), "1");
      assert.equal(headers.get("x-arca-max-runner-proof"), PROOF);
      const scope = headers.get("x-arca-max-scope");
      if (!scope) { assert.equal(init?.method, "GET"); return makeResponse({ events: [], after: current === A ? 2 : 501 }); }
      if (url.pathname.endsWith("runners")) return new Response(null, { status: scope === current ? 204 : 412, headers: { "x-arca-max-scope": scope } });
      if (init?.method === "POST") {
        const body: MaxEventInput = JSON.parse(String(init.body));
        attempts.push({ scope, body });
        if (scope === A && phase === "during retry" && current === A) {
          current = B;
          return new Response(null, { status: 503 });
        }
        if (scope !== current) return new Response(null, { status: 412 });
        writes.push({ scope, body });
        if (scope === A && phase === "after ack") current = B;
        return new Response(JSON.stringify({ event: { id: 600 + writes.length, ...body } }), { status: 201, headers: { "x-arca-max-scope": scope } });
      }
      if (scope !== current) return new Response(null, { status: 412 });
      const after = Number(url.searchParams.get("after"));
      const wait = Number(url.searchParams.get("wait"));
      if (wait === 0) {
        if (scope === B) bBootstrapPages.push(after);
        return makeResponse({ events: (scope === A ? old : existing).filter((e) => e.id > after).slice(0, 200) });
      }
      if (scope === A) {
        const response = makeResponse({ events: [row(3)] });
        if (phase === "before ack") current = B;
        return response;
      }
      if (after === 501) return makeResponse({ events: [row(502)] });
      return new Response(null, { status: 401 }); // stop the fake service loop
    };
    const cursorFor = (scope: string): Cursor => ({
      read: () => cursors.get(scope) ?? null,
      save: (id) => { cursors.set(scope, id); },
      retire: () => { cursors.delete(scope); },
    });
    await assert.rejects(runPairedRelay(new Relay("https://relay.invalid", "same-synthetic-token", PROOF, fetchStub, { backoffMs: () => 0 }), cursorFor), /HTTP 401/);
    assert.deepEqual(bBootstrapPages, [0, 300, 500]);
    assert.equal(cursors.get(B), 502);
    assert.equal(cursors.has(A), phase === "restart");
    const b = writes.filter((x) => x.scope === B).map((x) => x.body);
    assert.deepEqual(b.map((e) => [e.kind, e.payload.forId]), [["ack", 502], ["agent_msg", 502]]);
    assert.match(String(b[1].payload.text), /종료된 작업 1개/);
    assert.deepEqual(writes.filter((x) => x.scope === A).map((x) => x.body.kind), phase === "after ack" ? ["ack"] : []);
    if (phase === "during retry") {
      assert.deepEqual(attempts.slice(0, 2).map((x) => x.scope), [A, A]);
      assert.equal(attempts[0].body.clientId, attempts[1].body.clientId);
    }
  });
}
