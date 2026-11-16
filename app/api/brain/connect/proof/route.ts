export const runtime = "nodejs";
export const dynamic = "force-dynamic";

import { resolveOwner } from "@/lib/brain/owner";
import { proofKey, proofSubject, signProof, subjectResponse, unconfiguredResponse } from "@/lib/connect/proof";

// ARCA-PEOPLE.md §3: a five-minute proof of the signed-in account for the
// ARCA Connect relay. Device and invite owners get 403 sign_in_required.

export async function POST(req: Request): Promise<Response> {
  const subject = proofSubject(await resolveOwner(req));
  if (!subject.ok) return subjectResponse(subject);
  const key = await proofKey();
  if (!key) return unconfiguredResponse();
  return Response.json(await signProof(key, subject.sub));
}
