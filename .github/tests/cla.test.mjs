// SPDX-License-Identifier: AGPL-3.0-only
// Adapted for Arca on 2026-12-17. See .github/scripts/cla/NOTICE.md.
import { expect, test } from "bun:test";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { createGitHubClient, GitHubApiError } from "../scripts/cla/github.mjs";
import { runCla, loadPullRequest, SIGN_TEXT, STATUS_CONTEXT, parseStorage } from "../scripts/cla/check.mjs";
import { initializeStorage } from "../scripts/cla/initialize.mjs";

// Fictional accounts and IDs. The owner fixture only proves that the owner is
// not exempt; no test records a signature for a real account.
const REPO = "heyarca/arca";
const SHA = "a".repeat(40);
const BASE = "b".repeat(40);
const NEXT = "d".repeat(40);
const ledger = `/repos/${REPO}/contents/signatures/cla.json`;
const owner = { login: "junhoyeo", databaseId: 1, __typename: "User" };
const alice = { login: "alice", databaseId: 2, __typename: "User" };
const bob = { login: "bob", databaseId: 3, __typename: "User" };
const bot = { login: "github-actions[bot]", databaseId: 41898282, __typename: "User" };
const aliceSigned = { signedContributors: [{ id: alice.databaseId, name: alice.login }] };
const asRestUser = (user) => ({ login: user.login, id: user.databaseId,
  type: user.login.endsWith("[bot]") ? "Bot" : "User" });
const signature = (user = alice, body = SIGN_TEXT, id = 31) => ({ id, body,
  user: asRestUser(user), created_at: "2026-12-15T00:00:00Z" });
const commit = (authors = [alice], i = 1) => ({ id: `commit-${i}`, oid: i.toString(16).padStart(40, "0"), authors });
const response = (data, status = 200, headers) => new Response(JSON.stringify(data), { status, headers });
const connection = (nodes, cursor, size = 100) => {
  const start = cursor ? Number(cursor) : 0;
  return { nodes: nodes.slice(start, start + size), totalCount: nodes.length,
    pageInfo: { hasNextPage: start + size < nodes.length, endCursor: String(start + size) } };
};
const failure = (promise) => promise.then(() => { throw new Error("expected a rejection"); }, (error) => error);

