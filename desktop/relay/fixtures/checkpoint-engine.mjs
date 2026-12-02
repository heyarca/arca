#!/usr/bin/env node
// Isolated loopback engine for the checkpoint HTTP integration test. All paths and
// checkpoints belong to the temporary Git worktree created by that test.
import { createHmac } from "node:crypto";
import { readFileSync } from "node:fs";
import { createServer } from "node:http";
import { execFileSync } from "node:child_process";
import { join } from "node:path";
import { WebSocketServer } from "ws";

const boot = JSON.parse(readFileSync(0, "utf8"));
const fixture = () => JSON.parse(readFileSync(join(boot.t3Home, "../scenario.json"), "utf8"));
const id = "a".repeat(64);
const root = fixture().root;
const refs = n => "refs/t3/test/" + n;
const git = (...args) => execFileSync("git", ["-C", root, ...args], { encoding: "utf8" });
let receipt, undone = false;
const projection = () => {
  const scenario = fixture();
  return {
    thread: { id, projectId: "p", worktreePath: scenario.shared ? null : root, rollbackRequestId: receipt },
    runs: [1, 2].map(n => ({ id: "run" + n, ordinal: n, status: undone ? "rolled_back" : n === 2 && scenario.busy ? "running" : "completed" })),
    checkpointScopes: [{ id: "scope", threadId: id, cwd: scenario.scope ?? root, kind: "root_run" }],
    checkpoints: [0, 1, 2].map(n => ({ id: "cp" + n, threadId: id, scopeId: "scope", runId: n ? "run" + n : null,
      parentCheckpointId: n ? "cp" + (n - 1) : null, ref: refs(n), appRunOrdinal: n || null, ordinalWithinScope: n,
      status: n && undone ? "stale" : "ready", files: [],
      ...(n === 1 && !scenario.legacy ? { turnStartRef: refs("turn1-start") } : {}) })),
  };
};
const server = createServer((req, res) => {
  const url = new URL(req.url, "http://fixture");
  if (url.pathname === "/.well-known/t3/desktop-readiness")
    return res.end(createHmac("sha256", boot.desktopReadinessSecret).update("t3-desktop-readiness:" + url.searchParams.get("challenge")).digest("hex"));
  if (url.pathname === "/oauth/token") return res.end(JSON.stringify({ access_token: "fixture" }));
  if (req.headers.authorization !== "Bearer fixture") { res.writeHead(401); return res.end(); }
  if (url.pathname === "/api/orchestration/shell") return res.end(JSON.stringify({ projects: [{ id: "p", workspaceRoot: fixture().project }] }));
  if (url.pathname !== "/api/orchestration/threads/" + id) { res.writeHead(404); return res.end(); }
  res.end(JSON.stringify({ projection: projection() }));
});
new WebSocketServer({ server, path: "/ws" }).on("connection", ws => ws.on("message", raw => {
  const { _tag, id: requestId, tag, payload: p } = JSON.parse(raw);
  if (_tag !== "Request") return;
  if (p.threadId !== id) throw Error("wrong thread");
  let value;
  if (tag === "orchestration.getTurnDiff" || tag === "orchestration.getFullThreadDiff") {
    if (p.ignoreWhitespace !== false) throw Error("missing whitespace edits");
    const from = tag === "orchestration.getTurnDiff" ? p.fromTurnCount : 0;
    value = { diff: git("diff", refs(from), refs(p.toTurnCount), "--", "."), repositories: [] };
  } else if (tag === "orchestration.dispatchCommand" && p.type === "checkpoint.rollback" && !receipt &&
    p.restoreFiles === true && p.restoreBeforeRunId === "run1" && p.scopeId === "scope" && p.checkpointId === "cp0") {
    receipt = p.commandId;
    setTimeout(() => {
      git("restore", "--source", refs("turn1-start"), "--staged", "--worktree", "--", ".");
      for (let pass = 0; pass < 4; pass++) {
        if (!git("clean", "-fd", "--", ".").trim()) break;
      }
      git("reset", "--quiet", "--", ".");
      undone = true;
    }, 100);
    value = null;
  } else throw Error("unexpected checkpoint command");
  ws.send(JSON.stringify({ _tag: "Exit", requestId, exit: { _tag: "Success", value } }));
}));
server.listen(boot.port, "127.0.0.1");
