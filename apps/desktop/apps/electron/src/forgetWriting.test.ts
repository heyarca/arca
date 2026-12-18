import { createServer, type IncomingMessage, type ServerResponse } from "node:http";
import { mkdirSync, mkdtempSync, readFileSync, readdirSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { tmpdir } from "node:os";
import { describe, expect, it } from "vitest";
import { forgetWriting } from "./forgetWriting";

// A fake loopback daemon: the stand-in for the current owner's private chat proxy
// (which injects the caller secret; this test only cares about the operation order).

type Handler = (request: IncomingMessage, body: string, response: ServerResponse) => void;

function daemon(handler: Handler): Promise<{ url: string; close(): Promise<void>; requests: { path: string; body: string }[] }> {
  const requests: { path: string; body: string }[] = [];
  const server = createServer((request, response) => {
    let body = "";
    request.on("data", (chunk) => { body += chunk; });
    request.on("end", () => {
      requests.push({ path: request.url ?? "", body });
      handler(request, body, response);
    });
  });
  return new Promise((resolve) => {
    server.listen(0, "127.0.0.1", () => {
      const port = (server.address() as { port: number }).port;
      resolve({
        url: `http://127.0.0.1:${port}`,
        requests,
        close: () => new Promise<void>((resolve) => server.close(() => resolve())),
      });
    });
  });
}

/** The mirror of one claim id, laid out the way the notes service hashes it. */
function mirrorDir() {
  const dir = mkdtempSync(join(tmpdir(), "arca-forget-"));
  mkdirSync(join(dir, "Highlights"), { recursive: true, mode: 0o700 });
  const hash = async (claimId: string) => Array.from(new Uint8Array(await crypto.subtle.digest("SHA-256", new TextEncoder().encode(claimId))))
    .map((b) => b.toString(16).padStart(2, "0")).join("");
  const path = async (claimId: string) => join(dir, "Highlights", `${await hash(claimId)}.md`);
  const removed: string[] = [];
  return {
    dir,
    removed,
    names: () => readdirSync(join(dir, "Highlights")),
    seed: async (claimId: string) => writeFileSync(await path(claimId), "A saved thought", { mode: 0o600 }),
    removeMirror: async (claimId: string) => { removed.push(claimId); rmSync(await path(claimId), { force: true }); },
    exists: async (claimId: string) => { try { readFileSync(await path(claimId), "utf8"); return true; } catch { return false; } },
  };
}

describe("the host-side authorized forget", () => {
  it("revokes through the daemon first and removes the mirror only after the confirmation", async () => {
    const d = await daemon((request, body, response) => {
      expect(request.url).toBe("/v3/memory/writings/forget");
      expect(request.method).toBe("POST");
      expect(JSON.parse(body)).toEqual({ claimId: "claim-1", expectedRevision: 7 });
      response.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ forgotten: true, revision: 12 }));
    });
    const m = mirrorDir();
    await m.seed("claim-1");
    try {
      const result = await forgetWriting({ fetch, baseUrl: d.url, removeMirror: m.removeMirror }, "claim-1", 7);
      expect(result).toEqual({ forgotten: true, revision: 12 });
      expect(m.removed).toEqual(["claim-1"]);
      expect(m.names()).toEqual([]);
    } finally { await d.close(); rmSync(m.dir, { recursive: true, force: true }); }
  });

  it("completes an outstanding mirror cleanup on the exact same-revision replay", async () => {
    // First attempt: the daemon revokes, then the mirror removal is lost (a crash or IPC failure).
    let calls = 0;
    const d = await daemon((_request, _body, response) => {
      calls += 1;
      response.writeHead(200, { "content-type": "application/json" })
        .end(JSON.stringify({ forgotten: true, revision: calls === 1 ? 12 : 13 }));
    });
    const m = mirrorDir();
    await m.seed("claim-1");
    try {
      const lost = forgetWriting({ fetch, baseUrl: d.url, removeMirror: async () => { throw new Error("IPC lost"); } }, "claim-1", 7);
      await expect(lost).rejects.toThrow("IPC lost");
      // The write stands but the operation failed honestly: the mirror is still there.
      expect(await m.exists("claim-1")).toBe(true);
      // The retry with the revision the reader saw answers success again and finishes the cleanup.
      const result = await forgetWriting({ fetch, baseUrl: d.url, removeMirror: m.removeMirror }, "claim-1", 7);
      expect(result.forgotten).toBe(true);
      expect(await m.exists("claim-1")).toBe(false);
      expect(d.requests).toHaveLength(2);
      expect(JSON.parse(d.requests[1]!.body)).toEqual({ claimId: "claim-1", expectedRevision: 7 });
    } finally { await d.close(); rmSync(m.dir, { recursive: true, force: true }); }
  });

  it("keeps the mirror when the daemon refuses the revision", async () => {
    const d = await daemon((_request, _body, response) => {
      response.writeHead(409, { "content-type": "application/json" })
        .end(JSON.stringify({ code: "versionConflict", message: "expected seq 6, current seq 7" }));
    });
    const m = mirrorDir();
    await m.seed("claim-1");
    try {
      await expect(forgetWriting({ fetch, baseUrl: d.url, removeMirror: m.removeMirror }, "claim-1", 6))
        .rejects.toThrow(/refused the forget \(409\)/);
      expect(m.removed).toEqual([]);
      expect(await m.exists("claim-1")).toBe(true);
    } finally { await d.close(); rmSync(m.dir, { recursive: true, force: true }); }
  });

  it("keeps the mirror when the daemon answer is not a confirmation", async () => {
    const d = await daemon((_request, _body, response) => {
      response.writeHead(200, { "content-type": "application/json" }).end(JSON.stringify({ forgotten: "yes" }));
    });
    const m = mirrorDir();
    await m.seed("claim-1");
    try {
      await expect(forgetWriting({ fetch, baseUrl: d.url, removeMirror: m.removeMirror }, "claim-1", 7))
        .rejects.toThrow(/did not confirm/);
      expect(m.removed).toEqual([]);
      expect(await m.exists("claim-1")).toBe(true);
    } finally { await d.close(); rmSync(m.dir, { recursive: true, force: true }); }
  });
});
