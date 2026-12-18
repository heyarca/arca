import assert from "node:assert/strict";
import { execFileSync, spawn } from "node:child_process";
import { randomUUID } from "node:crypto";
import { once } from "node:events";
import { copyFileSync, linkSync, mkdtempSync, rmSync } from "node:fs";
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

test("a phone note reaches Mac Memory through the relay and a stale edit comes back as a conflict", { timeout: 60000 }, async t => {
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
  const phone = await connect();
  const notes = async body => (await phone.read(phone.send("librarySync",{collection:"notes",body}), "libraryResult")).body;
  const id = randomUUID();
  const text = "# 장보기\n- [ ] 우유\n- [ ] 달걀";
  const saved = (await notes({op:"put", id, markdown:text, base:null, updatedAt:Date.now()})).saved;
  assert.equal(saved.id, id);
  // The Mac's own notes list (Memory -> Write) shows the phone's note, titled by its first line.
  const listed = (await local("/v3/notes")).notes.find(n => n.id === id);
  assert.equal(listed.title, "장보기");
  // The Mac edits it; a phone edit based on the old text is refused and gets the Mac's text back.
  await local("/v3/notes/" + id, { markdown: text + "\n- [ ] 빵" });
  const stale = await notes({op:"put", id, markdown:text + "\n- [ ] 치즈", base:saved.hash});
  assert.equal(stale.conflict, true);
  assert.equal(stale.note.markdown, text + "\n- [ ] 빵");
  const manifest = await notes({op:"list"});
  assert.equal(manifest.rows.find(r => r.id === id).hash, stale.note.hash);
  assert.equal((await notes({op:"get", id})).markdown, text + "\n- [ ] 빵");
  assert.equal((await notes({op:"delete", id, base:stale.note.hash})).deleted, true);
  assert.equal((await local("/v3/notes")).notes.some(n => n.id === id), false);
});
