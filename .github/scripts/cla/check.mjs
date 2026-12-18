// SPDX-License-Identifier: AGPL-3.0-only
// Adapted for Arca on 2026-12-17. See .github/scripts/cla/NOTICE.md.
import { appendFile, readFile } from "node:fs/promises";
import { pathToFileURL } from "node:url";
import { createGitHubClient } from "./github.mjs";

export const SIGN_TEXT = "I have read the CLA Document and I hereby sign the CLA";
export const STATUS_CONTEXT = "CLA";
export const STORAGE_BRANCH = "main";
export const STORAGE_PATH = "signatures/cla.json";
const ACTIONS_BOT_ID = 41898282;
// GitActor.user can report a GitHub App as a User. Only exempt known IDs,
// never a display name, login pattern, maintainer, or organization member.
const AUTOMATION_IDS = new Set([ACTIONS_BOT_ID, 49699333 /* Dependabot */, 19864447 /* web-flow */]);
const MARKER = "<!-- heyarca-cla:v1 -->";
const USER_FIELDS = "login databaseId __typename";
export const COMMITS_QUERY = `query($owner:String!, $name:String!, $number:Int!, $cursor:String) {
  repository(owner:$owner, name:$name) {
    pullRequest(number:$number) {
      headRefOid
      commits(first:100, after:$cursor) {
        totalCount
        nodes { commit { id oid authors(first:100) {
          nodes { user { ${USER_FIELDS} } }
          pageInfo { hasNextPage endCursor }
        } } }
        pageInfo { hasNextPage endCursor }
      }
    }
  }
}`;
const AUTHORS_QUERY = `query($id:ID!, $cursor:String!) {
  node(id:$id) { ... on Commit { authors(first:100, after:$cursor) {
    nodes { user { ${USER_FIELDS} } }
    pageInfo { hasNextPage endCursor }
  } } }
}`;

function validId(id) {
  return Number.isSafeInteger(id) && id > 0;
}
function validLogin(login) {
  return typeof login === "string" && /^[a-z\d](?:[a-z\d-]{0,38}|[a-z\d-]{0,33}\[bot\])$/i.test(login);
}
function nextCursor(connection, visited) {
  if (!connection?.pageInfo || !Array.isArray(connection.nodes)) {
    throw new Error("Incomplete GitHub connection response.");
  }
  if (!connection.pageInfo.hasNextPage) return null;
  const cursor = connection.pageInfo.endCursor;
  if (typeof cursor !== "string" || !cursor || visited.has(cursor)) {
    throw new Error("GitHub cursor pagination did not advance.");
  }
  visited.add(cursor);
  return cursor;
}
function isSignature(body) {
  return typeof body === "string" && body.replace(/[\r\n]+$/, "") === SIGN_TEXT;
}
function eventPullNumber(eventName, event) {
  if (eventName === "workflow_dispatch") {
    const input = event.inputs?.pr_number;
    if (typeof input !== "string" || !/^[1-9]\d*$/.test(input)) throw new Error("Invalid pull request number.");
    return Number(input);
  }
  if (eventName === "pull_request_target" && ["opened", "reopened", "synchronize", "ready_for_review", "edited"].includes(event.action)) {
    return event.pull_request?.number;
  }
  if (eventName === "issue_comment" && event.action === "created" && event.issue?.pull_request &&
      (event.comment?.body === "recheck" || isSignature(event.comment?.body))) {
    return event.issue.number;
  }
  return null;
}

