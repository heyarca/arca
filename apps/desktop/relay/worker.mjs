import { notification, deliver } from "./push.mjs";

const id = value => typeof value === "string" && /^[\w.-]{1,128}$/.test(value);
// T3 run and approval identifiers contain colon-separated components.
const eventId = value => typeof value === "string" && /^[\w.:-]{1,512}$/.test(value);
const result = (status, value = {}) => Response.json(value, { status, headers: { "cache-control": "no-store" } });
const object = (namespace, key) => namespace.get(namespace.idFromName(key));
const ttl = 300_000;
const limit = 256 * 1024;
const thumbnailLimit = 64 * 1024;
const routes = new Map([
  ["/hosts", "GET"], ["/host", "GET"], ["/phone", "GET"], ["/push", "PUT"],
  ["/unregister", "DELETE"], ["/revoke", "DELETE"], ["/identity", "GET"]
]);

export async function authenticate(request, env, lookup = (...args) => fetch(...args)) {
  return authenticateCredential(request.headers.get("x-arca-device"), env, lookup);
}

async function authenticateCredential(credential, env, lookup) {
  if (!credential || !/^d1\.[\w-]{1,128}\.[\w-]{1,128}$/.test(credential)) return null;
  const response = await lookup(env.IDENTITY_ORIGIN + "/api/arca/me", {
    headers: { "x-arca-device": credential, "cache-control": "no-store" }, redirect: "manual"
  });
  if (!response.ok) return null;
  const identity = await response.json();
  if (identity.linked !== true || !id(identity.userId) || identity.deviceId !== credential.split(".")[1]) return null;
  return { account: identity.userId, device: identity.deviceId };
}

async function readBody(req) {
  const reader = req.body?.getReader();
  if (!reader) return null;
  let text = "";
  const decoder = new TextDecoder();
  for (;;) {
    const { value, done } = await reader.read();
    if (done) break;
    text += decoder.decode(value, { stream: true });
    if (text.length > 1024) { await reader.cancel(); return result(413); }
  }
  try { return JSON.parse(text); } catch { return null; }
}

async function wake(request, env) {
  if (!env.WAKE_KEY?.trim()) return result(401);
  const digest = value => crypto.subtle.digest("SHA-256", new TextEncoder().encode(value));
  const actual = await digest(request.headers.get("authorization") ?? "");
  const expected = await digest("Bearer " + env.WAKE_KEY);
  if (!crypto.subtle.timingSafeEqual(actual, expected)) return result(401);
  const body = await readBody(request);
  if (body instanceof Response) return body;
  if (!id(body?.account) || !id(body.event) || Object.keys(body).length !== 2) return result(400);
  return object(env.ACCOUNTS, body.account).fetch("https://internal/wake", {
    method: "POST", headers: { "x-owner-account": body.account, "x-wake-event": body.event }
  });
}

export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    if (url.pathname === "/health" && request.method === "GET") return result(200, { service: "Arca phone link" });
    if (url.pathname === "/wake" && request.method === "POST") return wake(request, env);
    if (routes.get(url.pathname) !== request.method) return result(404);
    const owner = await authenticate(request, env).catch(() => null);
    if (!owner) return result(401);
    const expected = request.headers.get("x-expected-account");
    if (expected && expected !== owner.account) return result(403);
    const headers = new Headers({ "x-owner-device": owner.device, "x-owner-account": owner.account });
    if (request.headers.get("Upgrade")?.toLowerCase() === "websocket") headers.set("Upgrade", "websocket");
    return object(env.ACCOUNTS, owner.account).fetch(new Request(url, { method: request.method, headers, body: request.body }));
  }
};

