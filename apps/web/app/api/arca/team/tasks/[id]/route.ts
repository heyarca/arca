import { NextRequest, NextResponse } from "next/server";

import { isResponse, requireMember } from "@/lib/commitments/auth";
import { deleteTask, updateTask } from "@/lib/commitments/board";
import { TaskPatch } from "../schema";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

type Ctx = { params: Promise<{ id: string }> };

export async function PATCH(request: NextRequest, ctx: Ctx) {
  const member = await requireMember(request);
  if (isResponse(member)) return member;
  const { id } = await ctx.params;
  const parsed = TaskPatch.safeParse(await request.json().catch(() => null));
  if (!parsed.success || !/^[0-9a-f-]{36}$/i.test(id)) return NextResponse.json({ error: "invalid task" }, { status: 400 });
  const task = await updateTask(member, id, parsed.data);
  if (!task) return NextResponse.json({ error: "not found" }, { status: 404 });
  return NextResponse.json({ task });
}

export async function DELETE(request: NextRequest, ctx: Ctx) {
  const member = await requireMember(request);
  if (isResponse(member)) return member;
  const { id } = await ctx.params;
  if (!/^[0-9a-f-]{36}$/i.test(id)) return NextResponse.json({ error: "invalid task" }, { status: 400 });
  const ok = await deleteTask(member, id);
  return NextResponse.json({ ok }, { status: ok ? 200 : 404 });
}
