import { and, desc, eq } from "drizzle-orm";

import { db } from "@/lib/db/client";
import { meetings, type MeetingActionItem } from "@/lib/db/schema";
import type { Member } from "./board";
import { meetingNotes } from "./llm";
import { ensureCommitmentSchema } from "./schema-bootstrap";

async function ready() {
  const database = db();
  if (!database) throw new Error("DATABASE_URL is not set.");
  await ensureCommitmentSchema();
  return database;
}

/** transcript → Korean meeting notes (title, summary, everyone's action items) → one meeting row. */
export async function createMeeting(
  member: Member,
  input: { transcript: string; startedAt: Date; durationSec: number | null },
) {
  const notes = await meetingNotes(input.transcript);
  const actionItems: MeetingActionItem[] = notes.actionItems.map((a) => ({
    title: a.title,
    due: a.due,
    counterpart: a.owner,
    quote: a.quote,
  }));
  const database = await ready();
  const [row] = await database
    .insert(meetings)
    .values({
      userId: member.userId,
      organizationId: member.organizationId,
      title: notes.title.trim().slice(0, 80) || "회의",
      summary: notes.summary,
      actionItems,
      transcript: input.transcript.slice(0, 200_000),
      durationSec: input.durationSec,
      provider: notes.provider,
      startedAt: input.startedAt,
    })
    .returning();
  return row;
}

/** The organization's meeting notes: every member sees what any member recorded.
 *  (Memory stays personal; it lives in memory_entries by owner.) */
export async function listMeetings(member: Member) {
  const database = await ready();
  return database
    .select({
      id: meetings.id,
      userId: meetings.userId,
      title: meetings.title,
      summary: meetings.summary,
      actionItems: meetings.actionItems,
      durationSec: meetings.durationSec,
      startedAt: meetings.startedAt,
    })
    .from(meetings)
    .where(eq(meetings.organizationId, member.organizationId))
    .orderBy(desc(meetings.startedAt))
    .limit(200);
}

export async function getMeeting(member: Member, id: string) {
  const database = await ready();
  const [row] = await database
    .select()
    .from(meetings)
    .where(and(eq(meetings.id, id), eq(meetings.organizationId, member.organizationId)))
    .limit(1);
  return row ?? null;
}