export class Account {
  constructor(ctx, env) { this.ctx = ctx; this.env = env; }
  peers(tag) {
    return this.ctx.getWebSockets(tag).filter(ws => ws.readyState === 1 && ws.deserializeAttachment().until > Date.now());
  }
  async fetch(req) {
    const url = new URL(req.url);
    const device = req.headers.get("x-owner-device");
    const account = req.headers.get("x-owner-account");
    if (url.pathname === "/wake") {
      await this.enqueue("job::wake:" + req.headers.get("x-wake-event"), { kind: "promise", account });
      return result(202);
    }
    if (await this.ctx.storage.get("revoked:" + device)) return result(403);
    if (url.pathname === "/identity") return result(200, { account, device });
    if (url.pathname === "/hosts") return result(200, this.peers("hosts").map(ws => ws.deserializeAttachment().device));
    if (url.pathname === "/unregister" || url.pathname === "/revoke") {
      const target = url.pathname === "/revoke" ? url.searchParams.get("device") ?? device : device;
      if (!id(target)) return result(400);
      if (url.pathname === "/revoke") await this.ctx.storage.put("revoked:" + target, true);
      for (const ws of this.ctx.getWebSockets("device:" + target)) ws.close(1008, "Device disconnected");
      for (const ws of this.ctx.getWebSockets("to:" + target)) ws.close(1001, "Mac offline");
      await this.ctx.storage.delete("push:" + target);
      return result(200);
    }
    if (url.pathname === "/push") {
      const body = await readBody(req);
      if (body instanceof Response) return body;
      if (body?.lang !== undefined && !["ko", "en"].includes(body.lang)) return result(400);
      if (!body || typeof body.token !== "string" || !/^(?:[a-f0-9]{2}){16,128}$/.test(body.token) || typeof body.sandbox !== "boolean") return result(400);
      const owner = { account, device };
      await object(this.env.INSTALLS, body.token).fetch("https://internal/claim", { method: "POST", body: JSON.stringify(owner) });
      await this.ctx.storage.put("push:" + device, { ...owner, token: body.token, sandbox: body.sandbox, lang: body.lang, registered: Date.now() });
      return result(200);
    }
    if (req.headers.get("Upgrade") !== "websocket") return result(426);
    const host = url.pathname === "/host" ? device : url.searchParams.get("host");
    if (!id(host)) return result(400);
    const isHost = url.pathname === "/host";
    if (!isHost && !this.peers("host:" + host).length) return result(404);
    if (isHost) for (const ws of this.ctx.getWebSockets("host:" + host)) ws.close(1000, "Replaced");
    const [client, server] = Object.values(new WebSocketPair());
    const channel = crypto.randomUUID();
    this.ctx.acceptWebSocket(server, ["device:" + device, ...(isHost ? ["hosts", "host:" + host] : ["to:" + host, "channel:" + channel])]);
    server.serializeAttachment({ device, account, host, channel, isHost, until: Date.now() + ttl });
    return new Response(null, { status: 101, webSocket: client });
  }
  async webSocketMessage(ws, raw) {
    const peer = ws.deserializeAttachment();
    if (Date.now() >= peer.until || await this.ctx.storage.get("revoked:" + peer.device)) return ws.close(1008, "Renew sign-in");
    if (typeof raw !== "string" || raw.length > limit) return ws.close(1009, "Frame too large");
    let msg;
    try { msg = JSON.parse(raw); } catch { return ws.close(1003, "Invalid JSON"); }
    if (!msg || typeof msg !== "object") return ws.close(1003, "Invalid message");
    if (peer.isHost && msg.type === "renew") {
      const identity = typeof msg.credential === "string"
        ? await authenticateCredential(msg.credential, this.env, (url, options) => fetch(url, {
          ...options, signal: AbortSignal.timeout(10_000)
        })).catch(() => null)
        : null;
      if (ws.readyState !== 1) return;
      if (identity?.account !== peer.account || identity?.device !== peer.device ||
          Date.now() >= peer.until || await this.ctx.storage.get("revoked:" + peer.device)) {
        return ws.close(1008, "Renew sign-in");
      }
      if (ws.readyState !== 1) return;
      ws.serializeAttachment({ ...peer, until: Date.now() + ttl });
      ws.send(JSON.stringify({ type: "renewed" }));
    } else if (peer.isHost && msg.type === "event") {
      if (!["finished", "approval"].includes(msg.kind) || !id(msg.thread) || !eventId(msg.event)) return ws.close(1003, "Invalid event");
      await this.enqueue("job:" + peer.device + ":" + msg.event, notification(msg.kind, peer.host, msg.thread, peer.account));
      ws.send(JSON.stringify({ type: "queued", event: msg.event }));
    } else if (peer.isHost) {
      if (!id(msg.channel) || !id(msg.request) || !["snapshot", "delta", "reply", "done", "error", "threads", "questions", "answered", "thumbnail", "libraryResult", "accepted", "created", "approvals", "approved"].includes(msg.type)) return ws.close(1003, "Invalid response");
      if (msg.type === "thumbnail" && new TextEncoder().encode(raw).length > thumbnailLimit) return ws.close(1009, "Thumbnail too large");
      const phone = this.peers("channel:" + msg.channel)[0];
      if (phone?.deserializeAttachment().host === peer.host) phone.send(raw);
    } else {
      if (msg.type === "librarySync") {
        if (!id(msg.request) || !["chats", "meetings", "notes", "meetingPrivate"].includes(msg.collection) ||
            !msg.body || typeof msg.body !== "object" || Array.isArray(msg.body) ||
            new TextEncoder().encode(raw).length > limit) return ws.close(1003, "Invalid library request");
        const host = this.peers("host:" + peer.host)[0];
        if (!host) return ws.close(1001, "Mac offline");
        const forwarded = { channel: peer.channel, request: msg.request, type: msg.type, collection: msg.collection, body: msg.body };
        if (msg.collection === "meetingPrivate") {
          forwarded.meetingPeer = { account: peer.account, device: peer.device, host: peer.host };
        }
        host.send(JSON.stringify(forwarded));
        return;
      }
      const threadless = ["list", "create", "approvals"].includes(msg.type);
      if (!id(msg.request) || !["list", "open", "send", "thumbnail", "answer", "create", "approvals", "approve"].includes(msg.type) || (!threadless && !id(msg.thread)) ||
          (msg.type === "create" && msg.title !== undefined && (typeof msg.title !== "string" || msg.title.length > 200)) ||
          (msg.type === "approve" && (!eventId(msg.approval) || typeof msg.decision !== "string" || !/^[A-Za-z]{1,40}$/.test(msg.decision) ||
            (msg.child !== undefined && !id(msg.child)))) ||
          (msg.type === "thumbnail" && (typeof msg.file !== "string" || !/^[\w-]{1,128}$/.test(msg.file))) ||
          (msg.type === "answer" && (!eventId(msg.question) || !msg.answers || typeof msg.answers !== "object" || Array.isArray(msg.answers))) ||
          (msg.type === "send" && (typeof msg.text !== "string" || !msg.text.trim() || msg.text.length > 32000))) return ws.close(1003, "Invalid request");
      const host = this.peers("host:" + peer.host)[0];
      if (!host) return ws.close(1001, "Mac offline");
      host.send(JSON.stringify({ channel: peer.channel, request: msg.request, type: msg.type, thread: msg.thread, text: msg.text, details: msg.details === true || undefined,
        approvalCards: (msg.type === "send" && msg.approvalCards === true) || undefined,
        ...(msg.type === "thumbnail" && { file: msg.file }), ...(msg.type === "answer" && { question: msg.question, answers: msg.answers }),
        ...(msg.type === "create" && { title: msg.title }), ...(msg.type === "approve" && { approval: msg.approval, decision: msg.decision, child: msg.child }) }));
    }
  }
  webSocketClose(ws, code) {
    if (ws.readyState !== 3) ws.close(code === 1005 || code === 1006 ? 1000 : code);
    const peer = ws.deserializeAttachment();
    if (peer && !peer.isHost) {
      this.peers("host:" + peer.host)[0]?.send(JSON.stringify({ type: "leave", channel: peer.channel }));
    }
    if (peer?.isHost && !this.peers("host:" + peer.host).length) {
      for (const phone of this.ctx.getWebSockets("to:" + peer.host)) phone.close(1001, "Mac offline");
    }
  }
  async enqueue(key, payload) {
    const now = Date.now();
    await this.ctx.storage.transaction(async storage => {
      if (!await storage.get(key)) {
        const phones = await storage.list({ prefix: "push:" });
        const promise = payload.kind === "promise";
        const devices = [...phones.values()].filter(p => !promise || p.lang).map(p => p.device);
        // Keep the receipt through UTC midnight, but never retry a stale alert.
        await storage.put(key, { devices, payload, event: crypto.randomUUID(), tries: 0,
          expires: now + (promise ? 86400000 : 900000), retryUntil: now + 900000 });
      }
      const scheduled = await storage.getAlarm();
      if (scheduled === null || scheduled > now + 100) await storage.setAlarm(now + 100);
    });
  }
  async alarm() {
    const jobs = await this.ctx.storage.list({ prefix: "job:" });
    let next = Infinity;
    for (const [key, job] of jobs) {
      if (job.expires <= Date.now()) { await this.ctx.storage.delete(key); continue; }
      next = Math.min(next, job.expires);
      if (!job.devices.length || job.retryUntil <= Date.now()) continue;
      const retry = [];
      for (const device of job.devices) {
        const registration = await this.ctx.storage.get("push:" + device);
        if (!registration || (job.payload.kind === "promise" && !registration.lang)) continue;
        const response = await object(this.env.INSTALLS, registration.token).fetch("https://internal/send", {
          method: "POST", body: JSON.stringify({ registration, payload: job.payload, event: job.event })
        }).then(r => r.json()).catch(() => ({ retry: true }));
        if (response.retry) retry.push(device);
        if (response.invalid) {
          const current = await this.ctx.storage.get("push:" + device);
          if (current?.token === registration.token && current.registered === registration.registered &&
              (!response.timestamp || registration.registered <= response.timestamp)) await this.ctx.storage.delete("push:" + device);
        }
      }
      await this.ctx.storage.put(key, { ...job, devices: retry, tries: job.tries + 1 });
      if (retry.length) next = Math.min(next, Date.now() + Math.min(60000, 2000 * 2 ** job.tries));
    }
    if (Number.isFinite(next)) {
      const scheduled = await this.ctx.storage.getAlarm();
      await this.ctx.storage.setAlarm(Math.min(scheduled ?? next, next));
    }
  }
}

// Serializes ownership changes for a single APNs token, including cross-account switches.
export class Install {
  constructor(ctx, env) { this.ctx = ctx; this.env = env; }
  async fetch(req) {
    const body = await req.json();
    if (new URL(req.url).pathname === "/claim") {
      await this.ctx.storage.put("owner", body);
      return result(200);
    }
    const owner = await this.ctx.storage.get("owner");
    if (owner?.account !== body.registration.account || owner.device !== body.registration.device) return result(200, {});
    return result(200, await deliver(this.env, body.registration, body.payload, body.event));
  }
}
