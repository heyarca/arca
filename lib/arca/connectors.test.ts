import { createHash } from "node:crypto";
import { test } from "node:test";
import assert from "node:assert/strict";
import { composioEntity } from "../cloud.ts";
import { createConnectorHandler } from "./connectors.ts";

const free = "synthetic-legacy@arca.device";
const linked = "linked@example.test";
const invited = "invited@example.test";
const origin = "https://arca.example.test/api/arca/cloud/composio/";
const list = ["connected_accounts"];
const execute = ["tools", "execute", "GMAIL_GET_PROFILE"];
const newReq = (path: string[], args?: Record<string, unknown>) => new Request(origin + path.join("/"), {
  method: args ? "POST" : "GET",
  body: args ? JSON.stringify(args) : undefined,
});

function harness({ invite, device, session, owner = "user-b" }: { invite?: string; device?: string; session?: string; owner?: string } = {}) {
  const calls: { url: URL; init: RequestInit }[] = [];
  const handle = createConnectorHandler({
    credentials: async () => ({ sessionEmail: session ?? null, deviceEmail: device ?? null, owner, organizationId: "org-b" }),
    inviteEmail: () => invite ?? null,
    apiKey: () => "synthetic-provider-key",
    meter: async () => null,
    fetch: async (input, init) => {
      const url = new URL(String(input));
      calls.push({ url, init: init! });
      if (url.pathname.endsWith("/connected_accounts")) {
        const owner = url.searchParams.get("user_ids");
        return Response.json({ items: [
          { id: "own-id", user_id: owner, status: "ACTIVE", toolkit: { slug: "gmail" }, details: "not returned" },
          { id: "different-user", user_id: "different-entity", status: "ACTIVE", toolkit: { slug: "gmail" } },
          { id: "missing-owner", status: "ACTIVE", toolkit: { slug: "gmail" } },
        ] });
      }
      return Response.json({ ok: true });
    },
  });
  return { handle, calls };
}

test("no private provider call is made for anonymous or synthetic account grants", async () => {
  for (const option of [{}, { invite: free }, { invite: free, device: free }, { invite: free, session: free }]) {
    const { handle, calls } = harness(option);
    const response = await handle(newReq(list), list);
    assert.equal(response.status, 401);
    assert.deepEqual(calls, []);
  }
});

test("a valid invite is scoped to its own entity and never returns connector credentials", async () => {
  const { handle, calls } = harness({ invite: invited });
  const response = await handle(new Request(origin + "connected_accounts?user_ids=ignored"), list);
  assert.deepEqual(await response.json(), { items: [{ id: "own-id", status: "ACTIVE", toolkit: { slug: "gmail" } }] });
  assert.equal(calls[0].url.searchParams.get("user_ids"), composioEntity(invited));
  assert.equal(calls[0].init.redirect, "error");
});

test("linked device and explicit session use their account instead of a grant's namespace", async () => {
  for (const [credentials, email] of [
    [{ device: linked, invite: free }, linked],
    [{ device: linked, invite: invited }, linked],
    [{ device: linked, invite: invited, session: "session@example.test" }, "session@example.test"],
  ] as const) {
    const { handle, calls } = harness(credentials);
    assert.equal((await handle(newReq(list), list)).status, 200);
    assert.equal(calls[0].url.searchParams.get("user_ids"), composioEntity(email));
  }
});

test("tool selection is limited to the caller's scoped active accounts", async () => {
  const { handle, calls } = harness({ device: linked });
  const response = await handle(newReq(execute, { connected_account_id: "own-id", user_id: "ignored", arguments: {} }), execute);
  assert.equal(response.status, 200);
  assert.deepEqual(JSON.parse(String(calls[1].init.body)), { user_id: composioEntity(linked), connected_account_id: "own-id", arguments: {} });
  const refused = await handle(newReq(execute, { connected_account_id: "different-user", arguments: {} }), execute);
  assert.equal(refused.status, 404);
  assert.equal(calls.filter((call) => call.init.method === "POST").length, 1);
});

test("the connector route does not forward arbitrary project operations or malformed JSON", async () => {
  const { handle, calls } = harness({ invite: invited });
  assert.equal((await handle(newReq(["unsupported"]), ["unsupported"])).status, 404);
  assert.equal((await handle(new Request(origin + "connected_accounts/link", { method: "POST", body: "null" }), ["connected_accounts", "link"])).status, 400);
  assert.deepEqual(calls, []);
});

test("the Mac's meeting sharing can look up its own Slack DM and channels through the proxy", async () => {
  for (const slug of ["SLACK_FIND_USER_BY_EMAIL_ADDRESS", "SLACK_LIST_CONVERSATIONS"]) {
    const path = ["tools", "execute", slug];
    const { handle } = harness({ device: linked });
    // Allowed past the operation check; with no active Slack account for this caller it is the account lookup that refuses, not the route.
    assert.equal((await handle(newReq(path, { arguments: {} }), path)).status, 404);
    assert.deepEqual(await (await handle(newReq(path, { arguments: {} }), path)).json(), { error: "connector_account_not_found" });
  }
});

test("a daemon started for one account is refused once its device belongs to another", async () => {
  for (const path of [list, ["connected_accounts", "link"], execute]) {
    const { handle, calls } = harness({ device: linked, owner: "user-b" });
    const body = path.length === 2 ? { auth_config_id: "ac" } : path === execute ? { arguments: {} } : undefined;
    const req = (owner?: string) => new Request(origin + path.join("/"), {
      method: body ? "POST" : "GET", body: body && JSON.stringify(body),
      headers: owner ? { "x-arca-expected-owner": owner } : {},
    });
    const refused = await handle(req("user-a"), path);
    assert.equal(refused.status, 403);
    assert.deepEqual(await refused.json(), { error: "connector_owner_mismatch" });
    assert.deepEqual(calls, []);
    assert.equal((await handle(req("user-b"), path)).status, 200);
    assert.equal((await handle(req(), path)).status, 200);
  }
});

test("mail import requires the same organization even when the user did not change", async () => {
  const { handle, calls } = harness({ device: linked });
  const profile = (org: string) => createHash("sha256").update(JSON.stringify([org, "user-b"])).digest("hex");
  for (const path of [list, execute, ["tools", "execute", "GMAIL_FETCH_EMAILS"]]) {
    const request = (org: string) => {
      const r = newReq(path, path === list ? undefined : { arguments: {} });
      r.headers.set("x-arca-expected-owner", "user-b");
      r.headers.set("x-arca-expected-profile", profile(org));
      return r;
    };
    const before = calls.length;
    assert.equal((await handle(request("org-a"), path)).status, 403);
    assert.equal(calls.length, before);
    const accepted = await handle(request("org-b"), path);
    assert.equal(accepted.status, 200);
    assert.equal(accepted.headers.get("x-arca-profile"), profile("org-b"));
  }
});
