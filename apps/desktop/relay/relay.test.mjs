import { test } from "node:test";
import assert from "node:assert/strict";
import { once } from "node:events";
import { Miniflare } from "miniflare";
import { fileURLToPath } from "node:url";
import { generateKeyPairSync } from "node:crypto";
import { authenticate } from "./worker.mjs";

test("only a linked device confirmed by the configured Arca server is admitted", async () => {
  const req = new Request("https://relay", { headers: { "x-arca-device": "d1.mac.sig", "x-owner-account": "fake" } });
  for (const identity of [{}, { linked: false }, { linked: true, deviceId: "other", userId: "A" }]) {
    assert.equal(await authenticate(req, { IDENTITY_ORIGIN: "https://auth" }, async (url, options) => {
      assert.equal(url, "https://auth/api/arca/me"); assert.equal(options.redirect, "manual");
      return Response.json(identity);
    }), null);
  }
});

test("workerd isolates accounts, streams frames, queues a private alert, replaces tokens and removes 410s", { timeout: 25000 }, async t => {
  const pushes = [];
  let gone = false;
  let macLinked = true;
  let macChecks = 0;
  const pem = generateKeyPairSync("ec", { namedCurve: "prime256v1" }).privateKey.export({ type: "pkcs8", format: "pem" });
  const em = new Miniflare({ modules: true, scriptPath: fileURLToPath(new URL("./worker.mjs", import.meta.url)),
    modulesRules: [{ type: "ESModule", include: ["**/*.mjs"] }], compatibilityDate: "2026-02-01",
    durableObjects: { ACCOUNTS: { className: "Account", useSQLite: true }, INSTALLS: { className: "Install", useSQLite: true } },
    bindings: { IDENTITY_ORIGIN: "https://identity.invalid", APNS_TOPIC: "com.thezone.arca.voice", APNS_TEAM_ID: "test", APNS_KEY_ID: "test", APNS_PRIVATE_KEY: pem },
    outboundService: async request => {
      if (new URL(request.url).host === "identity.invalid") {
        const token = request.headers.get("x-arca-device");
        const device = token?.split(".")[1];
        if (device === "mac") macChecks++;
        if (device === "mac" || device === "mac2") {
          if (!macLinked) return Response.json({ linked: false, deviceId: device });
        }
        if (!["mac","mac2","phone","stranger"].includes(device)) return new Response(null, { status: 401 });
        return Response.json({ linked: true, userId: device === "stranger" ? "B" : "A", deviceId: device });
      }
      pushes.push({ url: request.url, payload: await request.json(), priority: request.headers.get("apns-priority") });
      if (!gone) return new Response(null, { headers: { "apns-id": "test-accepted" } });
      return Response.json({ reason: "Unregistered", timestamp: Date.now() }, { status: 410 });
    }
  });
  t.after(() => em.dispose());
  const req = (path, device, extra = {}) => em.dispatchFetch("https://relay.invalid" + path, { ...extra, headers: {
    "x-owner-account": "A", "x-owner-device": "mac", "x-arca-device": "d1." + device + ".sig", ...extra.headers
  } });
  const ws = async (path, device) => {
    const r = await req(path, device, { headers: { Upgrade: "websocket" } }); assert.equal(r.status, 101);
    r.webSocket.accept(); return r.webSocket;
  };
  const read = async socket => JSON.parse((await once(socket, "message"))[0].data);
  const send = (socket, value) => socket.send(JSON.stringify(value));
  assert.equal((await req("/hosts","unknown")).status, 401);
  assert.equal((await req("/hosts","phone",{headers:{"x-expected-account":"B"}})).status,403);
  const mac = await ws("/host","mac");
  assert.deepEqual(await (await req("/hosts","stranger")).json(), []);
  assert.equal((await req("/phone?host=mac","stranger",{headers:{Upgrade:"websocket"}})).status,404);
  assert.deepEqual(await (await req("/hosts","phone")).json(), ["mac"]);
  const phone = await ws("/phone?host=mac","phone");
  const renewed = read(mac);
  send(mac, { type: "renew", credential: "d1.mac.sig" });
  assert.deepEqual(await renewed, { type: "renewed" });
  assert.equal(macChecks, 2, "renewal revalidates identity on the existing socket");
  for (const [type, reply] of [["list","threads"],["open","snapshot"],["send","delta"]]) {
    const received = read(mac);
    send(phone,{ request: "req1", type, thread: "thread1", text: "synthetic", channel: "forged" });
    const frame = await received; assert.notEqual(frame.channel, "forged");
    const returned = read(phone);
    send(mac,{ ...frame, type: reply, text: "synthetic reply" });
    assert.equal((await returned).type, reply);
  }
  // Mac-remote frames: create and the approvals list need no thread; approve names its request and decision.
  for (const [ask, reply, forwarded] of [
    [{ type: "create", title: "From phone" }, "created", { title: "From phone" }],
    [{ type: "approvals" }, "approvals", {}],
    [{ type: "approve", thread: "thread1", approval: "request:provider:codex:1", decision: "accept" }, "approved",
      { thread: "thread1", approval: "request:provider:codex:1", decision: "accept" }],
    [{ type: "send", thread: "thread1", text: "queued on the phone", approvalCards: true }, "accepted", { thread: "thread1", approvalCards: true }],
  ]) {
    const received = read(mac);
    send(phone, { request: "req2", ...ask, channel: "forged" });
    const frame = await received;
    assert.notEqual(frame.channel, "forged");
    for (const [key, value] of Object.entries(forwarded)) assert.equal(frame[key], value);
    const returned = read(phone);
    send(mac, { channel: frame.channel, request: "req2", type: reply });
    assert.equal((await returned).type, reply);
  }
  for (const collection of ["meetings", "chats", "notes"]) {
    const next = read(mac);
    send(phone, {type:"librarySync", collection, request:"page", body:{op:"list"}, channel:"forged", owner:"B"});
    const frame = await next;
    assert.notEqual(frame.channel, "forged");
    assert.deepEqual(frame, {channel:frame.channel, type:"librarySync", collection, request:"page", body:{op:"list"}});
    const response = read(phone);
    send(mac, {channel:frame.channel, type:"libraryResult", request:"page", body:{rows:[]}});
    assert.deepEqual((await response).body, {rows:[]});
  }
  {
    const next = read(mac);
    send(phone, { type: "librarySync", collection: "meetingPrivate", request: "transfer",
      meetingPeer: { account: "B", device: "forged", host: "some-other-mac" },
      body: { op: "list", kind: "draftSync" } });
    const frame = await next;
    assert.deepEqual(frame.meetingPeer, { account: "A", device: "phone", host: "mac" });
    const response = read(phone);
    send(mac, { channel: frame.channel, type: "libraryResult", request: "transfer", body: { rows: [] } });
    assert.deepEqual((await response).body, { rows: [] });
  }
  // Malformed approve/create frames close only the sending phone socket.
  for (const bad of [{ type: "approve", thread: "thread1", approval: "x", decision: "accept; rm" }, { type: "create", title: 7 }]) {
    const probe = await ws("/phone?host=mac", "phone");
    const closed = once(probe, "close");
    send(probe, { request: "req3", ...bad });
    assert.equal((await closed)[0].code, 1003);
  }
  for (const token of ["ab".repeat(32),"cd".repeat(32)]) assert.equal((await req("/push","phone",{
    method: "PUT", body: JSON.stringify({token,sandbox:false})
  })).status,200);
  const trigger = async (event,kind) => {
    const ack = read(mac);
    send(mac,{type:"event",kind,event,thread:"thread1",text:"must stay private"});
    assert.equal((await ack).type,"queued");
  };
  await trigger("run:thread:" + "a".repeat(64) + ":ordinal:1","finished");
  for(let i=0;i<80 && !pushes.length;i++) await new Promise(r=>setTimeout(r,100));
  assert.equal(pushes.length,1);
  assert.equal(pushes[0].url,"https://api.push.apple.com/3/device/"+"cd".repeat(32));
  assert.deepEqual(pushes[0].payload,{aps:{alert:{title:"Arca · Run finished"},sound:"default"},host:"mac",thread:"thread1",account:"A"});
  gone = true;
  await trigger("request:provider:codex:1","approval");
  for(let i=0;i<40 && pushes.length<2;i++) await new Promise(r=>setTimeout(r,50));
  assert.equal(pushes[1]?.payload.aps.alert.title,"Arca · Approval needed");
  await trigger("event3","finished");
  await new Promise(r=>setTimeout(r,400));
  assert.equal(pushes.length,2, "410 registrations receive no subsequent alerts");
  const macClosed = once(mac, "close");
  const phoneClosed = once(phone, "close");
  assert.equal((await req("/revoke?device=mac","phone",{method:"DELETE"})).status,200);
  assert.equal((await macClosed)[0].code, 1008);
  assert.equal((await phoneClosed)[0].code, 1001);
  assert.equal((await req("/host","mac",{headers:{Upgrade:"websocket"}})).status,403);
  assert.deepEqual(await (await req("/hosts","phone")).json(),[]);
  const mac2 = await ws("/host", "mac2");
  const wrongDeviceClosed = once(mac2, "close");
  send(mac2, { type: "renew", credential: "d1.phone.sig" });
  assert.equal((await wrongDeviceClosed)[0].code, 1008);

  const oversized = await ws("/host", "mac2");
  const capped = once(oversized, "close");
  send(oversized, { type: "thumbnail", channel: "test", request: "test", data: "x".repeat(64 * 1024) });
  assert.equal((await capped)[0].code, 1009);
  const unlinked = await ws("/host", "mac2");
  const unlinkedClosed = once(unlinked, "close");
  macLinked = false;
  // The identity endpoint stops recognizing this installation while its socket is open.
  send(unlinked, { type: "renew", credential: "d1.mac2.sig" });
  assert.equal((await unlinkedClosed)[0].code, 1008);
});