function fixture(options = {}) {
  const commits = options.commits ?? [commit([alice])];
  const comments = options.comments ?? [];
  let doc = options.document ?? { signedContributors: [] };
  let conflicts = 0;
  const pr = { number: 42, state: "open", head: { sha: SHA }, base: { ref: "main", sha: BASE, repo: { full_name: REPO, id: 101 } },
    user: asRestUser(options.author ?? alice), commits: commits.length, ...options.pr };
  const event = { action: "opened", repository: { full_name: REPO, id: 101, default_branch: "main" }, pull_request: { number: 42 }, ...options.event };
  const calls = [];
  let prReads = 0;
  let written = false;
  let commentUpdated = false;
  const fetchMock = async (url, init) => {
    const path = url.pathname;
    const body = init.body ? JSON.parse(init.body) : undefined;
    calls.push({ path, method: init.method, body, url: url.href, init });
    expect(init.redirect).toBe("error");
    expect(init.signal).toBeInstanceOf(AbortSignal);
    if (init.method === "POST" && path === "/graphql") {
      const variables = body.variables;
      if (variables.before) {
        const blob = { oid: "f".repeat(40), __typename: "Blob" };
        return response({ data: { repository: { before: blob, after: blob, ...options.ledgerObjects } } });
      }
      if (variables.id) {
        const item = commits.find((item) => item.id === variables.id);
        return response({ data: { node: { authors: connection(item.authors.map((user) => ({ user })), variables.cursor) } } });
      }
      const page = connection(commits.map((item) => ({ commit: { ...item,
        authors: connection(item.authors.map((user) => ({ user })), null) } })), variables.cursor);
      if (options.truncateCommits) page.pageInfo.hasNextPage = false;
      if (options.repeatCursor && variables.cursor) page.pageInfo = { hasNextPage: true, endCursor: variables.cursor };
      return response({ data: { repository: { pullRequest: { headRefOid: options.graphHead ?? SHA, commits: page } } } });
    }
    if (init.method === "GET" && path.endsWith("/pulls/42")) {
      prReads++;
      if (commentUpdated && options.ledgerAfterComment) {
        doc = options.ledgerAfterComment;
        return response({ ...pr, base: { ...pr.base, sha: NEXT } });
      }
      if (options.ledgerAtFinalCheck && prReads >= 3) {
        doc = options.ledgerAtFinalCheck;
        return response({ ...pr, base: { ...pr.base, sha: NEXT } });
      }
      if (written) return response({ ...pr, base: { ...pr.base, sha: NEXT }, ...options.afterWrite });
      return response(options.changedPr && prReads > 1 ? { ...pr, ...options.changedPr } : pr);
    }
    if (init.method === "GET" && path === `/repos/${REPO}/compare/${BASE}...${NEXT}`) {
      return response({ status: "ahead", merge_base_commit: { sha: BASE },
        files: [{ filename: "signatures/cla.json", status: "modified" }], ...options.comparison });
    }
    if (init.method === "GET" && path === `/repos/${REPO}/compare/${written ? NEXT : BASE}...${SHA}`) {
      return response({ merge_base_commit: { sha: "9".repeat(40) }, files: options.files ?? [] });
    }
    if (init.method === "GET" && path.includes("/contents/")) {
      if (options.storageError) return response({ message: "error" }, options.storageError);
      const version = commentUpdated && options.ledgerAfterComment ? "f" : written ? "e" : conflicts ? "d" : "c";
      return response({ type: "file", encoding: "base64", sha: version.repeat(40),
        content: Buffer.from(JSON.stringify(doc)).toString("base64") });
    }
    if (init.method === "GET" && (path.endsWith("/comments") || path.endsWith("/pulls"))) {
      const items = path.endsWith("/pulls") ? (options.openPrs ?? [pr]) : comments;
      if (path.endsWith("/pulls")) expect(url.searchParams.get("state")).toBe("open");
      const page = Number(url.searchParams.get("page") ?? 1);
      const pageSize = 100;
      const nextUrl = new URL(url);
      nextUrl.searchParams.set("page", String(page + 1));
      if (options.canonicalLinks) nextUrl.pathname = path.replace(`/repos/${REPO}`, "/repositories/101");
      const headers = page * pageSize < items.length
        ? { link: `<${nextUrl.href}>; rel="next"` } : undefined;
      return response(items.slice((page - 1) * pageSize, page * pageSize), 200, headers);
    }
    if (["POST", "PATCH", "PUT"].includes(init.method)) {
      if (path.includes("/comments")) commentUpdated = true;
      if (init.method === "PUT" && (options.writeConflict || (options.conflictOnce && conflicts === 0))) {
        conflicts++;
        doc = options.concurrentDocument ?? doc;
        return response({ message: "conflict" }, 409);
      }
      if (init.method === "PUT") {
        if (options.writeError) return response({ message: "write denied" }, options.writeError);
        if (options.unconfirmedWrite) return response({});
        written = true;
        doc = JSON.parse(Buffer.from(body.content, "base64").toString("utf8"));
        return response({ commit: { sha: NEXT }, content: { sha: "e".repeat(40) } });
      }
      return response({ id: 1000 });
    }
    throw new Error(`Unexpected request ${init.method} ${url}`);
  };
  const api = createGitHubClient("test-token", fetchMock);
  return { calls, api, event, run: (extra = {}) => runCla({ api, repository: REPO, eventName: "pull_request_target", event, ...extra }) };
}
const writes = (f) => f.calls.filter((call) => ["POST", "PUT", "PATCH"].includes(call.method) && call.path !== "/graphql");
const signaturesWritten = (f) => {
  const write = f.calls.find((call) => call.method === "PUT");
  return write ? JSON.parse(Buffer.from(write.body.content, "base64").toString("utf8")).signedContributors : [];
};
const statusStates = (f) => f.calls.filter((call) => call.path.includes("/statuses/")).map((call) => {
  expect(call.body.context).toBe(STATUS_CONTEXT);
  return call.body.state;
});
const promptBodies = (f) => writes(f).filter((call) => call.path.includes("/comments")).map((call) => call.body.body);
const commentEvent = (f, body) => ({ ...f.event, action: "created", issue: { number: 42, pull_request: {} }, comment: { body } });

test("the exact full comment signs once and preserves consent evidence", async () => {
  const f = fixture({ comments: [signature(), signature(alice, SIGN_TEXT, 32)] });
  expect((await f.run()).state).toBe("success");
  expect(statusStates(f)).toEqual(["pending", "success"]);
  const saved = signaturesWritten(f);
  expect(saved.length).toBe(1);
  expect(saved[0]).toMatchObject({ id: alice.databaseId, name: alice.login, body: SIGN_TEXT, comment_id: 31,
    repoId: 101, pullRequestNo: 42, commentUrl: `https://github.com/${REPO}/pull/42#issuecomment-31` });
  const put = f.calls.find((call) => call.method === "PUT");
  expect(put.path).toBe(ledger);
  expect(put.body.branch).toBe("main");
  expect(put.body.message).toBe("@alice has signed the CLA in heyarca/arca#42");
  expect(put.body.author).toBeUndefined();
  expect(put.body.committer).toBeUndefined();
  expect(put.body.sha).toBe("c".repeat(40));
});

