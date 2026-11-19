export const runtime = "nodejs";
export const dynamic = "force-dynamic";

import { resolveOwner } from "@/lib/brain/owner";
import { proofKey, proofSubject, signProof, subjectResponse, unconfiguredResponse } from "@/lib/connect/proof";
import { accountEmail } from "@/lib/connect/store";
import { db } from "@/lib/db/client";

// ARCA-PEOPLE.md §3.1: a five-minute proof of the signed-in account for the
// ARCA Connect relay. Device, invite and synthetic device-user owners get
// 403 sign_in_required.

export async function POST(req: Request): Promise<Response> {
  const owner = await resolveOwner(req);
  if (owner instanceof Response) return owner;
  const subject = await proofSubject(owner, accountEmail(db()));
  if (!subject.ok) return subjectResponse(subject);
  const key = await proofKey();
  if (!key) return unconfiguredResponse();
  return Response.json(await signProof(key, subject.sub), { headers: { "cache-control": "no-store" } });
}
