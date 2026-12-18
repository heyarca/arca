import { test } from "node:test";
import assert from "node:assert/strict";
import { once } from "node:events";
import { fileURLToPath } from "node:url";
import { Miniflare } from "miniflare";
import { authenticate, conversationId } from "./worker.mjs";
import { makeIdentity, open, seal } from "./e2e.mjs";

test("only a linked device confirmed by the Arca identity server is admitted", async () => {
  const req = new Request("https://relay", { headers: { "x-arca-device": "d1.mac.sig" } });
  for (const identity of [{}, { linked: false }, { linked: true, deviceId: "other", userId: "A" }]) {
    assert.equal(await authenticate(req, { IDENTITY_ORIGIN: "https://auth" }, async () => Response.json(identity)), null);
  }
  assert.deepEqual(await authenticate(req, { IDENTITY_ORIGIN: "https://auth" }, async () => Response.json({ linked: true, userId: "A", deviceId: "mac" })), { account: "A", device: "mac" });
  assert.equal(await authenticate(new Request("https://relay"), { IDENTITY_ORIGIN: "https://auth" }, async () => { throw new Error("no lookup without a credential"); }), null);
});

test("conversation ids are the same for both people", async () => {
  assert.equal(await conversationId("alice", "bob"), await conversationId("bob", "alice"));
  assert.notEqual(await conversationId("alice", "bob"), await conversationId("alice", "carol"));
});