for (const body of [
  `I do NOT agree to this CLA. I will not post "${SIGN_TEXT}".`,
  `> ${SIGN_TEXT}`, `"${SIGN_TEXT}"`, `\`${SIGN_TEXT}\``,
  `${SIGN_TEXT}\nI refuse.`, `${SIGN_TEXT} `, `\n${SIGN_TEXT}`, SIGN_TEXT.toLowerCase(),
  `$(touch /tmp/cla-should-not-exist) ${SIGN_TEXT}`,
]) {
  test(`reject non-exact consent: ${JSON.stringify(body)}`, async () => {
    const f = fixture({ comments: [signature(alice, body)] });
    expect((await f.run()).state).toBe("failure");
    expect(signaturesWritten(f).length).toBe(0);
  });
}

test("the repository owner is not exempt", async () => {
  const f = fixture({ author: owner, commits: [commit([owner])] });
  const result = await f.run();
  expect(result.state).toBe("failure");
  expect(result.unsigned).toEqual([{ id: owner.databaseId, name: owner.login }]);
  expect(statusStates(f)).toEqual(["pending", "failure"]);
  expect(f.calls.some((call) => call.path.includes("/contents/"))).toBe(true);
  expect(signaturesWritten(f).length).toBe(0);
  const [prompt] = promptBodies(f);
  expect(prompt).toContain("Awaiting a signature from: @junhoyeo.");
  expect(prompt).toContain(`\n\n${SIGN_TEXT}\n\n`);
});
test("a contributor's signature does not cover the owner", async () => {
  const f = fixture({ author: owner, commits: [commit([owner, alice])], comments: [signature(alice)] });
  const result = await f.run();
  expect(result.state).toBe("failure");
  expect(result.unsigned).toEqual([{ id: owner.databaseId, name: owner.login }]);
  expect(signaturesWritten(f).map((entry) => entry.id)).toEqual([alice.databaseId]);
});
test("every pull request needs the CLA; there is no path scope", async () => {
  const f = fixture();
  expect((await f.run()).state).toBe("failure");
  expect(f.calls.some((call) => call.path.endsWith("/files"))).toBe(false);
});

for (const count of [101, 251]) {
  test(`checks the new unsigned author in commit ${count}`, async () => {
    const f = fixture({ document: aliceSigned,
      commits: [...Array.from({ length: count - 1 }, (_, i) => commit([alice], i + 1)), commit([bob], count)] });
    const result = await f.run();
    expect(result.state).toBe("failure");
    expect(result.unsigned).toEqual([{ id: 3, name: "bob" }]);
    expect(f.calls.filter((call) => call.path === "/graphql").length).toBe(Math.ceil(count / 100));
  });
}
for (const index of [31, 131]) {
  test(`reads a signature at comment ${index}`, async () => {
    const comments = Array.from({ length: index - 1 }, (_, i) => signature(alice, `discussion ${i}`, i + 1));
    const f = fixture({ comments: [...comments, signature(alice, SIGN_TEXT, index)] });
    expect((await f.run()).state).toBe("success");
    expect(signaturesWritten(f)[0].comment_id).toBe(index);
    expect(f.calls.filter((call) => call.method === "GET" && call.path.endsWith("/comments")).length).toBe(Math.ceil(index / 100));
  });
}

test("paginates coauthors and requires a late coauthor independently", async () => {
  const f = fixture({ document: aliceSigned, commits: [commit([...Array.from({ length: 100 }, () => alice), bob])] });
  expect((await f.run()).unsigned).toEqual([{ id: 3, name: "bob" }]);
  expect(f.calls.filter((call) => call.body?.variables?.id).length).toBe(1);
});
test("unknown authors fail closed instead of borrowing the committer's identity", async () => {
  const f = fixture({ document: aliceSigned, commits: [commit([null])] });
  const result = await f.run();
  expect(result.state).toBe("failure");
  expect(result.unknown.length).toBe(1);
  expect(promptBodies(f).some((body) => body.includes("not linked to a GitHub account"))).toBe(true);
});
test("the pull request author must sign even when every commit author has signed", async () => {
  const f = fixture({ author: bob, commits: [commit([alice])], document: aliceSigned });
  expect((await f.run()).unsigned).toEqual([{ id: 3, name: "bob" }]);
});
test("GitHub Actions is exempt by numeric account ID even when GraphQL returns a User", async () => {
  const f = fixture({ author: bot, commits: [commit([bot])], storageError: 404 });
  expect((await f.run()).state).toBe("success");
  expect(f.calls.some((call) => call.path.includes("/contents/"))).toBe(false);
});
test("a bot-looking login cannot borrow a trusted automation account's exemption", async () => {
  const other = { ...bot, databaseId: 4321, login: "new-app[bot]" };
  const f = fixture({ commits: [commit([alice, other])], document: aliceSigned });
  expect((await f.run()).state).toBe("failure");
  expect(statusStates(f)).toEqual(["pending", "failure"]);
});
test("known automation is recognized across login changes", async () => {
  const f = fixture({ commits: [commit([{ ...bot, login: "renamed-service" }])], document: aliceSigned });
  expect((await f.run()).state).toBe("success");
});
test("a bot co-author does not exempt the human author", async () => {
  const f = fixture({ commits: [commit([alice, bot])] });
  expect((await f.run()).unsigned).toEqual([{ id: alice.databaseId, name: alice.login }]);
});
test("a signed GitHub id remains signed after a login rename", async () => {
  const f = fixture({ document: { signedContributors: [{ id: alice.databaseId, name: "previous-name" }] } });
  expect((await f.run()).state).toBe("success");
  expect(signaturesWritten(f).length).toBe(0);
});
test("an account reusing a signed login does not inherit its signature", async () => {
  const f = fixture({ document: { signedContributors: [{ id: 999, name: alice.login }] } });
  expect((await f.run()).state).toBe("failure");
});
test("an unrelated commenter cannot sign for the contributor", async () => {
  const f = fixture({ comments: [signature(bob)] });
  expect((await f.run()).state).toBe("failure");
  expect(signaturesWritten(f).length).toBe(0);
});
test("a passing pull request without an earlier prompt gets no comment", async () => {
  const f = fixture({ document: aliceSigned });
  expect((await f.run()).state).toBe("success");
  expect(promptBodies(f)).toEqual([]);
});

