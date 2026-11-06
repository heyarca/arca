import { NextRequest, NextResponse } from "next/server";

import { isResponse, requireMember } from "@/lib/commitments/auth";
import { OrgError, removeMember } from "@/lib/commitments/org";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

type Ctx = { params: Promise<{ id: string }> };

/** Admin removes a member; they keep their own memory and get a solo org. */
export async function DELETE(request: NextRequest, ctx: Ctx) {
  const member = await requireMember(request);
  if (isResponse(member)) return member;
  const { id } = await ctx.params;
  if (!/^[0-9a-f-]{36}$/i.test(id)) return NextResponse.json({ error: "not found" }, { status: 404 });
  try {
    await removeMember(member.userId, member.organizationId, id);
    return NextResponse.json({ ok: true });
  } catch (err) {
    if (err instanceof OrgError) return NextResponse.json({ error: err.message }, { status: err.status });
    throw err;
  }
}
