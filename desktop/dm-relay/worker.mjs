// Arca DM relay: 1:1 messages between two Arca accounts. NOT DEPLOYED. See README.md.
// The Worker verifies who is calling with the existing Arca identity endpoint (same call the
// phone link makes), keeps one Durable Object per conversation, and stores only opaque
// end-to-end encrypted envelopes: it never sees plaintext, names or cards.

const ID = /^[\w.-]{1,128}$/;
const MAX_ENVELOPE = 16 * 1024;
const MAX_KEY = 256;
const PAGE = 100;
const json = (status, value = {}) => Response.json(value, { status, headers: { "cache-control": "no-store" } });
const b64 = (value, max) => typeof value === "string" && value.length > 0 && value.length <= max && /^[A-Za-z0-9+/_=-]+$/.test(value);

/** Who is calling: the account behind an Arca device credential, or null. */
export async function authenticate(request, env, lookup = (...args) => fetch(...args)) {
  const credential = request.headers.get("x-arca-device");
  if (!credential || !/^d1\.[\w-]{1,128}\.[\w-]{1,128}$/.test(credential)) return null;
  const response = await lookup(env.IDENTITY_ORIGIN + "/api/arca/me", { headers: { "x-arca-device": credential, "cache-control": "no-store" }, redirect: "manual" });
  if (!response.ok) return null;
  const who = await response.json();
  if (who.linked !== true || !ID.test(who.userId ?? "") || who.deviceId !== credential.split(".")[1]) return null;
  return { account: who.userId, device: who.deviceId };
}

/** The same id for both people, whoever starts it. */
export async function conversationId(a, b) {
  const [x, y] = [a, b].sort();
  const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(`${x}\n${y}`));
  return [...new Uint8Array(digest)].slice(0, 16).map((byte) => byte.toString(16).padStart(2, "0")).join("");
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    if (url.pathname === "/health") return json(200, { service: "Arca DM relay" });
    const me = await authenticate(request, env).catch(() => null);
    if (!me) return json(401);
    const parts = url.pathname.split("/").filter(Boolean);
    // PUT /keys  { publicKey }          GET /keys/:account
    if (parts[0] === "keys") {
      const keys = env.KEYS.get(env.KEYS.idFromName(parts[1] ?? me.account));
      if (request.method === "PUT" && parts.length === 1) return keys.fetch("https://k/put", { method: "PUT", body: await request.text() });
      if (request.method === "GET" && parts.length === 2 && ID.test(parts[1])) return keys.fetch("https://k/get");
      return json(404);
    }
    // POST /conversations { peer }   → opens (or finds) the conversation, pending until the peer accepts
    if (parts[0] === "conversations" && parts.length === 1 && request.method === "POST") {
      let body; try { body = await request.json(); } catch { return json(400); }
      if (!ID.test(body?.peer ?? "") || body.peer === me.account) return json(400);
      const id = await conversationId(me.account, body.peer);
      return env.CONVERSATIONS.get(env.CONVERSATIONS.idFromName(id)).fetch("https://c/open", {
        method: "POST", body: JSON.stringify({ id, from: me.account, peer: body.peer }) });
    }
    // /c/:id/(accept|messages|read|block)
    if (parts[0] === "c" && ID.test(parts[1] ?? "")) {
      const stub = env.CONVERSATIONS.get(env.CONVERSATIONS.idFromName(parts[1]));
      const headers = { "x-account": me.account };
      if (request.headers.get("Upgrade")?.toLowerCase() === "websocket") headers.Upgrade = "websocket";
      const rest = parts.slice(2).join("/");
      return stub.fetch(new Request("https://c/" + rest + url.search, { method: request.method, headers, body: ["GET", "HEAD"].includes(request.method) ? undefined : request.body }));
    }
    return json(404);
  },
};

/** One account's published end-to-end public key (the other person encrypts to it). */
export class KeyBox {
  constructor(ctx) { this.ctx = ctx; }
  async fetch(request) {
    const path = new URL(request.url).pathname;
    if (path === "/get") { const key = await this.ctx.storage.get("key"); return key ? json(200, key) : json(404); }
    let body; try { body = JSON.parse(await request.text()); } catch { return json(400); }
    if (!b64(body?.publicKey, MAX_KEY)) return json(400);
    await this.ctx.storage.put("key", { publicKey: body.publicKey, updatedAt: Date.now() });
    return json(200);
  }
}