test("two test identities: consent, end-to-end ciphertext, order, reads, dedupe, block", { timeout: 30000 }, async (t) => {
  const accounts = { alice: "A1", bob: "B1", carol: "C1" };
  const mf = new Miniflare({
    modules: true, scriptPath: fileURLToPath(new URL("./worker.mjs", import.meta.url)), modulesRules: [{ type: "ESModule", include: ["**/*.mjs"] }],
    compatibilityDate: "2026-02-01",
    durableObjects: { CONVERSATIONS: { className: "Conversation", useSQLite: true }, KEYS: { className: "KeyBox", useSQLite: true } },
    bindings: { IDENTITY_ORIGIN: "https://identity.invalid" },
    outboundService: async (request) => {
      const device = request.headers.get("x-arca-device")?.split(".")[1];
      return device in accounts ? Response.json({ linked: true, userId: accounts[device], deviceId: device }) : new Response(null, { status: 401 });
    },
  });
  t.after(() => mf.dispose());
  const call = (who, method, path, body) => mf.dispatchFetch("https://relay.invalid" + path, { method, headers: { "x-arca-device": `d1.${who}.sig`, ...(body ? { "content-type": "application/json" } : {}) }, body: body ? JSON.stringify(body) : undefined });
  const ok = async (response, status = 200) => { assert.equal(response.status, status, await response.clone().text()); return response.json().catch(() => ({})); };

  assert.equal((await call("stranger", "GET", "/keys/A1")).status, 401);
  const alice = await makeIdentity();
  const bob = await makeIdentity();
  await ok(await call("alice", "PUT", "/keys", { publicKey: alice.publicKey }));
  await ok(await call("bob", "PUT", "/keys", { publicKey: bob.publicKey }));
  assert.equal((await ok(await call("alice", "GET", "/keys/B1"))).publicKey, bob.publicKey);
  assert.equal((await call("alice", "PUT", "/keys", { publicKey: "not base64 !!" })).status, 400);

  // Alice opens a conversation with Bob; it is pending until Bob accepts.
  const opened = await ok(await call("alice", "POST", "/conversations", { peer: "B1" }));
  assert.equal(opened.state, "pending");
  const id = opened.id;
  assert.equal((await call("alice", "POST", "/conversations", { peer: "A1" })).status, 400, "cannot talk to yourself");
  const aad = `${id}`;
  const intro = await seal(alice.privateKey, bob.publicKey, { text: "hi Bob, it's Alice" }, aad);
  const first = await ok(await call("alice", "POST", `/c/${id}/messages`, { ...intro, clientId: "c1" }));
  assert.equal(first.seq, 1);
  // A second message before acceptance is refused; Bob cannot send before accepting either.
  assert.equal((await call("alice", "POST", `/c/${id}/messages`, { ...intro, clientId: "c2" })).status, 403);
  assert.equal((await call("bob", "POST", `/c/${id}/messages`, { ...intro, clientId: "b0" })).status, 403);
  // A third account cannot see, read or write the conversation.
  assert.equal((await call("carol", "GET", `/c/${id}/messages`)).status, 404);
  assert.equal((await call("carol", "POST", `/c/${id}/messages`, { ...intro, clientId: "x" })).status, 404);
  assert.equal((await call("carol", "POST", `/c/${id}/accept`)).status, 404);
  // Only the invited side can accept.
  assert.equal((await call("alice", "POST", `/c/${id}/accept`)).status, 403);
  await ok(await call("bob", "POST", `/c/${id}/accept`));

  // Live delivery over the socket to Bob, then ordered history.
  const bobSocket = (await mf.dispatchFetch(`https://relay.invalid/c/${id}/socket`, { headers: { "x-arca-device": "d1.bob.sig", Upgrade: "websocket" } })).webSocket;
  bobSocket.accept();
  const pushed = once(bobSocket, "message");
  const second = await seal(alice.privateKey, bob.publicKey, { card: { kind: "promise", what: "Send the deck", due: "2026-12-11", from: "me" } }, aad);
  await ok(await call("alice", "POST", `/c/${id}/messages`, { ...second, clientId: "c3" }));
  const event = JSON.parse((await pushed)[0].data);
  assert.equal(event.type, "message");
  assert.equal(event.message.seq, 2);

  // Idempotent resend: same clientId returns the same seq, no duplicate.
  assert.equal((await ok(await call("alice", "POST", `/c/${id}/messages`, { ...second, clientId: "c3" }))).seq, 2);
  const reply = await seal(bob.privateKey, alice.publicKey, { text: "got it" }, aad);
  assert.equal((await ok(await call("bob", "POST", `/c/${id}/messages`, { ...reply, clientId: "b1" }))).seq, 3);

  const history = await ok(await call("bob", "GET", `/c/${id}/messages?after=0`));
  assert.deepEqual(history.messages.map((m) => [m.seq, m.from]), [[1, "A1"], [2, "A1"], [3, "B1"]]);
  assert.equal(history.state, "open");
  assert.deepEqual((await ok(await call("bob", "GET", `/c/${id}/messages?after=2`))).messages.map((m) => m.seq), [3]);

  // The relay holds only ciphertext: no plaintext anywhere in what it returns.
  const raw = JSON.stringify(history);
  for (const secret of ["hi Bob", "Send the deck", "got it", "promise"]) assert.ok(!raw.includes(secret), `relay stored plaintext: ${secret}`);
  // Bob decrypts what Alice sent (with the conversation id as bound data), and a wrong id fails.
  assert.deepEqual(await open(bob.privateKey, alice.publicKey, history.messages[0], aad), { text: "hi Bob, it's Alice" });
  assert.equal((await open(bob.privateKey, alice.publicKey, history.messages[1], aad)).card.what, "Send the deck");
  await assert.rejects(open(bob.privateKey, alice.publicKey, history.messages[0], "another-conversation"));
  // Alice reads Bob's reply with Bob's key.
  assert.deepEqual(await open(alice.privateKey, bob.publicKey, history.messages[2], aad), { text: "got it" });

  // Read receipts: Bob reads up to 2; Alice sees it, and cannot claim reads past the last message.
  await ok(await call("bob", "POST", `/c/${id}/read`, { seq: 2 }));
  assert.equal((await ok(await call("alice", "GET", `/c/${id}/messages?after=3`))).peerReadSeq, 2);
  assert.equal((await call("bob", "POST", `/c/${id}/read`, { seq: 99 })).status, 400);

  // Validation: oversized or malformed envelopes are refused.
  assert.equal((await call("alice", "POST", `/c/${id}/messages`, { envelope: "A".repeat(17 * 1024), nonce: "AA==", clientId: "big" })).status, 400);
  assert.equal((await call("alice", "POST", `/c/${id}/messages`, { envelope: "<script>", nonce: "AA==", clientId: "bad" })).status, 400);

  // Blocking stops sending from both sides.
  await ok(await call("bob", "POST", `/c/${id}/block`));
  assert.equal((await call("alice", "POST", `/c/${id}/messages`, { ...reply, clientId: "after-block" })).status, 403);
  assert.equal((await call("alice", "POST", `/c/${id}/accept`)).status, 403);
  bobSocket.close();
});
