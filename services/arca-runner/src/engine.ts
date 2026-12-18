import { execFileSync } from "node:child_process";
import { TextDecoder } from "node:util";
import { validateEvent } from "../../../apps/web/lib/max/events.ts";
import type { MaxEventInput } from "./types.ts";

const OBJECT_ID = /^(?:[0-9a-f]{40}|[0-9a-f]{64})$/;
const INLINE_MAX = 40_000;
const EVENT_MAX = 64_000;
const MAX_FILES = 10;
const UTF8 = new TextDecoder("utf-8", { fatal: true, ignoreBOM: true });

/** This must be supplied by a trusted local review. A Max event or model cannot supply it. */
export type ApprovedArtifactExport = {
  repo: string;
  fromCommit: string;
  commit: string;
  paths: readonly string[];
  projectId: string;
  workerId: string;
};

/** No working-tree reads, launch, or relay calls. The deployed runner has no authorized caller for this helper. */
export function approvedArtifactEvents(approval: ApprovedArtifactExport): MaxEventInput[] {
  const { repo, fromCommit, commit, paths, projectId, workerId } = approval;
  if (!OBJECT_ID.test(fromCommit) || !OBJECT_ID.test(commit) || !/^[A-Za-z0-9_-]{1,64}$/.test(workerId) || !/^[a-z0-9][a-z0-9_-]{0,63}$/.test(projectId)) {
    throw new Error("Artifact export requires exact commit and project identifiers");
  }
  if (paths.length > MAX_FILES) throw new Error(`Review at most ${MAX_FILES} artifact paths per export`);
  const git = (limit: number, ...args: string[]) => execFileSync("git", ["--no-replace-objects", "--literal-pathspecs", "-C", repo, ...args], {
    maxBuffer: limit, env: { ...process.env, GIT_NO_LAZY_FETCH: "1" },
  });
  if (git(1024, "cat-file", "-t", fromCommit).toString().trim() !== "commit" || git(1024, "cat-file", "-t", commit).toString().trim() !== "commit") {
    throw new Error("Artifact export requires commit objects");
  }
  git(1024, "merge-base", "--is-ancestor", fromCommit, commit);
  if (fromCommit === commit) return [];

  const output: MaxEventInput[] = [];
  for (const path of new Set(paths)) {
    if (Buffer.byteLength(path) > 1024 || path.includes("\\") || [...path].some((ch) => ch.charCodeAt(0) < 32 || ch.charCodeAt(0) === 127) || path.split("/").some((part) => !part || part === "." || part === "..")) {
      throw new Error("Artifact paths must be exact, repository-relative paths");
    }
    const treeEntry = (rev: string) => git(4096, "ls-tree", "-z", "--full-tree", rev, "--", path).toString("utf8");
    const entry = treeEntry(commit);
    const tab = entry.indexOf("\t");
    if (tab < 0 || entry.slice(tab + 1) !== `${path}\0` || treeEntry(fromCommit) === entry) continue;
    const [mode, type, object] = entry.slice(0, tab).split(" ");
    if ((mode !== "100644" && mode !== "100755") || type !== "blob" || !OBJECT_ID.test(object)) continue;
    const size = Number(git(1024, "cat-file", "-s", object).toString());
    if (!Number.isSafeInteger(size) || size < 0 || size > INLINE_MAX) continue;
    const blob = git(INLINE_MAX, "cat-file", "blob", object);
    if (blob.includes(0)) continue;
    let content: string;
    try { content = UTF8.decode(blob); } catch { continue; }
    const event: MaxEventInput = { kind: "artifact", actor: `worker:${workerId}`, projectId, payload: { workerId, commit, path, content } };
    if (Buffer.byteLength(JSON.stringify(event)) <= EVENT_MAX && validateEvent(event).ok) output.push(event);
  }
  return output;
}
