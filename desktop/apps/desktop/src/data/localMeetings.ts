export type MeetingPhase = "queued" | "downloading" | "transcribing" | "transcriptReady" | "writing" | "saving" | "complete" | "failed";
export interface MeetingRow { id: string; createdAt: number; phase: MeetingPhase; title: string | null; tldr: string | null; durationMs?: number; provider: string | null; model: string | null }
export interface Commitment { who: string; what: string; due: string | null; segment: number; beneficiary: string | null }
export interface LocalMeeting extends Pick<MeetingRow, "id" | "createdAt" | "phase" | "provider" | "model"> {
  segments: { startMs: number; endMs: number; text: string; channel: string | null }[];
  notes: { title: string; tldr: string; topics: { title: string; body: string }[]; decisions: string[]; promises: Commitment[] } | null;
  durationMs: number; transcriptionMs: number; notesMs: number; error: string | null;
}
export type LocalIndex = { meetings: MeetingRow[]; promises: { id: string; createdAt: number; promise: Commitment }[] };
export type LocalDetail = { meeting: LocalMeeting; downloaded: number; total: number };
export interface LocalMeetings {
  list(): Promise<LocalIndex>;
  detail(id: string): Promise<LocalDetail>;
  import(file: File): Promise<string>;
  retry(id: string): Promise<string>;
  automatic(): Promise<boolean>;
  setAutomatic(enabled: boolean): Promise<boolean>;
}

export function promisesThisWeek(index: LocalIndex, today: Date) {
  const monday = new Date(today);
  monday.setDate(today.getDate() - (today.getDay() + 6) % 7);
  monday.setHours(0, 0, 0, 0);
  const end = new Date(monday);
  end.setDate(end.getDate() + 7);
  return index.promises.filter(({ promise, createdAt }) => {
    const date = promise.due ? new Date(promise.due + "T00:00:00").getTime() : createdAt;
    return date >= monday.getTime() && date < end.getTime();
  }).sort((a, b) => (a.promise.due ?? "9999").localeCompare(b.promise.due ?? "9999"));
}
