export const runtime = "nodejs";
export const dynamic = "force-dynamic";

import { proofKey, proofSubject, signProof, subjectResponse, unconfiguredResponse } from "@/lib/connect/proof";
import { fetchMyOwners } from "@/lib/connect/relay";
import { connectHandleStore } from "@/lib/connect/store";
import { syncPairings } from "@/lib/connect/sync";
import { errorResponse, isResponse, peopleContext } from "@/lib/people/http";

// ARCA-PEOPLE.md §3: records the cards the relay says this account owns as
// the caller's connect_handles, then answers like GET people/connect-handle.
// Unlike PUT people/connect-handle, every pairing written here was checked
// by the relay against the account proof.

export async function POST(req: Request): Promise<Response> {
  const ctx = await peopleContext(req);
  if (isResponse(ctx)) return ctx;
  const subject = proofSubject(ctx.owner);
  if (!subject.ok) return subjectResponse(subject);
  const key = await proofKey();
  if (!key) return unconfiguredResponse();
  const { proof } = await signProof(key, subject.sub);
  try {
    const handles = await syncPairings(ctx.owner, () => fetchMyOwners(proof), connectHandleStore(ctx.client));
    if (!handles) return Response.json({ error: "relay_unreachable" }, { status: 502 });
    return Response.json({ handles });
  } catch (err) {
    return errorResponse(err, "connect_sync");
  }
}