test("rechecking an existing signature preserves its trailing CRLF and signs only once", async () => {
  const body = `${SIGN_TEXT}\r\n\r\n`;
  const f = fixture({ comments: [signature(alice, body)] });
  expect((await f.run({ eventName: "issue_comment", event: commentEvent(f, "recheck") })).state).toBe("success");
  const saved = signaturesWritten(f);
  expect(saved).toHaveLength(1);
  expect(saved[0]).toMatchObject({ id: alice.databaseId, body });

  const next = fixture({ document: { signedContributors: saved } });
  expect((await next.run()).state).toBe("success");
  expect(signaturesWritten(next)).toHaveLength(0);
});

for (const body of ["recheck", SIGN_TEXT, `${SIGN_TEXT}\n`]) {
  test(`an issue_comment ${JSON.stringify(body)} evaluates the current pull request`, async () => {
    const f = fixture({ comments: [signature(alice, body)] });
    const result = await f.run({ eventName: "issue_comment", event: commentEvent(f, body) });
    expect(result.state).toBe(body === "recheck" ? "failure" : "success");
    expect(signaturesWritten(f).length).toBe(body === "recheck" ? 0 : 1);
  });
}

for (const merged of [false, true]) {
  test(`closed PR merged=${merged} is never signed, locked, or commented on`, async () => {
    const f = fixture({ pr: { state: "closed", merged }, comments: [signature()] });
    expect((await f.run()).state).toBe("skipped");
    expect(writes(f).length).toBe(0);
    const closedEvent = fixture({ event: { action: "closed" } });
    expect((await closedEvent.run()).state).toBe("skipped");
    expect(closedEvent.calls.length).toBe(0);
  });
}
for (const event of [
  { action: "created", issue: { number: 42 }, comment: { body: SIGN_TEXT } },
  { action: "edited", issue: { number: 42, pull_request: {} }, comment: { body: SIGN_TEXT } },
  { action: "created", issue: { number: 42, pull_request: {} }, comment: { body: `> ${SIGN_TEXT}` } },
  { action: "created", issue: { number: 42, pull_request: {} }, comment: { body: `${SIGN_TEXT}\nI refuse.` } },
]) {
  test(`irrelevant issue/comment event has no effects: ${JSON.stringify(event)}`, async () => {
    const f = fixture({ event });
    expect((await f.run({ eventName: "issue_comment" })).state).toBe("skipped");
    expect(f.calls.length).toBe(0);
  });
}

