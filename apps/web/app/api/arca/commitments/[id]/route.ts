import { NextRequest, NextResponse } from "next/server";
import { z } from "zod";

import { record } from "@/lib/arca/usage";
import { isResponse, requireSession } from "@/lib/commitments/auth";
import { acceptCommitment, deleteCommitment, getCommitment, setCommitmentPerson, setScope } from "@/lib/commitments/store";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

type Ctx = { params: Promise<{ id: string }> };

const Patch = z.discriminatedUnion("action", [
  z.object({ action: z.literal("accept") }),
  z.object({ action: z.literal("scope"), start: z.number().int().min(0), end: z.number().int().min(0) }),
  // docs/ARCA-PEOPLE.md §5.5: who the promise is owed to. null unlinks.
  z.object({ action: z.literal("person"), personId: z.string().uuid().nullable() }),
]);

export async function GET(request: NextRequest, ctx: Ctx) {
  const session = await requireSession(request);
  if (isResponse(session)) return session;
  const { id } = await ctx.params;
  const detail = await getCommitment(session.userId, id);
  if (!detail) return NextResponse.json({ error: "not found" }, { status: 404 });
  return NextResponse.json({ item: detail });
}

export async function PATCH(request: NextRequest, ctx: Ctx) {
  const session = await requireSession(request);
  if (isResponse(session)) return session;
  const { id } = await ctx.params;
  const parsed = Patch.safeParse(await request.json().catch(() => null));
  if (!parsed.success) return NextResponse.json({ error: "invalid action" }, { status: 400 });
  const action = parsed.data;
  const detail =
    action.action === "accept"
      ? await acceptCommitment(session.userId, id)
      : action.action === "person"
        ? await setCommitmentPerson(session.userId, id, action.personId)
        : await setScope(session.userId, id, action.start, action.end);
  if (!detail) return NextResponse.json({ error: "not found" }, { status: 404 });
  if (action.action === "accept") {
    await record({ userId: session.userId, organizationId: session.organizationId, kind: "task_tossed", ok: true });
  }
  return NextResponse.json({ item: detail });
}

export async function DELETE(request: NextRequest, ctx: Ctx) {
  const session = await requireSession(request);
  if (isResponse(session)) return session;
  const { id } = await ctx.params;
  const ok = await deleteCommitment(session.userId, id);
  return NextResponse.json({ ok });
}
