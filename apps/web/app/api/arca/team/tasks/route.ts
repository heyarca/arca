import { NextRequest, NextResponse } from "next/server";

import { isResponse, requireMember } from "@/lib/commitments/auth";
import { createTask } from "@/lib/commitments/board";
import { TaskCreate } from "./schema";

export const runtime = "nodejs";
export const dynamic = "force-dynamic";

export async function POST(request: NextRequest) {
  const member = await requireMember(request);
  if (isResponse(member)) return member;
  const parsed = TaskCreate.safeParse(await request.json().catch(() => null));
  if (!parsed.success) return NextResponse.json({ error: "할 일 내용을 확인해 주세요." }, { status: 400 });
  const task = await createTask(member, parsed.data);
  if (!task) return NextResponse.json({ error: "같은 조직의 담당자만 지정할 수 있어요." }, { status: 400 });
  return NextResponse.json({ task });
}