export async function collectContributors(api, repository, number, pr) {
  const [owner, name] = repository.split("/");
  const users = new Map();
  const unknown = new Set();
  function add(user, source) {
    if (!user || !validId(user.databaseId) || !validLogin(user.login)) {
      unknown.add(source);
    } else if (!AUTOMATION_IDS.has(user.databaseId)) {
      users.set(user.databaseId, { id: user.databaseId, name: user.login });
    }
  }
  add(pr.user && { databaseId: pr.user.id, login: pr.user.login, __typename: pr.user.type }, "pull request author");
  let cursor = null;
  let count = 0;
  const visited = new Set();
  do {
    const data = await api.graphql(COMMITS_QUERY, { owner, name, number, cursor });
    const pull = data.repository?.pullRequest;
    if (pull?.headRefOid !== pr.head.sha || pull?.commits?.totalCount !== pr.commits) {
      throw new Error("Pull request changed while reading commits; post recheck.");
    }
    const commits = pull.commits;
    cursor = nextCursor(commits, visited);
    for (const node of commits.nodes) {
      const commit = node.commit;
      if (!commit?.id || !/^[a-f\d]{40}$/.test(commit.oid)) throw new Error("Invalid GitHub commit response.");
      count++;
      let authors = commit.authors;
      const authorCursors = new Set();
      let authorCursor;
      do {
        authorCursor = nextCursor(authors, authorCursors);
        if (!authors.nodes.length) unknown.add(`commit ${commit.oid}`);
        for (const author of authors.nodes) add(author.user, `commit ${commit.oid}`);
        if (authorCursor) {
          const page = await api.graphql(AUTHORS_QUERY, { id: commit.id, cursor: authorCursor });
          authors = page.node?.authors;
        }
      } while (authorCursor);
    }
  } while (cursor);
  if (count !== pr.commits) throw new Error("GitHub did not return every pull request commit.");
  return { users: [...users.values()], unknown: [...unknown] };
}

function findPrompt(comments) {
  return comments.find((comment) => comment.user?.type === "Bot" &&
    comment.user.id === ACTIONS_BOT_ID && comment.body?.startsWith(MARKER));
}

export function parseStorage(file) {
  if (file.type !== "file" || file.encoding !== "base64" || !/^[a-f\d]{40}$/.test(file.sha)) {
    throw new Error("CLA storage is not a base64 GitHub file.");
  }
  const document = JSON.parse(Buffer.from(file.content, "base64").toString("utf8"));
  if (!Array.isArray(document.signedContributors) || document.signedContributors.some((entry) =>
    !validId(entry.id) || !validLogin(entry.name))) {
    throw new Error("Invalid CLA storage schema; do not overwrite existing signatures.");
  }
  return { document, sha: file.sha };
}

async function readLedger(api, storagePath, repoId) {
  try {
    const { data } = await api.request("GET", `${storagePath}?ref=${STORAGE_BRANCH}`);
    const storage = parseStorage(data);
    if (storage.document.signedContributors.some(entry => entry.repoId !== undefined && entry.repoId !== repoId)) {
      throw new Error("CLA signature belongs to a different repository.");
    }
    return storage;
  } catch (error) {
    if (error.status === 404) {
      throw new Error(`Missing ${STORAGE_PATH} on ${STORAGE_BRANCH}; restore the ledger before rechecking.`);
    }
    throw error;
  }
}

function signatureMessage(additions, repository, number) {
  const names = new Intl.ListFormat("en").format(additions.map(({ name }) => `@${name}`));
  return `${names} ${additions.length === 1 ? "has" : "have"} signed the CLA in ${repository}#${number}`;
}

async function saveSignatures(api, storagePath, initial, newSigned, repository, number) {
  let storage = initial;
  for (let attempt = 0; attempt < 3; attempt++) {
    const ids = new Set(storage.document.signedContributors.map((entry) => entry.id));
    const additions = newSigned.filter((entry) => !ids.has(entry.id));
    if (!additions.length) return;
    const document = { ...storage.document, signedContributors: [...storage.document.signedContributors, ...additions] };
    try {
      // GitHub attributes the commit to the workflow token's bot. Never
      // set author or committer from the PR or from a signature comment.
      const { data } = await api.request("PUT", storagePath, {
        branch: STORAGE_BRANCH, sha: storage.sha,
        message: signatureMessage(additions, repository, number),
        content: Buffer.from(JSON.stringify(document, null, 2) + "\n").toString("base64"),
      });
      if (!/^[a-f\d]{40}$/.test(data?.commit?.sha)) throw new Error("Missing CLA commit confirmation.");
      return;
    } catch (error) {
      // A bounded compare-and-swap retry merges other PRs' new signatures.
      // Other API errors are not missing/empty storage and must fail closed.
      if (error.status !== 409 || attempt === 2) throw error;
      storage = await readLedger(api, storagePath, newSigned[0].repoId);
    }
  }
}