/** One conversation: its two members, consent state, and the ordered envelopes. */
export class Conversation {
  constructor(ctx) { this.ctx = ctx; }
  async meta() { return await this.ctx.storage.get("meta"); }
  async fetch(request) {
    const url = new URL(request.url);
    const path = url.pathname.slice(1);
    // Internal call from the Worker: the account header is set by the Worker after authentication, never by a client.
    if (path === "open") {
      const { id, from, peer } = await request.json();
      let meta = await this.meta();
      if (!meta) { meta = { id, members: [from, peer], initiator: from, state: "pending", reads: {}, blocked: null, seq: 0 }; await this.ctx.storage.put("meta", meta); }
      if (!meta.members.includes(from)) return json(403);
      return json(200, { id, state: meta.state, initiator: meta.initiator });
    }
    const me = request.headers.get("x-account");
    const meta = await this.meta();
    if (!meta || !me || !meta.members.includes(me)) return json(404);
    const other = meta.members.find((member) => member !== me);
    if (path === "accept" && request.method === "POST") {
      if (me === meta.initiator || meta.state === "blocked") return json(403);
      meta.state = "open"; await this.ctx.storage.put("meta", meta);
      return json(200, { state: meta.state });
    }
    if (path === "block" && request.method === "POST") {
      meta.state = "blocked"; meta.blocked = me; await this.ctx.storage.put("meta", meta);
      return json(200, { state: meta.state });
    }
    if (path === "messages" && request.method === "POST") {
      if (meta.state === "blocked") return json(403, { error: "blocked" });
      let body; try { body = JSON.parse(await request.text()); } catch { return json(400); }
      // Until the peer accepts, the person who started it may leave at most one message (an introduction).
      if (meta.state === "pending") {
        if (me !== meta.initiator) return json(403, { error: "accept first" });
        if ((await this.ctx.storage.list({ prefix: "m:", limit: 1 })).size > 0) return json(403, { error: "waiting for the other person to accept" });
      }
      if (!b64(body?.envelope, MAX_ENVELOPE) || !b64(body?.nonce ?? "AA==", 64) || !ID.test(body?.clientId ?? "")) return json(400);
      const dup = await this.ctx.storage.get("c:" + me + ":" + body.clientId);
      if (dup) return json(200, dup);
      const seq = ++meta.seq;
      const stored = { seq, from: me, at: Date.now(), envelope: body.envelope, nonce: body.nonce ?? "AA==" };
      await this.ctx.storage.put({ ["m:" + String(seq).padStart(10, "0")]: stored, ["c:" + me + ":" + body.clientId]: { seq, at: stored.at }, meta });
      for (const socket of this.ctx.getWebSockets(other)) socket.send(JSON.stringify({ type: "message", message: stored }));
      return json(200, { seq, at: stored.at });
    }
    if (path === "messages" && request.method === "GET") {
      const after = Number(url.searchParams.get("after") ?? 0);
      if (!Number.isInteger(after) || after < 0) return json(400);
      const rows = await this.ctx.storage.list({ prefix: "m:", start: "m:" + String(after + 1).padStart(10, "0"), limit: PAGE });
      return json(200, { state: meta.state, messages: [...rows.values()], peerReadSeq: meta.reads[other] ?? 0 });
    }
    if (path === "read" && request.method === "POST") {
      let body; try { body = await request.json(); } catch { return json(400); }
      if (!Number.isInteger(body?.seq) || body.seq < 0 || body.seq > meta.seq) return json(400);
      meta.reads[me] = Math.max(meta.reads[me] ?? 0, body.seq); await this.ctx.storage.put("meta", meta);
      for (const socket of this.ctx.getWebSockets(other)) socket.send(JSON.stringify({ type: "read", seq: meta.reads[me] }));
      return json(200);
    }
    if (path === "socket" && request.headers.get("Upgrade")?.toLowerCase() === "websocket") {
      const [client, server] = Object.values(new WebSocketPair());
      this.ctx.acceptWebSocket(server, [me]);
      return new Response(null, { status: 101, webSocket: client });
    }
    return json(404);
  }
  // Clients never speak on the socket; it only carries server events (message, read).
  webSocketMessage(ws) { ws.close(1003, "Read only"); }
}
