export const runtime = "nodejs";
export const dynamic = "force-dynamic";

import { resolveOwner } from "@/lib/brain/owner";
import { proofKey, proofSubject, signProof, subjectResponse, unconfiguredResponse } from "@/lib/connect/proof";
import { fetchMyOwners } from "@/lib/connect/relay";
import { accountEmail, connectHandleStore } from "@/lib/connect/store";
import { syncPairings } from "@/lib/connect/sync";
import { db } from "@/lib/db/client";
import { errorResponse } from "@/lib/people/http";
import { peopleDb } from "@/lib/people/store";

// ARCA-PEOPLE.md §3.1: records the cards the relay says this account owns as
// the caller's connect_handles, then answers like GET people/connect-handle.
// Unlike PUT people/connect-handle, every pairing written here was checked
// by the relay against the account proof.

export async function POST(req: Request): Promise<Response> {
  // The account check runs first, so an unauthenticated request never
  // triggers the people schema bootstrap.
  const owner = await resolveOwner(req);
  if (owner instanceof Response) return owner;
  const subject = await proofSubject(owner, accountEmail(db()));
  if (!subject.ok) return subjectResponse(subject);
  const key = await proofKey();
  if (!key) return unconfiguredResponse();
  const { proof } = await signProof(key, subject.sub);
  try {
    const client = await peopleDb();
    if (!client) return Response.json({ error: "unavailable" }, { status: 503 });
    // Rows stay under the owner string every people route uses.
    const handles = await syncPairings(owner, () => fetchMyOwners(proof), connectHandleStore(client));
    if (!handles) return Response.json({ error: "relay_unreachable" }, { status: 502 });
    return Response.json({ handles });
  } catch (err) {
    return errorResponse(err, "connect_sync");
  }
}