test("a missing main ledger fails closed without creating storage", async () => {
  const f = fixture({ storageError: 404 });
  expect((await failure(f.run())).message).toMatch(/signatures\/cla.json on main/);
  expect(signaturesWritten(f).length).toBe(0);
  expect(statusStates(f)).toEqual(["pending", "error"]);
});
test("a seeded but empty storage accepts its first exact signature", async () => {
  const f = fixture({ comments: [signature()], document: { signedContributors: [] } });
  expect((await f.run()).state).toBe("success");
  expect(signaturesWritten(f).length).toBe(1);
});
for (const status of [401, 403, 429, 500]) {
  test(`HTTP ${status} is not mistaken for empty storage`, async () => {
    const f = fixture({ storageError: status });
    const error = await failure(f.run());
    expect(error).toBeInstanceOf(GitHubApiError);
    expect(error.status).toBe(status);
    expect(signaturesWritten(f).length).toBe(0);
    expect(statusStates(f)).toEqual(["pending", "error"]);
  });
}
test("malformed signature storage fails closed", async () => {
  const f = fixture({ document: { signedContributors: [{ id: "2", name: "alice" }] } });
  expect((await failure(f.run())).message).toMatch(/Invalid CLA storage/);
  expect(signaturesWritten(f).length).toBe(0);
  expect(() => parseStorage({ type: "dir" })).toThrow(/not a base64 GitHub file/);
});
test("storage conflicts cannot turn an unrecorded signature green", async () => {
  const f = fixture({ comments: [signature()], writeConflict: true });
  expect((await failure(f.run())).status).toBe(409);
  expect(statusStates(f)).toEqual(["pending", "error"]);
});
test("an unconfirmed bot write is not proof of a signature", async () => {
  const f = fixture({ comments: [signature()], unconfirmedWrite: true });
  expect((await failure(f.run())).message).toMatch(/commit confirmation/);
  expect(statusStates(f)).toEqual(["pending", "error"]);
});
test("branch protection blocking the bot does not create a success or a fallback write", async () => {
  const f = fixture({ comments: [signature()], writeError: 403 });
  expect((await failure(f.run())).status).toBe(403);
  expect(statusStates(f)).toEqual(["pending", "error"]);
  expect(f.calls.filter(c => c.method === "PUT").map(c => c.body.branch)).toEqual(["main"]);
});
test("signatures for a different repository cannot approve this PR", async () => {
  const f = fixture({ document: { signedContributors: [{ name: alice.login, id: alice.databaseId, repoId: 777 }] } });
  expect((await failure(f.run())).message).toMatch(/repository/);
  expect(statusStates(f)).toEqual(["pending", "error"]);
});
test("a head change during collection fails closed", async () => {
  const f = fixture({ graphHead: "d".repeat(40) });
  expect((await failure(f.run())).message).toMatch(/changed while reading commits/);
  expect(statusStates(f)).toEqual(["pending", "error"]);
});
test("a head change before persistence does not record a signature", async () => {
  const f = fixture({ comments: [signature()], changedPr: { head: { sha: "d".repeat(40) } } });
  expect((await failure(f.run())).message).toMatch(/changed during/);
  expect(signaturesWritten(f).length).toBe(0);
});
test("incomplete and repeating commit pagination fail closed", async () => {
  const commits = Array.from({ length: 101 }, (_, i) => commit([alice], i + 1));
  expect((await failure(fixture({ commits, truncateCommits: true }).run())).message).toMatch(/every pull request commit/);
  expect((await failure(fixture({ commits, repeatCursor: true }).run())).message).toMatch(/did not advance/);
});
test("the existing bot prompt on a late comments page is updated, not duplicated", async () => {
  const comments = [...Array.from({ length: 100 }, (_, i) => signature(alice, `discussion ${i}`, i + 1)),
    signature(bot, "<!-- heyarca-cla:v1 -->\nold prompt", 101)];
  const f = fixture({ comments });
  expect((await f.run()).state).toBe("failure");
  expect(writes(f).filter((call) => call.method === "POST" && call.path.endsWith("/comments")).length).toBe(0);
  expect(writes(f).some((call) => call.method === "PATCH" && call.path.endsWith("/comments/101"))).toBe(true);
});
test("a human cannot impersonate the CLA bot prompt", async () => {
  const f = fixture({ comments: [signature(alice, "<!-- heyarca-cla:v1 -->\nspoof", 101)] });
  await f.run();
  expect(writes(f).some((call) => call.method === "PATCH")).toBe(false);
});
test("dry run reads metadata but never changes GitHub state", async () => {
  const f = fixture({ comments: [signature()] });
  expect((await f.run({ dryRun: true })).state).toBe("success");
  expect(writes(f).length).toBe(0);
});
test("unexpected repository/event inputs are rejected", async () => {
  const f = fixture();
  expect((await failure(f.run({ repository: "other/repo" }))).message).toMatch(/Unexpected GitHub repository/);
  expect((await failure(f.run({ event: { ...f.event, pull_request: { number: "42; echo unsafe" } } }))).message).toMatch(/Invalid pull request number/);
  expect(f.calls.length).toBe(0);
});
test("initializer only creates a new local seed and refuses to overwrite signatures", async () => {
  const dir = await mkdtemp(join(tmpdir(), "gaze-cla-test-"));
  try {
    const path = join(dir, "signatures/cla.json");
    await initializeStorage(path);
    expect(JSON.parse(await readFile(path, "utf8"))).toEqual({ signedContributors: [] });
    expect((await failure(initializeStorage(path))).code).toBe("EEXIST");
    expect(JSON.parse(await readFile(path, "utf8"))).toEqual({ signedContributors: [] });
  } finally { await rm(dir, { recursive: true, force: true }); }
});
test("transport rejects partial GraphQL errors and numeric REST API errors", async () => {
  const graph = createGitHubClient("token", async () => response({ data: { partial: true }, errors: [{ message: "rate limit" }] }));
  expect((await failure(graph.graphql("query {}", {}))).message).toMatch(/GraphQL returned errors/);
  const rest = createGitHubClient("token", async () => response({}, 404));
  expect((await failure(rest.request("GET", `/repos/${REPO}`))).status).toBe(404);
});
test("transport never sends the token to another host or list path", async () => {
  let requests = 0;
  const api = createGitHubClient("token", async () => { requests++; return response([], 200,
    { link: '<https://evil.invalid/comments?page=2>; rel="next"' }); });
  expect((await failure(api.request("GET", "https://evil.invalid/"))).message).toMatch(/outside api.github.com/);
  expect(requests).toBe(0);
  expect((await failure(api.list(`/repos/${REPO}/issues/42/comments`))).message).toMatch(/outside this list/);
  expect(requests).toBe(1);
});

