import { useEffect, useMemo, useState } from "react";
import type { DesktopData } from "./contract";
import type { HarnessData } from "./harness";
import { localDateOffset, useLocalToday, type MeetingRow } from "./localMeetings";
import { progress } from "./progress";
import { useSource } from "./useSource";
import type { useChat } from "./useChat";

// The level and streak on my trainer card, counted the way World counts them (same `progress()`
// table, same sources). A source this Mac cannot read earns nothing and is never shown as zero.
// `streak` here is the same rule as World's: consecutive active days ending today (or yesterday).
// World is being rebuilt by another slice; when it exports these from a shared module, import them here.

const dayKey = (value: string | number) => {
  const date = new Date(value);
  return `${date.getFullYear()}-${String(date.getMonth() + 1).padStart(2, "0")}-${String(date.getDate()).padStart(2, "0")}`;
};

export function streakDays(activeDays: Set<string>, today: Date): number {
  const cursor = new Date(today);
  if (!activeDays.has(dayKey(cursor.getTime()))) cursor.setDate(cursor.getDate() - 1);
  let count = 0;
  while (activeDays.has(dayKey(cursor.getTime()))) { count++; cursor.setDate(cursor.getDate() - 1); }
  return count;
}

export type TrainerStats = { level: number; xp: number; streak: number };

/** null while loading or when nothing could be read at all. */
export function useTrainerStats(data: DesktopData, chat: ReturnType<typeof useChat>, harness?: HarnessData): TrainerStats | null {
  const today = useLocalToday();
  const [meetings, setMeetings] = useState<MeetingRow[] | "error" | null>(null);
  const [messageDays, setMessageDays] = useState<string[] | "error" | null>(null);
  const promises = useSource(data.promiseCounts, "promise counts");
  const readRuns = useMemo(() => harness ? () => harness.listRuns() : undefined, [harness]);
  const runs = useSource(readRuns, "runs");
  useEffect(() => {
    let current = true;
    if (data.chatActivityDays) void Promise.resolve().then(() => data.chatActivityDays!()).then(
      (days) => { if (current) setMessageDays(days); }, () => { if (current) setMessageDays("error"); });
    if (data.localMeetings) void Promise.resolve().then(() => data.localMeetings!.list()).then(
      (index) => { if (current) setMeetings(index.meetings); }, () => { if (current) setMeetings("error"); });
    return () => { current = false; };
  }, [data, today]);
  const threads = Array.isArray(chat.threads) ? chat.threads : null;
  const chatDays = data.chatActivityDays ? messageDays : threads ? threads.flatMap((thread) => thread.messages.map((message) => dayKey(message.createdAt))) : null;
  const meetingRows = Array.isArray(meetings) ? meetings : null;
  const ready = chatDays !== null && (!data.localMeetings || meetings !== null) && promises !== undefined && runs !== undefined;
  return useMemo(() => {
    if (!ready) return null;
    const daysKnown = Array.isArray(chatDays) && (!data.localMeetings || meetingRows !== null);
    const active = new Set([...(Array.isArray(chatDays) ? chatDays : []), ...(meetingRows ?? []).map((row) => dayKey(row.createdAt))]);
    const grown = progress({
      chats: threads ? threads.length : null,
      days: daysKnown ? active.size : null,
      recordings: meetingRows ? meetingRows.filter((row) => row.phase === "complete").length : null,
      runs: runs ? runs.filter(({ run }) => run.state === "succeeded").length : null,
      promises: promises ? promises.done : null,
    });
    return { level: grown.level, xp: grown.xp, streak: streakDays(active, localDateOffset(today, 0)) };
  }, [ready, chatDays, meetingRows, threads, runs, promises, today, data.localMeetings]);
}
