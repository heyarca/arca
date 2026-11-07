import { test } from "node:test";
import assert from "node:assert/strict";
import { execSync } from "node:child_process";
import { mkdirSync, mkdtempSync, readFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { EventEmitter } from "node:events";
import { Readable } from "node:stream";
import { DirectEngine } from "../src/engine.ts";

test("creates a worktree, streams steps, returns result", async () => {
  // worktrees live at <repo>/../.arca-max-wt, so give the repo its own parent dir to keep runs isolated
  const repo = join(mkdtempSync(join(tmpdir(), "maxparent-")), "repo"); mkdirSync(repo);
  execSync("git init -q && git commit -q --allow-empty -m init", { cwd: repo });
  const fixture = readFileSync(new URL("./fixtures/stream.jsonl", import.meta.url), "utf8");
  const fakeSpawn = ((cmd: string, args: string[], opts: { cwd: string }) => {
    assert.equal(cmd, "claude"); assert.ok(args.includes("stream-json")); assert.ok(opts.cwd.includes(".arca-max-wt"));
    const p = new EventEmitter() as any; p.stdout = Readable.from([fixture]); p.stderr = Readable.from([]);
    p.stdout.on("end", () => setImmediate(() => p.emit("close", 0)));
    return p;
  }) as any;
  const steps: string[] = [];
  const r = await new DirectEngine(fakeSpawn).start({ id: "t1", repo, prompt: "x", model: "sonnet" }, (s) => steps.push(s.kind));
  assert.equal(r.ok, true); assert.equal(r.branch, "max/t1");
  assert.deepEqual(steps, ["init", "text", "tool", "tool", "result"]);
  assert.ok(execSync("git worktree list", { cwd: repo }).toString().includes(".arca-max-wt/t1"));
});