test("the workflow runs only trusted default-branch code with minimal permissions", async () => {
  const text = await readFile(new URL("../workflows/cla.yml", import.meta.url), "utf8");
  const workflow = Bun.YAML.parse(text);
  expect(Object.keys(workflow.on).sort()).toEqual(["issue_comment", "pull_request_target", "workflow_dispatch"]);
  expect(workflow.on.workflow_dispatch.inputs.pr_number.required).toBe(true);
  expect(workflow.on.workflow_dispatch.inputs.pr_number.type).toBe("string");
  expect(workflow.on.pull_request_target).toEqual({ types: ["opened", "reopened", "synchronize", "ready_for_review", "edited"] });
  expect(workflow.permissions).toEqual({});
  const { resolve, cla } = workflow.jobs;
  expect(Object.keys(workflow.jobs).sort()).toEqual(["cla", "resolve"]);
  expect(resolve.permissions).toEqual({ contents: "read", "pull-requests": "read" });
  expect(cla.permissions).toEqual({ contents: "write", "pull-requests": "write", statuses: "write" });
  expect(resolve.if).toContain(`startsWith(github.event.comment.body, '${SIGN_TEXT}')`);
  expect(resolve.if).toContain("github.event_name == 'workflow_dispatch'");
  expect(resolve.if).toContain("github.ref == 'refs/heads/main'");
  expect(cla.concurrency.group).toBe("cla-${{ github.repository }}-${{ needs.resolve.outputs.sha }}");
  expect(cla.steps.at(-1).env.CLA_EXPECTED_HEAD).toBe("${{ needs.resolve.outputs.sha }}");
  const steps = [...resolve.steps, ...cla.steps];
  for (const step of steps.filter((step) => step.uses)) {
    expect(step.uses).toMatch(/^actions\/checkout@[a-f0-9]{40}$/);
    expect(step.with).toEqual({ repository: "${{ github.repository }}",
      ref: "refs/heads/${{ github.event.repository.default_branch }}",
      "persist-credentials": false, "sparse-checkout": ".github/scripts/cla" });
  }
  expect(steps.filter((step) => step.run).map((step) => step.run)).toEqual([
    "node .github/scripts/cla/check.mjs --resolve-head", "node .github/scripts/cla/check.mjs",
  ]);
  expect(text).not.toMatch(/pull_request\.head|pull_request\.merge_commit_sha|secrets\./);
});
test("CLA.md asks for the same signing sentence that the check accepts", async () => {
  const document = await readFile(new URL("../../CLA.md", import.meta.url), "utf8");
  expect(document).toContain(`\n> ${SIGN_TEXT}\n`);
});

test("simultaneous signatures merge after a compare-and-swap conflict", async () => {
  const f = fixture({ comments: [signature()], conflictOnce: true,
    concurrentDocument: { signedContributors: [{ id: bob.databaseId, name: bob.login }] } });
  expect((await f.run()).state).toBe("success");
  const puts = f.calls.filter((call) => call.method === "PUT");
  expect(puts.length).toBe(2);
  expect(puts[1].body.sha).toBe(NEXT);
  expect(puts[1].body.message).toBe("@alice has signed the CLA in heyarca/arca#42");
  for (const call of f.calls.filter((call) => call.path === ledger && call.method === "GET")) {
    expect(new URL(call.url).searchParams.get("ref")).toBe("main");
  }
  const saved = JSON.parse(Buffer.from(puts[1].body.content, "base64").toString("utf8"));
  expect(saved.signedContributors.map((user) => user.id)).toEqual([bob.databaseId, alice.databaseId]);
});
test("persistent conflicts are bounded to three writes", async () => {
  const f = fixture({ comments: [signature()], writeConflict: true });
  expect((await failure(f.run())).status).toBe(409);
  expect(f.calls.filter((call) => call.method === "PUT").length).toBe(3);
});
test("same-head PRs cannot overwrite the shared status with a false success", async () => {
  const openPrs = [{ number: 42, head: { sha: SHA } }, ...Array.from({ length: 100 }, (_, i) =>
    ({ number: i + 100, head: { sha: i.toString(16).padStart(40, "0") } })), { number: 43, head: { sha: SHA } }];
  const f = fixture({ openPrs, comments: [signature()] });
  expect((await failure(f.run())).message).toMatch(/Multiple open pull requests share/);
  expect(statusStates(f)).toEqual(["pending", "error"]);
  expect(signaturesWritten(f).length).toBe(0);
  expect(f.calls.filter((call) => call.path.endsWith("/pulls")).length).toBe(2);
});
test("retargeting a PR rechecks its contributors", async () => {
  const f = fixture({ event: { action: "edited" } });
  expect((await f.run()).state).toBe("failure");
});

