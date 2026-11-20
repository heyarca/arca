import { test } from "node:test";
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { approvedArtifactEvents } from "../src/engine.ts";

function repository(t: { after: (cleanup: () => void) => void }) {
  const home = mkdtempSync(join(tmpdir(), "arca-artifacts-"));
  t.after(() => rmSync(home, { recursive: true, force: true }));
  const repo = join(home, "repo");
  mkdirSync(repo);
  const env = { NODE_ENV: "test", PATH: process.env.PATH, HOME: home, GIT_CONFIG_NOSYSTEM: "1" } as const;
  const run = (args: string[], input?: string) => execFileSync("git", ["-C", repo, ...args], { env, input }).toString().trim();
  const git = (...args: string[]) => run(args);
  let previous: string | undefined;
  const commit = (message: string) => {
    git("add", "--all");
    const identity = "Synthetic Fixture <fixture@example.invalid> 0 +0000";
    const object = [`tree ${git("write-tree")}`, ...(previous ? [`parent ${previous}`] : []), `author ${identity}`, `committer ${identity}`, "", message, ""].join("\n");
    const commitId = run(["hash-object", "-t", "commit", "-w", "--stdin"], object);
    git("update-ref", "HEAD", commitId);
    previous = commitId;
    return commitId;
  };
  git("init", "-q");
  return { repo, commit, write: (rel: string, text: string | Buffer) => writeFileSync(join(repo, rel), text) };
}

test("exports only selected new regular UTF-8 blobs from the approved commit", (t) => {
  const r = repository(t);
  r.write("unchanged.md", "unchanged");
  r.write("deleted.md", "deleted");
  const fromCommit = r.commit("base");
  mkdirSync(join(r.repo, "notes"));
  r.write("notes/[draft] 한글.md", "approved text\n");
  r.write("unreviewed.md", "not in the approved path list");
  r.write("binary", Buffer.from([0, 255]));
  r.write("invalid.txt", Buffer.from([255, 1]));
  writeFileSync(join(r.repo, "..", "outside.md"), "synthetic outside contents");
  symlinkSync("../outside.md", join(r.repo, "link.md"));
  rmSync(join(r.repo, "deleted.md"));
  const commit = r.commit("reviewed");
  r.write("notes/[draft] 한글.md", "later commit\n");
  r.commit("later HEAD");
  r.write("notes/[draft] 한글.md", "post-commit local edit\n");

  const approval = { repo: r.repo, fromCommit, commit, projectId: "research", workerId: "fixture", paths: ["notes/[draft] 한글.md", "notes", "unchanged.md", "deleted.md", "binary", "invalid.txt", "link.md"] };
  const events = approvedArtifactEvents(approval);
  assert.deepEqual(events, [{ kind: "artifact", actor: "worker:fixture", projectId: "research", payload: { workerId: "fixture", commit, path: "notes/[draft] 한글.md", content: "approved text\n" } }]);
  assert.throws(() => approvedArtifactEvents({ ...approval, paths: ["../outside.md"] }), /repository-relative/);
  assert.throws(() => approvedArtifactEvents({ ...approval, commit: "HEAD" }), /exact commit/);
});

test("bounds bytes read and the full serialized event, including JSON escaping", (t) => {
  const r = repository(t);
  r.write("base.md", "base");
  const fromCommit = r.commit("base");
  r.write("large.txt", "x".repeat(40_001));
  r.write("escapes.txt", "\n".repeat(35_000));
  r.write("limit.txt", "a".repeat(40_000));
  const commit = r.commit("reviewed");
  const events = approvedArtifactEvents({ repo: r.repo, fromCommit, commit, projectId: "research", workerId: "fixture", paths: ["large.txt", "escapes.txt", "limit.txt"] });
  assert.deepEqual(events.map((e) => e.payload.path), ["limit.txt"]);
  assert.equal(String(events[0].payload.content).length, 40_000);
  assert.ok(Buffer.byteLength(JSON.stringify(events[0])) <= 64_000);
});
