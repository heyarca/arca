// One host-side authorized forget of a saved quote. The renderer only names the
// claim and the revision it saw; this module performs the whole operation in the
// main process: the private chat daemon (the current owner's bundled instance)
// revokes the claim through its own authenticated route, and only the confirmed
// result removes the Arca-managed Markdown mirror whose file name is the hash of
// that claim id. There is no standalone delete: a mirror is removed by no other
// path, and a partially failed operation is completed by the exact same
// authorized request, never by re-running cleanup against a different revision.

export type ForgetResult = { forgotten: true; revision: number };

export async function forgetWriting(deps: {
  fetch: typeof fetch;
  /** The current owner's private chat proxy (loopback; it injects the caller secret). */
  baseUrl: string;
  /** Removes the hashed mirror of one claim id. Only called after the daemon confirms. */
  removeMirror(claimId: string): Promise<void>;
}, claimId: string, expectedRevision: number): Promise<ForgetResult> {
  const response = await deps.fetch(deps.baseUrl + "/v3/memory/writings/forget", {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({ claimId, expectedRevision }),
    redirect: "error",
  });
  if (!response.ok) throw new Error(`the daemon refused the forget (${response.status})`);
  const result = (await response.json().catch(() => null)) as Partial<ForgetResult> | null;
  if (result?.forgotten !== true || typeof result.revision !== "number") {
    throw new Error("the daemon did not confirm the forget");
  }
  // After the confirmation only: a failed cleanup keeps the write but rejects the
  // operation, so the exact same authorized retry finishes the mirror removal.
  await deps.removeMirror(claimId);
  return result as ForgetResult;
}