test("read-only scheduling preflight only reads and validates the current PR head", async () => {
  const f = fixture();
  const target = await loadPullRequest({ api: f.api, eventName: "pull_request_target", event: f.event, repository: REPO });
  expect(target.pr.head.sha).toBe(SHA);
  expect(f.calls.length).toBe(1);
  expect(writes(f).length).toBe(0);
});
test("the privileged run never writes for a different head than its serialized job", async () => {
  const f = fixture({ comments: [signature()] });
  expect((await failure(f.run({ expectedHead: "e".repeat(40) }))).message).toMatch(/changed after scheduling/);
  expect(writes(f).length).toBe(0);
});

test("a stale signature prompt is cleared after the contributors change", async () => {
  const f = fixture({ document: aliceSigned,
    comments: [signature(bot, "<!-- heyarca-cla:v1 -->\nAwaiting a signature from: @bob.", 77)] });
  expect((await f.run()).state).toBe("success");
  const patch = writes(f).find((call) => call.method === "PATCH");
  expect(patch.path.endsWith("/comments/77")).toBe(true);
  expect(patch.body.body).not.toMatch(/Awaiting/);
  expect(signaturesWritten(f).length).toBe(0);
});

test("real GitHub numeric-repository pagination Links retain late signatures", async () => {
  const f = fixture({ canonicalLinks: true,
    comments: [...Array.from({ length: 130 }, (_, i) => signature(alice, `discussion ${i}`, i + 1)), signature(alice, SIGN_TEXT, 131)],
  });
  expect((await f.run()).state).toBe("success");
  expect(signaturesWritten(f)[0].comment_id).toBe(131);
  expect(f.calls.some((call) => call.path === "/repositories/101/issues/42/comments")).toBe(true);
});
test("numeric pagination aliases cannot change repository identity", async () => {
  const api = createGitHubClient("token", async () => response([], 200,
    { link: '<https://api.github.com/repositories/999/issues/42/comments?per_page=100&page=2>; rel="next"' }));
  expect((await failure(api.list(`/repos/${REPO}/issues/42/comments`, 101))).message).toMatch(/outside this list/);
});
test("pagination cannot drop a list filter", async () => {
  const api = createGitHubClient("token", async () => response([], 200,
    { link: '<https://api.github.com/repositories/101/pulls?per_page=100&page=2>; rel="next"' }));
  expect((await failure(api.list(`/repos/${REPO}/pulls?state=open`, 101))).message).toMatch(/changed a list filter/);
});
test("repository IDs are checked against current GitHub PR metadata", async () => {
  const f = fixture();
  expect((await failure(f.run({ event: { ...f.event, repository: { full_name: REPO, id: 999 } } }))).message).toMatch(/Unexpected GitHub pull request/);
  expect(writes(f).length).toBe(0);
});