export async function loadPullRequest({ api, eventName, event, repository }) {
  if (!/^[a-z\d-]+\/[a-z\d_.-]+$/i.test(repository) || event.repository?.full_name !== repository ||
      !validId(event.repository.id)) throw new Error("Unexpected GitHub repository input.");
  const number = eventPullNumber(eventName, event);
  if (number === null) return null;
  if (!validId(number)) throw new Error("Invalid pull request number.");
  const prefix = `/repos/${repository}`;
  const pullPath = `${prefix}/pulls/${number}`;
  const { data: pr } = await api.request("GET", pullPath);
  if (pr.number !== number || pr.base?.repo?.full_name !== repository || pr.base.repo.id !== event.repository.id ||
      !pr.base.ref || !/^[a-f\d]{40}$/.test(pr.base.sha) || !/^[a-f\d]{40}$/.test(pr.head?.sha)) {
    throw new Error("Unexpected GitHub pull request response.");
  }
  // Closed/merged PRs are never signed, commented on, or locked.
  if (pr.state !== "open") return null;
  return { pr, number, prefix, pullPath };
}

// Recording a signature advances main, even for the PR being checked.
// A concurrent signature on another PR can advance it again. No other
// base change may reuse an earlier decision about the PR's contributors.
async function ledgerOnlyAdvance(api, prefix, base, current) {
  if (base.ref !== STORAGE_BRANCH || !/^[a-f\d]{40}$/.test(current.sha)) return false;
  const { data } = await api.request("GET", `${prefix}/compare/${base.sha}...${current.sha}`);
  return data.status === "ahead" && data.merge_base_commit?.sha === base.sha &&
    data.files?.length === 1 && data.files[0].filename === STORAGE_PATH && data.files[0].status === "modified";
}

async function editsLedger(api, repository, pr) {
  const { data } = await api.request("GET", `/repos/${repository}/compare/${pr.base.sha}...${pr.head.sha}?per_page=1`);
  if (!Array.isArray(data.files)) throw new Error("Missing PR comparison.");
  if (data.files.some(file => file.filename === STORAGE_PATH || file.previous_filename === STORAGE_PATH)) return true;
  // GitHub caps the comparison at 300 files. Compare the ledger directly
  // at the merge base and head when the file list might be incomplete.
  if (data.files.length < 300) return false;
  const base = data.merge_base_commit?.sha;
  if (!/^[a-f\d]{40}$/.test(base)) throw new Error("Missing PR merge base.");
  const [owner, name] = repository.split("/");
  const { repository: files } = await api.graphql(`query($owner:String!, $name:String!, $before:String!, $after:String!) {
    repository(owner:$owner, name:$name) {
      before:object(expression:$before) { oid __typename }
      after:object(expression:$after) { oid __typename }
    }
  }`, { owner, name, before: `${base}:${STORAGE_PATH}`, after: `${pr.head.sha}:${STORAGE_PATH}` });
  if (!files || files.before === undefined || files.after === undefined) throw new Error("Missing ledger comparison.");
  return files.before?.oid !== files.after?.oid || files.before?.__typename !== files.after?.__typename;
}

function verdict(contributors, signatures, ledgerEdit) {
  const ids = new Set(signatures.map(({ id }) => id));
  const unsigned = contributors.users.filter(({ id }) => !ids.has(id));
  const unknown = contributors.unknown;
  const reasons = [];
  if (ledgerEdit) reasons.push("Remove manual changes to the CLA ledger");
  if (unsigned.length) reasons.push(`Awaiting CLA: ${unsigned.map(({ name }) => `@${name}`).join(", ")}`);
  if (unknown.length) reasons.push("Link unrecognized commit authors to GitHub");
  return {
    unsigned, unknown,
    state: reasons.length ? "failure" : "success",
    description: reasons.length ? reasons.join(". ").slice(0, 140) : "All human contributors have signed the CLA.",
  };
}