test("wake requires its own key and queues one fixed alert per compatible phone in this account", async t => {
  const pushes = [];
  const pem = generateKeyPairSync("ec", { namedCurve: "prime256v1" }).privateKey.export({ type: "pkcs8", format: "pem" });
  const options = {
    modules: true, scriptPath: fileURLToPath(new URL("./worker.mjs", import.meta.url)),
    modulesRules: [{ type: "ESModule", include: ["**/*.mjs"] }], compatibilityDate: "2026-02-01",
    durableObjects: { ACCOUNTS: { className: "Account", useSQLite: true }, INSTALLS: { className: "Install", useSQLite: true } },
    bindings: { IDENTITY_ORIGIN: "https://identity.invalid", APNS_TOPIC: "test", APNS_TEAM_ID: "test", APNS_KEY_ID: "test", APNS_PRIVATE_KEY: pem },
    outboundService: async request => {
      const url = new URL(request.url);
      if (url.host === "identity.invalid") {
        const deviceId = request.headers.get("x-arca-device").split(".")[1];
        return Response.json({ linked: true, deviceId, userId: deviceId === "other" ? "B" : "A" });
      }
      pushes.push([url.pathname.split("/").pop(), await request.json()]);
      return new Response(null, { headers: { "apns-id": "fixture" } });
    },
  };
  const em = new Miniflare(options);
  t.after(() => em.dispose());
  const wake = (key = "test", extra = {}) => em.dispatchFetch("https://relay.invalid/wake", {
    method: "POST", headers: { authorization: "Bearer " + key },
    body: JSON.stringify({ account: "A", event: "day1", ...extra }),
  });
  assert.equal((await wake("undefined")).status, 401);
  await em.setOptions({ ...options, bindings: { ...options.bindings, WAKE_KEY: "test" } });
  assert.equal((await wake("nope")).status, 401);
  assert.equal((await wake("test", { text: "private" })).status, 400);
  assert.equal((await em.dispatchFetch("https://relay.invalid/push", {
    method: "PUT", headers: { "x-arca-device": "d1.first.sig" }, body: "x".repeat(1025),
  })).status, 413);
  for (const [device, lang, byte] of [["old", undefined, "aa"], ["other", "ko", "bb"], ["first", "ko", "cc"], ["second", "en", "dd"], ["bad", "xx", "ee"]]) {
    const res = await em.dispatchFetch("https://relay.invalid/push", {
      method: "PUT", headers: { "x-arca-device": "d1." + device + ".sig" },
      body: JSON.stringify({ lang, token: byte.repeat(32), sandbox: true }),
    });
    assert.equal(res.status, lang === "xx" ? 400 : 200);
  }
  for (const response of await Promise.all([wake(), wake()])) assert.equal(response.status, 202);
  for (let i = 0; i < 80 && pushes.length < 2; i++) await new Promise(r => setTimeout(r, 100));
  assert.equal((await wake()).status, 202);
  await new Promise(r => setTimeout(r, 400));
  const alert = title => ({ aps: { alert: { title }, sound: "default" }, account: "A", kind: "promise" });
  assert.deepEqual(pushes.sort(), [
    ["cc".repeat(32), alert("Arca · 챙길 약속이 있어요")],
    ["dd".repeat(32), alert("Arca · Something you promised is due")],
  ]);
});
