import { and, desc, eq } from "drizzle-orm";

import { db } from "@/lib/db/client";
import { meetings, type MeetingActionItem } from "@/lib/db/schema";
import type { Member } from "./board";
import { extractCommitments } from "./llm";
import { ensureCommitmentSchema } from "./schema-bootstrap";

async function ready() {
  const database = db();
  if (!database) throw new Error("DATABASE_URL is not set.");
  await ensureCommitmentSchema();
  return database;
}

/** First sentence of the summary, short enough for a list row. */
export function meetingTitle(summary: string): string {
  const first = summary.split(/(?<=[.!?。])\s+|\n/)[0]?.trim() || summary.trim();
  return first.length > 60 ? `${first.slice(0, 59)}…` : first || "회의";
}

/** transcript → the existing commitment extractor (Korean summary + promises) → one meeting row. */
export async function createMeeting(
  member: Member,
  input: { transcript: string; startedAt: Date; durationSec: number | null },
) {
  const extraction = await extractCommitments(input.transcript);
  const actionItems: MeetingActionItem[] = extraction.commitments.map((c) => ({
    title: c.title,
    due: c.due,
    counterpart: c.counterpart,
    quote: c.sourceQuote || null,
  }));
  const database = await ready();
  const [row] = await database
    .insert(meetings)
    .values({
      userId: member.userId,
      organizationId: member.organizationId,
      title: meetingTitle(extraction.summary),
      summary: extraction.summary,
      actionItems,
      transcript: input.transcript.slice(0, 200_000),
      durationSec: input.durationSec,
      provider: extraction.provider,
      startedAt: input.startedAt,
    })
    .returning();
  return row;
}

/** A person's own recordings (meeting notes stay personal; only tasks are shared). */
export async function listMeetings(member: Member) {
  const database = await ready();
  return database
    .select({
      id: meetings.id,
      title: meetings.title,
      summary: meetings.summary,
      actionItems: meetings.actionItems,
      durationSec: meetings.durationSec,
      startedAt: meetings.startedAt,
    })
    .from(meetings)
    .where(eq(meetings.userId, member.userId))
    .orderBy(desc(meetings.startedAt))
    .limit(200);
}

export async function getMeeting(member: Member, id: string) {
  const database = await ready();
  const [row] = await database
    .select()
    .from(meetings)
    .where(and(eq(meetings.id, id), eq(meetings.userId, member.userId)))
    .limit(1);
  return row ?? null;
}
