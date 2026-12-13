import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { once } from "node:events";
import { copyFileSync, linkSync, mkdirSync, readFileSync, mkdtempSync, rmSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { createInterface } from "node:readline";
import { test } from "node:test";
import { setTimeout as delay } from "node:timers/promises";
import { fileURLToPath } from "node:url";
import { Miniflare } from "miniflare";
import WebSocket from "ws";

const here = dirname(fileURLToPath(import.meta.url));
const bearer = "ac".repeat(32);

async function until(label, fn) {
  const end = Date.now() + 12000;
  while (Date.now() < end) {
    const value = await fn();
    if (value) return value;
    await delay(25);
  }
  throw new Error("Timed out waiting for " + label);
}

test("a phone reconnects and updates an offline desktop meeting through the authenticated relay", { timeout: 60000 }, async t => {
  const profile = mkdtempSync(join(tmpdir(), "arca-phone-"));
  const meter = [];
  const sockets = [];
  let daemon;
  const relay = new Miniflare({
    host: "127.0.0.1", modules: true, modulesRoot: here, scriptPath: join(here, "fixtures/metered-worker.mjs"),
    modulesRules: [{ type: "ESModule", include: ["**/*.mjs"] }], compatibilityDate: "2026-02-01",
    durableObjects: { ACCOUNTS: { className: "Account", useSQLite: true }, INSTALLS: { className: "Install", useSQLite: true } },
    bindings: { IDENTITY_ORIGIN: "https://identity.invalid" },
    serviceBindings: { METER: req => { meter.push(new URL(req.url).pathname); return new Response(); } },
    outboundService: async req => {
      if (req.url === "https://identity.invalid/api/arca/me") {
        const device = ["phone", "mac"].find(id => req.headers.get("x-arca-device") === "d1." + id + ".sig");
        return device ? Response.json({ linked: true, userId: "fixture", deviceId: device }) : new Response(null, { status: 401 });
      }
      throw new Error("Unexpected external request");
    }
  });
  t.after(async () => {
    for (const ws of sockets) ws.terminate();
    if (daemon && daemon.exitCode === null && daemon.signalCode === null) {
      const exited = once(daemon, "exit");
      daemon.kill("SIGTERM");
      await exited;
    }
    try { await relay.dispose(); } finally { rmSync(profile, { recursive: true, force: true }); }
  });

  const origin = (await relay.ready).origin;
  const wsBase = origin.replace(/^http:/, "ws:");
  const target = JSON.parse(execFileSync("cargo", ["metadata", "--format-version=1", "--no-deps"], { cwd: here })).target_directory;
  const meetingID = randomUUID();
  const meetingDir = join(profile, "meetings", meetingID);
  mkdirSync(meetingDir, {recursive:true});
  writeFileSync(join(meetingDir,"meeting.json"), JSON.stringify({
    id:meetingID, createdAt:1000, phase:"complete", choice:{}, segments:[{startMs:100,endMs:200,text:"Desktop offline transcript"}],
    notes:{title:"Desktop offline meeting",tldr:"Cedar project",topics:[],decisions:[],promises:[]},
    durationMs:200,transcriptionMs:0,notesMs:0
  }));
  writeFileSync(join(meetingDir,"import.wav"),"synthetic local audio");
  const binary = join(profile, "arca-harnessd");
  try {
    linkSync(join(target, "debug/arca-harnessd"), binary);
  } catch (e) {
    if (e.code !== "EXDEV") throw e;
    copyFileSync(join(target, "debug/arca-harnessd"), binary);
  }
  daemon = spawn(binary, ["--desktop-chat", profile, join(here, "fixtures/phone-engine.mjs"), "fixture"], {
    env: { PATH: process.env.PATH, HOME: profile, ARCA_PHONE_RELAY_WSS: wsBase + "/host", TOKIO_WORKER_THREADS: "2" },
    stdio: ["pipe", "pipe", "pipe"]
  });
  daemon.stdin.end(bearer);
  const lines = createInterface({ input: daemon.stdout });
  const [ready] = await once(lines, "line", { signal: AbortSignal.timeout(5000) });
  const port = /^listening (\d+)$/.exec(ready)?.[1];
  assert.ok(port);
  const localResponse = async (path, body) => {
    const response = await fetch("http://127.0.0.1:" + port + path, {
      method: body === undefined ? "GET" : "POST",
      headers: { authorization: "Bearer " + bearer, "content-type": "application/json" }, body: JSON.stringify(body)
    });
    assert.ok(response.ok, path + " " + response.status);
    return response;
  };
  const local = async (path, body) => {
    const response = await localResponse(path, body);
    return response.status === 204 ? null : response.json();
  };
  const phoneHeaders = { "x-arca-device": "d1.phone.sig" };
  const http = (path, options) => fetch(origin + path, { headers: phoneHeaders, ...options });
  const count = path => meter.filter(entry => entry === path).length;
  async function connect() {
    const ws = new WebSocket(wsBase + "/phone?host=mac", { headers: phoneHeaders });
    sockets.push(ws);
    const frames = [];
    ws.on("message", data => frames.push(JSON.parse(data)));
    await once(ws, "open", { signal: AbortSignal.timeout(5000) });
    return {
      ws,
      send(type, body = {}) {
        const request = randomUUID();
        ws.send(JSON.stringify({ type, request, ...body }));
        return request;
      },
      read: async (request, type) => until(type, () => {
        const index = frames.findIndex(f => f.request === request);
        if (index < 0) return;
        const [frame] = frames.splice(index, 1);
        assert.equal(frame.type, type);
        return frame;
      })
    };
  }

  await local("/phone-link/session", { account: "fixture", token: "d1.mac.sig" });
  await until("Mac upgrade", () => count("/upgrade/host"));
  assert.deepEqual(await (await http("/hosts")).json(), ["mac"]);
  let phone = await connect();
  const library = async body => (await phone.read(phone.send("librarySync",{collection:"meetings",body:{...body, shareAuthorityV1:true}}), "libraryResult")).body;
  let manifest = await library({op:"list"});
  const [record] = manifest.rows;
  assert.equal(record.id, meetingID);
  const download = await library({op:"get",uid:record.uid,rev:record.rev});
  const phoneCopy = JSON.parse(Buffer.from(download.data,"base64"));
  assert.equal(phoneCopy.segments[0].text,"Desktop offline transcript");
  const privateRequest = async body => (await phone.read(phone.send("librarySync", {collection: "meetingPrivate", body}), "libraryResult")).body;
  const devices = "/v3/meetings/devices";
  const invite = await local(devices, {op:"start", label:"Synthetic phone"});
  assert.equal((await privateRequest({op:"pair", code:invite.pairingCode})).paired, true);
  const [pair] = (await local(devices)).devices;
  const offers = async kind => (await privateRequest({op:"list", kind})).rows;
  await local(`/v3/meetings/${meetingID}/draft`, {text:"Private synthetic draft", includeInNotes:false});
  assert.deepEqual(await offers("draftSync"), []);
  assert.equal((await local(devices + "/once", {meeting:meetingID, kind:"draftSync", id:pair.id})).queued, true);
  assert.deepEqual(await offers("audioSync"), []);
  const [offer] = await offers("draftSync");
  assert.equal(offer.uid, meetingID);
  const transfer = {kind:"draftSync", meeting:meetingID, ticket:offer.ticket};
  const chunk = await privateRequest({...transfer, op:"get", file:0, offset:0});
  assert.equal(Buffer.from(chunk.data,"base64").toString(), "Private synthetic draft");
  assert.equal((await privateRequest({...transfer, op:"validate"})).valid, true);
  assert.equal((await privateRequest({...transfer, op:"ack", occupied:false})).received, true);
  assert.deepEqual(await offers("draftSync"), []);
  assert.deepEqual((await local("/v3/meetings/auto-yes")).selected, []);
  const disconnected = once(phone.ws,"close");
  phone.ws.close(1000);
  await disconnected;
  assert.equal(phoneCopy.macOriginV1, true);
  phoneCopy.roughMarkdown = "Legacy phone note";
  phoneCopy.title = "Offline change from phone";
  const payload = Buffer.from(JSON.stringify(phoneCopy));
  phone = await connect();
  const meetingUpload = {op:"put",uid:record.uid,base:record.rev,upload:randomUUID(),size:payload.length,offset:0,data:payload.toString("base64")};
  const acknowledged = await library(meetingUpload);
  assert.equal(typeof acknowledged.rev,"string");
  assert.equal((await library(meetingUpload)).conflict,true);
  manifest = await library({op:"list"});
  assert.equal(manifest.rows.length,1);
  assert.equal(manifest.rows[0].rev,acknowledged.rev);
  const detail = await local("/v3/meetings/"+meetingID);
  assert.equal(detail.meeting.notes.title, phoneCopy.title);
  assert.ok(!detail.meeting.notes.topics.some(t=>t.body===phoneCopy.roughMarkdown));
  const readBack = await library({op:"get", uid:record.uid, rev:acknowledged.rev});
  assert.equal(JSON.parse(Buffer.from(readBack.data,"base64")).roughMarkdown, phoneCopy.roughMarkdown);
  assert.equal(readFileSync(join(meetingDir,"import.wav"),"utf8"),"synthetic local audio");
});
