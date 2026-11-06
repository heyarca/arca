/**
 * ARCA for Teams company board: commitments shared with an organization.
 *
 * A board task is a plain commitment row with `organization_id` set (no graph
 * nodes). Its column comes from the existing Promise Packet status, so the web
 * loop and the board read the same lifecycle:
 *   todo  = detected | proposed | accepted | authorized
 *   doing = in_progress | evidence_submitted
 *   done  = verified
 */

import { and, desc, eq, inArray } from "drizzle-orm";

import { db } from "@/lib/db/client";
import { commitments, profiles, users } from "@/lib/db/schema";
import { ensureCommitmentSchema } from "./schema-bootstrap";
import { boardState, statusFor, type BoardState } from "./board-state";

export type Member = { userId: string; organizationId: string };

export type BoardTask = {
  id: string;
  title: string;
  state: BoardState;
  due: string | null;
  assigneeId: string | null;
  createdBy: string;
  sourceKind: string;
  sourceRef: string | null;
  sourceQuote: string | null;
  createdAt: string;
  updatedAt: string;
};

export type BoardMember = {
  userId: string;
  email: string;
  displayName: string | null;
  role: string | null;
  avatarUrl: string | null;
};

async function ready() {
  const database = db();
  if (!database) throw new Error("DATABASE_URL is not set.");
  await ensureCommitmentSchema();
  return database;
}

function toTask(r: typeof commitments.$inferSelect): BoardTask {
  return {
    id: r.id,
    title: r.title,
    state: boardState(r.status),
    due: r.due,
    assigneeId: r.assigneeId,
    createdBy: r.userId,
    sourceKind: r.sourceKind,
    sourceRef: r.sourceRef,
    sourceQuote: r.sourceQuote,
    createdAt: r.createdAt.toISOString(),
    updatedAt: r.updatedAt.toISOString(),
  };
}

export async function listBoard(member: Member): Promise<{ members: BoardMember[]; tasks: BoardTask[] }> {
  const database = await ready();
  const [memberRows, taskRows] = await Promise.all([
    database
      .select({
        userId: users.id,
        email: users.email,
        displayName: profiles.displayName,
        role: profiles.role,
        avatarUrl: profiles.avatarUrl,
      })
      .from(users)
      .leftJoin(profiles, eq(profiles.userId, users.id))
      .where(eq(users.organizationId, member.organizationId)),
    database
      .select()
      .from(commitments)
      .where(eq(commitments.organizationId, member.organizationId))
      .orderBy(desc(commitments.createdAt))
      // ponytail: newest 300, no paging; add a cursor when a team outgrows it.
      .limit(300),
  ]);
  return { members: memberRows, tasks: taskRows.map(toTask) };
}

/** An assignee must be a member of the same organization. */
async function inOrg(member: Member, userId: string | null | undefined): Promise<boolean> {
  if (!userId) return true;
  const database = await ready();
  const [row] = await database
    .select({ id: users.id })
    .from(users)
    .where(and(eq(users.id, userId), eq(users.organizationId, member.organizationId)))
    .limit(1);
  return Boolean(row);
}

export type TaskInput = {
  title?: string;
  due?: string | null;
  assigneeId?: string | null;
  state?: BoardState;
  sourceRef?: string | null;
  sourceQuote?: string | null;
};

export async function createTask(member: Member, input: TaskInput & { title: string }): Promise<BoardTask | null> {
  if (!(await inOrg(member, input.assigneeId))) return null;
  const database = await ready();
  const title = input.title.trim().slice(0, 300);
  const [row] = await database
    .insert(commitments)
    .values({
      userId: member.userId,
      organizationId: member.organizationId,
      title,
      outcome: title,
      due: input.due ?? null,
      assigneeId: input.assigneeId ?? null,
      status: statusFor(input.state ?? "todo"),
      sourceKind: !input.sourceRef ? "board" : /^https:\/\/[a-z0-9-]+\.slack\.com\//.test(input.sourceRef) ? "slack" : "meeting",
      sourceRef: input.sourceRef ?? null,
      sourceQuote: input.sourceQuote?.slice(0, 2000) ?? null,
    })
    .returning();
  return toTask(row);
}

/** Null = not on this organization's board (or an assignee from elsewhere). */
export async function updateTask(member: Member, id: string, input: TaskInput): Promise<BoardTask | null> {
  if (!(await inOrg(member, input.assigneeId))) return null;
  const database = await ready();
  const title = input.title?.trim().slice(0, 300);
  const [row] = await database
    .update(commitments)
    .set({
      ...(title ? { title, outcome: title } : {}),
      ...(input.due !== undefined ? { due: input.due } : {}),
      ...(input.assigneeId !== undefined ? { assigneeId: input.assigneeId } : {}),
      ...(input.state ? { status: statusFor(input.state) } : {}),
      updatedAt: new Date(),
    })
    .where(and(eq(commitments.id, id), eq(commitments.organizationId, member.organizationId)))
    .returning();
  return row ? toTask(row) : null;
}

/** Only rows the board created (no graph nodes or feedback) are deletable here;
 *  a web-loop commitment keeps its history. */
export async function deleteTask(member: Member, id: string): Promise<boolean> {
  const database = await ready();
  const rows = await database
    .delete(commitments)
    .where(
      and(
        eq(commitments.id, id),
        eq(commitments.organizationId, member.organizationId),
        inArray(commitments.sourceKind, ["board", "meeting", "slack"]),
      ),
    )
    .returning({ id: commitments.id });
  return rows.length > 0;
}