test("rechecks use the trusted main ledger and never write an existing signature twice", async () => {
  const f = fixture({ comments: [signature()] });
  const event = { ...f.event, inputs: { pr_number: "42" } };
  expect((await f.run({ eventName: "workflow_dispatch", event })).state).toBe("success");
  expect((await f.run({ eventName: "issue_comment", event: commentEvent(f, "recheck") })).state).toBe("success");
  expect(f.calls.filter(c => c.method === "PUT")).toHaveLength(1);
  const reads = f.calls.filter(c => c.path === ledger && c.method === "GET");
  expect(reads.length).toBeGreaterThanOrEqual(2);
  expect(reads.every(c => new URL(c.url).search === "?ref=main")).toBe(true);
});
test("manual input must be a positive integer and cannot supply PR metadata", async () => {
  for (const pr_number of ["42xyz", "-42", "4.2", "1e2", "0", "9007199254740992", undefined]) {
    const f = fixture();
    const event = { ...f.event, inputs: { pr_number } };
    expect((await failure(f.run({ eventName: "workflow_dispatch", event }))).message).toMatch(/Invalid pull request number/);
    expect(f.calls).toHaveLength(0);
  }
});
test("a PR targeting another branch still records only on main", async () => {
  const f = fixture({ pr: { base: { ref: "release", sha: BASE, repo: { full_name: REPO, id: 101 } } },
    comments: [signature()], afterWrite: { base: { ref: "release", sha: BASE, repo: { full_name: REPO, id: 101 } } } });
  expect((await f.run()).state).toBe("success");
  expect(f.calls.find(c => c.method === "PUT").body.branch).toBe("main");
});
test("a moved PR head or retargeted base is never approved after a bot write", async () => {
  for (const afterWrite of [
    { head: { sha: "e".repeat(40) } },
    { base: { ref: "release", sha: BASE, repo: { full_name: REPO, id: 101 } } },
    { state: "closed" },
  ]) {
    const f = fixture({ comments: [signature()], afterWrite });
    expect((await failure(f.run())).message).toMatch(/changed during/);
    expect(statusStates(f)).toEqual(["pending", "error"]);
  }
});
test("only a ledger-only main advance is allowed during a check", async () => {
  for (const comparison of [
    { status: "diverged" },
    { files: [] },
    { files: [{ filename: "signatures/cla.json", status: "removed" }] },
    { files: [{ filename: "signatures/cla.json", status: "modified" }, { filename: "CLA.md", status: "modified" }] },
  ]) {
    const f = fixture({ comments: [signature()], comparison });
    expect((await failure(f.run())).message).toMatch(/changed during/);
    expect(statusStates(f)).toEqual(["pending", "error"]);
  }
});
test("a signature removed during the final main advance cannot leave a passing status", async () => {
  const f = fixture({ document: aliceSigned, ledgerAtFinalCheck: { signedContributors: [] } });
  const result = await f.run();
  expect(result.state).toBe("failure");
  expect(result.unsigned).toEqual([{ id: alice.databaseId, name: alice.login }]);
  expect(statusStates(f)).toEqual(["pending", "failure"]);
  expect(promptBodies(f)[0]).toContain("Awaiting a signature from: @alice.");
  expect(signaturesWritten(f)).toHaveLength(0);
});
test("a concurrent signature on another PR counts before the final decision", async () => {
  const f = fixture({ ledgerAtFinalCheck: aliceSigned });
  expect((await f.run()).state).toBe("success");
  expect(statusStates(f)).toEqual(["pending", "success"]);
  expect(promptBodies(f)).toEqual([]);
  expect(signaturesWritten(f)).toHaveLength(0);
});
test("an invalid replacement ledger fails closed after a successful signing write", async () => {
  const f = fixture({ comments: [signature()], ledgerAtFinalCheck: { signedContributors: [{ id: "2", name: "alice" }] } });
  expect((await failure(f.run())).message).toMatch(/Invalid CLA storage/);
  expect(statusStates(f)).toEqual(["pending", "error"]);
});
test("a removal while updating the bot comment cannot publish a stale success", async () => {
  const f = fixture({ document: aliceSigned, ledgerAfterComment: { signedContributors: [] },
    comments: [signature(bot, "<!-- heyarca-cla:v1 -->\nAwaiting a signature from: @alice.", 77)] });
  expect((await failure(f.run())).message).toMatch(/ledger changed/i);
  expect(statusStates(f)).toEqual(["pending", "error"]);
});
test("same signer racing on two PRs produces no extra commit or duplicate", async () => {
  const f = fixture({ comments: [signature()], conflictOnce: true, concurrentDocument: aliceSigned });
  expect((await f.run()).state).toBe("success");
  expect(f.calls.filter(c => c.method === "PUT")).toHaveLength(1);
});
test("a batch commit names only the newly signed contributors", async () => {
  const f = fixture({ commits: [commit([alice, bob])], comments: [signature(), signature(bob, SIGN_TEXT, 32)] });
  expect((await f.run()).state).toBe("success");
  expect(f.calls.find(c => c.method === "PUT").body.message).toBe("@alice and @bob have signed the CLA in heyarca/arca#42");
  expect(signaturesWritten(f).map(entry => entry.id)).toEqual([2, 3]);
});
test("an unlinked author is distinguished from a missing signature in the status", async () => {
  const f = fixture({ document: aliceSigned, commits: [commit([null])] });
  expect((await f.run()).state).toBe("failure");
  expect(f.calls.filter(c => c.path.includes("/statuses/")).at(-1).body.description).toMatch(/link/i);
});

for (const file of [
  { filename: "signatures/cla.json", status: "modified" },
  { filename: "other.json", previous_filename: "signatures/cla.json", status: "renamed" },
  { filename: "signatures/cla.json", status: "removed" },
]) {
  test(`a PR cannot submit a ${file.status} ledger, even when signed`, async () => {
    const f = fixture({ files: [file], document: aliceSigned });
    const result = await f.run();
    expect(result.state).toBe("failure");
    expect(statusStates(f)).toEqual(["pending", "failure"]);
    expect(promptBodies(f)[0]).toContain("signatures/cla.json");
    expect(writes(f).some(c => c.method === "PUT")).toBe(false);
  });
}

test("a capped file list compares the ledger against the merge base, not today's main", async () => {
  const files = Array.from({ length: 300 }, (_, i) => ({ filename: `docs/${i}.md` }));
  const f = fixture({ document: aliceSigned, files });
  expect((await f.run()).state).toBe("success");
  const check = f.calls.find(c => c.body?.variables?.before);
  expect(check.body.variables.before).toBe("9".repeat(40) + ":signatures/cla.json");
  expect(check.body.variables.after).toBe(SHA + ":signatures/cla.json");
  const modified = fixture({ files, comments: [signature()], ledgerObjects: { after: null } });
  expect((await modified.run()).state).toBe("failure");
  expect(signaturesWritten(modified)).toHaveLength(0);
});
