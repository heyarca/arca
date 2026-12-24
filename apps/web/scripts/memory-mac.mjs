// Started by the daemon's Rust integration test. Only the database pool is
// substituted. The phone uses a different signed device on the same account.
import assert from "node:assert/strict";
import { randomBytes, randomUUID } from "node:crypto";
import { createServer } from "node:http";
import { createInterface } from "node:readline";
import { mock } from "node:test";
import { issueDeviceToken } from "../lib/arca/device.ts";
import { startTestPostgres } from "../lib/db/test-postgres.ts";

delete process.env.DATABASE_URL;
for (const key of ["ARCA_MEMORY_KEY", "ARCA_DEVICE_SECRET", "ARCA_SESSION_SECRET"]) {
  process.env[key] = randomBytes(32).toString("base64");
}
const pg = await startTestPostgres();
try {
  mock.module(new URL("../lib/db/client.ts", import.meta.url), {
    namedExports: { db: () => pg.database, hasDatabase: () => true },
  });
  const root = await import("../app/api/memory/route.ts");
  const records = await import("../app/api/memory/records/route.ts");
  const answers = await import("../app/api/memory/answers/route.ts");
  const sync = await import("../app/api/memory/sync/route.ts");
  for (const name of ["0000_aromatic_shen", "0001_married_namora", "0002_late_human_fly",
    "0003_dashing_tattoo", "0006_commitment_loop", "0008_people", "0015_cloud_memory"]) await pg.apply(name);
  const mac = issueDeviceToken(), phone = issueDeviceToken();
  const owner = randomUUID(), org = randomUUID();
  await pg.client`INSERT INTO organizations (id, name) VALUES (${org}, 'Fixture')`;
  await pg.client`INSERT INTO users (id, organization_id, email) VALUES (${owner}, ${org}, 'mac@example.test')`;
  await pg.client`INSERT INTO devices (id, user_id, organization_id) VALUES
    (${mac.deviceId}, ${owner}, ${org}), (${phone.deviceId}, ${owner}, ${org})`;
  const conflict = await root.PUT(new Request("http://localhost/api/memory", {
    method: "PUT", headers: { "x-arca-device": mac.token, "x-arca-expected-owner": randomUUID() },
  }));
  assert.equal(conflict.status, 403);
  const handlers = { "/api/memory": root, "/api/memory/sync": sync, "/api/memory/records": records };
  const server = createServer(async (req, res) => {
    const url = new URL(req.url, "http://127.0.0.1");
    const chunks = [];
    for await (const chunk of req) chunks.push(chunk);
    const response = await handlers[url.pathname][req.method](new Request(url, {
      method: req.method, headers: req.headers, body: chunks.length ? Buffer.concat(chunks) : undefined,
    }));
    res.writeHead(response.status, Object.fromEntries(response.headers));
    res.end(await response.text());
  });
  await new Promise(resolve => server.listen(0, "127.0.0.1", resolve));
  try {
    const base = "http://127.0.0.1:" + server.address().port + "/api/memory";
    console.log(JSON.stringify({ base, owner, token: mac.token }));
    const headers = { "x-arca-device": phone.token };
    for await (const command of createInterface({ input: process.stdin })) {
      const { epoch } = await (await root.GET(new Request(base, { headers }))).json();
      const page = await records.GET(new Request(base + "/records?epoch=" + epoch, { headers }));
      const promise = (await page.json()).records.find(row => row.kind === "promise");
      assert.equal(promise.body.action, "Bring a blue folder");
      assert.equal(promise.body.promisor, "me");
      if (command === "answer") {
        assert.equal(promise.body.status, "open");
        const body = JSON.stringify({ id: "from-phone", promiseId: promise.id, action: "done" });
        const response = await answers.POST(new Request(base + "/answers", { method: "POST", headers, body }));
        assert.equal(response.status, 200);
        console.log("answered");
      } else {
        assert.equal(promise.body.status, "done");
        assert.equal((await pg.client`SELECT id FROM memory_answers`).length, 0);
        console.log("checked");
        break;
      }
    }
  } finally {
    server.close();
    server.closeAllConnections();
  }
} finally {
  await pg.close();
}