export async function runCla({ api, eventName, event, repository, dryRun = false, expectedHead }) {
  const target = await loadPullRequest({ api, eventName, event, repository });
  if (!target) return { state: "skipped" };
  const { pr, number, prefix, pullPath } = target;
  if (expectedHead !== undefined && expectedHead !== pr.head.sha) {
    throw new Error("Pull request head changed after scheduling; post recheck.");
  }
  async function status(state, description) {
    if (!dryRun) await api.request("POST", `${prefix}/statuses/${pr.head.sha}`, {
      state, context: STATUS_CONTEXT, description,
      target_url: `https://github.com/${repository}/blob/main/CLA.md`,
    });
  }
  async function assertUnchanged() {
    const { data: current } = await api.request("GET", pullPath);
    if (current.state !== "open" || current.head?.sha !== pr.head.sha ||
        current.base?.repo?.id !== pr.base.repo.id || current.base?.ref !== pr.base.ref ||
        (current.base.sha !== pr.base.sha && !(await ledgerOnlyAdvance(api, prefix, pr.base, current.base)))) {
      throw new Error("Pull request changed during the CLA check; post recheck.");
    }
    // Statuses belong to commits, not PRs. Another PR with the same head but a
    // different author or base must not inherit this PR's successful status.
    // The commits/{sha}/pulls endpoint omits some open PRs for default-branch
    // commits; use the full open-PR list instead.
    const open = await api.list(`${prefix}/pulls?state=open`, event.repository.id);
    if (open.some((pull) => !validId(pull.number) || !/^[a-f\d]{40}$/.test(pull.head?.sha)) ||
        !open.some((pull) => pull.number === number && pull.head.sha === pr.head.sha)) {
      throw new Error("Incomplete open pull request metadata; post recheck.");
    }
    if (open.some((pull) => pull.number !== number && pull.head.sha === pr.head.sha)) {
      throw new Error("Multiple open pull requests share this head commit. Use distinct head commits, then post recheck; see docs/cla-setup.md.");
    }
  }
  await status("pending", "Checking contributor signatures.");
  try {
    const [contributors, comments, ledgerEdit] = await Promise.all([
      collectContributors(api, repository, number, pr),
      api.list(`${prefix}/issues/${number}/comments`, event.repository.id),
      editsLedger(api, repository, pr),
    ]);
    const newSigned = [];
    const storagePath = `${prefix}/contents/${STORAGE_PATH}`;
    if (contributors.users.length) {
      const storage = await readLedger(api, storagePath, event.repository.id);
      const signed = new Set(storage.document.signedContributors.map((entry) => entry.id));
      const unsigned = new Map(contributors.users.filter((user) => !signed.has(user.id)).map((user) => [user.id, user]));
      for (const comment of comments) {
        const user = unsigned.get(comment.user?.id);
        // Match the signing sentence without counting line endings GitHub may append.
        if (user && comment.user.type === "User" && isSignature(comment.body) && validId(comment.id) &&
            typeof comment.created_at === "string" && Number.isFinite(Date.parse(comment.created_at))) {
          newSigned.push({ ...user, comment_id: comment.id, created_at: comment.created_at,
            repoId: event.repository.id, pullRequestNo: number, body: comment.body,
            commentUrl: `https://github.com/${repository}/pull/${number}#issuecomment-${comment.id}` });
          unsigned.delete(user.id);
        }
      }
      await assertUnchanged();
      if (newSigned.length && !dryRun && !ledgerEdit) {
        await saveSignatures(api, storagePath, storage, newSigned, repository, number);
      }
    }
    await assertUnchanged();
    // The compare endpoint tells us which file changed, not which signatures
    // survived. Always decide from main, including for PRs targeting other refs.
    const latest = contributors.users.length ? await readLedger(api, storagePath, event.repository.id) : null;
    const recorded = latest?.document.signedContributors ?? [];
    const result = verdict(contributors, dryRun && !ledgerEdit ? [...recorded, ...newSigned] : recorded, ledgerEdit);
    const { unsigned } = result;
    const passed = result.state === "success";
    const prompt = findPrompt(comments);
    const body = ledgerEdit
      ? `${MARKER}\nRemove changes to \`${STORAGE_PATH}\` from this pull request. GitHub Actions records signatures on main. Push the correction to recheck.`
      : passed
      ? `${MARKER}\nAll identified human contributors have signed the CLA.`
      : `${MARKER}\nEvery human contributor to this repository signs the [CLA](https://github.com/${repository}/blob/main/CLA.md) once, including the repository owner.\n\n` +
        (unsigned.length ? `Awaiting a signature from: ${unsigned.map((user) => `@${user.name}`).join(", ")}.\n\nEach person posts this exact text from their own account as the entire comment (no quotes or extra text):\n\n${SIGN_TEXT}\n\n` : "") +
        (contributors.unknown.length ? "Some commit authors are not linked to a GitHub account. Link their commit email to the correct GitHub account, then post `recheck`. A signed committer is not a substitute for an unidentified author.\n\n" : "") +
        `GitHub Actions records [signatures](https://github.com/${repository}/blob/main/${STORAGE_PATH}) on main. They may become public and apply to later pull requests here. Post \`recheck\` to run this check again.`;
    if (!dryRun && (!passed || prompt) && prompt?.body !== body) {
      if (prompt) await api.request("PATCH", `${prefix}/issues/comments/${prompt.id}`, { body });
      else await api.request("POST", `${prefix}/issues/${number}/comments`, { body });
      await assertUnchanged();
      if (latest && (await readLedger(api, storagePath, event.repository.id)).sha !== latest.sha) {
        throw new Error("CLA ledger changed while updating the PR comment; post recheck.");
      }
    }
    await status(result.state, result.description);
    return { ...result, newSigned: ledgerEdit ? [] : newSigned };
  } catch (error) {
    await status("error", "CLA check could not complete; see workflow logs and docs/cla-setup.md.");
    throw error;
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    const args = process.argv.slice(2);
    if (args.length > 1 || args.some((arg) => !["--dry-run", "--resolve-head"].includes(arg))) {
      throw new Error("Only --dry-run or --resolve-head is supported.");
    }
    const event = JSON.parse(await readFile(process.env.GITHUB_EVENT_PATH, "utf8"));
    const inputs = { api: createGitHubClient(process.env.GITHUB_TOKEN),
      eventName: process.env.GITHUB_EVENT_NAME, event, repository: process.env.GITHUB_REPOSITORY };
    if (args.includes("--resolve-head")) {
      // The read-only preflight exposes only a validated hex SHA, not PR text.
      const target = await loadPullRequest(inputs);
      await appendFile(process.env.GITHUB_OUTPUT, `sha=${target?.pr.head.sha ?? ""}\n`);
    } else {
      const result = await runCla({ ...inputs, dryRun: args.includes("--dry-run"), expectedHead: process.env.CLA_EXPECTED_HEAD });
      const summary = result.description ?? "No open pull request to check.";
      console.log(`CLA: ${result.state}. ${summary}`);
      if (process.env.GITHUB_STEP_SUMMARY) {
        await appendFile(process.env.GITHUB_STEP_SUMMARY, `### CLA: ${result.state}\n\n${summary}\n`);
      }
      // A signing comment updates the commit status, not the original
      // workflow job. Only execution errors should fail the Actions job.
      if (result.state === "failure" && (args.includes("--dry-run") || !process.env.GITHUB_ACTIONS)) process.exitCode = 1;
    }
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
