import assert from "node:assert/strict";
import { timingSafeEqual } from "node:crypto";
import { test } from "node:test";

import worker from "./index.js";

const TOKEN = "synthetic-service-credential";
const LIMIT = 25 * 1024 * 1024 + 64 * 1024;
const auth = { authorization: `Bearer ${TOKEN}` };

function post(body, headers = {}) {
  return new Request("https://studio.invalid/v1/transcribe", {
    method: "POST", body, duplex: "half",
    headers: { "content-type": "multipart/form-data; boundary=example", ...headers },
  });
}

test("Studio Worker verifies authorization, size, and streams through a synthetic VPC", async (t) => {
  Object.defineProperty(crypto.subtle, "timingSafeEqual", {
    configurable: true, value: (a, b) => timingSafeEqual(Buffer.from(a), Buffer.from(b)),
  });
  t.after(() => { delete crypto.subtle.timingSafeEqual; });
  let forwardCount = 0;
  let bodyLength = 0;
  const upstream = {
    async fetch(url, init) {
      forwardCount++;
      assert.match(url, /^http:\/\/127\.0\.0\.1:18090\//);
      if (init.body) {
        assert.equal(init.headers.get("authorization"), auth.authorization);
        assert.equal(init.headers.has("content-length"), false);
        bodyLength = 0;
        for await (const chunk of init.body) bodyLength += chunk.byteLength;
      }
      return Response.json({ ok: true });
    },
  };
  const env = { ARCA_STT_TOKEN: TOKEN, STUDIO: upstream };

  const unknownCaller = post("no credential");
  assert.equal((await worker.fetch(unknownCaller, env)).status, 401);
  assert.equal(unknownCaller.bodyUsed, false);
  assert.equal((await worker.fetch(post("not forwarded", auth), { STUDIO: upstream })).status, 503);
  const tooLarge = post("declared size only", { ...auth, "content-length": String(LIMIT + 1) });
  assert.equal((await worker.fetch(tooLarge, env)).status, 413);
  assert.equal(tooLarge.bodyUsed, false);
  assert.equal(forwardCount, 0);

  const normal = post("test bytes", auth);
  assert.equal((await worker.fetch(normal, env)).status, 200);
  assert.equal(bodyLength, 10);
  const chunk = new Uint8Array(1024 * 1024);
  let remaining = LIMIT + 1;
  const boundedFixture = new ReadableStream({ pull(controller) {
    const take = Math.min(remaining, chunk.byteLength);
    controller.enqueue(chunk.subarray(0, take));
    remaining -= take;
    if (remaining === 0) controller.close();
  } });
  assert.equal((await worker.fetch(post(boundedFixture, auth), env)).status, 413);
  assert.ok(bodyLength <= LIMIT);

  assert.equal((await worker.fetch(new Request("https://studio.invalid/v1/stats"), env)).status, 401);
  assert.equal((await worker.fetch(new Request("https://studio.invalid/v1/stats", { headers: auth }), env)).status, 200);
  assert.equal((await worker.fetch(new Request("https://studio.invalid/healthz"), env)).status, 200);
});
