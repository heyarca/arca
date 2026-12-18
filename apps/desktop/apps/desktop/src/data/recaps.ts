import { useCallback, useEffect, useMemo, useRef, useState } from "react";
import type { KeptPromise, RecapDoc, RecapKind } from "./actionsApi";
import type { ChatThread, DesktopData } from "./contract";
import type { MeetingRow } from "./localMeetings";
import { timezoneOffset, type MemoryDay, type MemoryIndex } from "./memory";
import { addDays, dayDate, localDay, topCounts, weekStart } from "./todos";
import { BRIEFING_THREAD_ID } from "./briefings";
import type { Language, StringKey } from "../strings/catalog";

// Recaps: one document per finished day, week and month, built here from what is on this Mac
// (meetings, chats, the Brain's days and promises). The one-line summary asks the local engine
// afterwards and is stored on the document; nothing waits for it.

const DAY = 86_400_000;

export type Period = { kind: RecapKind; id: string; start: string; end: string };

/** ISO 8601 week number and its year. */
export function isoWeek(day: string): { year: number; week: number } {
  const date = dayDate(day);
  date.setDate(date.getDate() + 3 - ((date.getDay() + 6) % 7));
  const first = new Date(date.getFullYear(), 0, 4);
  const week = 1 + Math.round(((date.getTime() - first.getTime()) / DAY - 3 + ((first.getDay() + 6) % 7)) / 7);
  return { year: date.getFullYear(), week };
}

export function periodId(kind: RecapKind, start: string): string {
  if (kind === "day") return `day-${start}`;
  if (kind === "month") return `month-${start.slice(0, 7)}`;
  const { year, week } = isoWeek(start);
  return `week-${year}-W${String(week).padStart(2, "0")}`;
}

/** The periods that have just finished: yesterday, last week, last month. */
export function finishedPeriods(now: Date): Period[] {
  const today = localDay(now);
  const yesterday = addDays(today, -1);
  const lastWeekStart = addDays(weekStart(today), -7);
  const thisMonth = new Date(now.getFullYear(), now.getMonth(), 1);
  const lastMonth = new Date(now.getFullYear(), now.getMonth() - 1, 1);
  const monthStart = localDay(lastMonth);
  return [
    { kind: "day", id: periodId("day", yesterday), start: yesterday, end: yesterday },
    { kind: "week", id: periodId("week", lastWeekStart), start: lastWeekStart, end: addDays(lastWeekStart, 6) },
    { kind: "month", id: periodId("month", monthStart), start: monthStart, end: addDays(localDay(thisMonth), -1) },
  ];
}

export type RecapInput = {
  meetings: MeetingRow[];
  threads: { at: number; project: string | null }[];
  days: MemoryDay[];
  kept: KeptPromise[];
  index: MemoryIndex | null;
};

const firstSentence = (text: string, max = 140) => {
  const clean = text.replace(/\s+/g, " ").trim();
  const end = clean.search(/[.!?。]\s|[.!?。]$/);
  const sentence = end > 0 ? clean.slice(0, end + 1) : clean;
  return sentence.length > max ? `${sentence.slice(0, max - 1).trimEnd()}…` : sentence;
};

/** The document for a finished period, or null when nothing happened in it. */
export function buildRecap(period: Period, input: RecapInput, lang: Language, now: Date): RecapDoc | null {
  const from = dayDate(period.start).getTime();
  const to = dayDate(period.end).getTime() + DAY;
  const within = (time: number) => time >= from && time < to;
  const meetings = input.meetings.filter((m) => within(m.createdAt));
  const threads = input.threads.filter((t) => within(t.at));
  const days = input.days.filter((d) => d.day >= period.start && d.day <= period.end);
  const kept = input.kept.filter((k) => within(k.closedAt));
  const made = (input.index?.promises ?? []).filter((p) => p.source && within(p.source.occurredAt));
  const madeCount = made.length + kept.filter((k) => k.source && within(k.source.occurredAt)).length;
  const active = new Set<string>([...meetings.map((m) => localDay(new Date(m.createdAt))),
    ...threads.map((t) => localDay(new Date(t.at))), ...kept.map((k) => localDay(new Date(k.closedAt)))]);
  if (meetings.length + threads.length + kept.length + madeCount === 0) return null;

  const names = [
    ...meetings.flatMap((m) => m.people ?? []),
    ...days.flatMap((d) => d.people.map((p) => p.name)),
    ...kept.map((k) => k.withName),
  ];
  const people = topCounts(names, 5);
  const project = topCounts([...meetings.flatMap((m) => m.projects ?? []), ...threads.map((t) => t.project)], 1)[0] ?? null;
  const decision = days.flatMap((d) => d.decisions).filter((d) => d.value.trim()).sort((a, b) => b.validFrom - a.validFrom)[0];
  const summarized = [...meetings].filter((m) => m.tldr?.trim()).sort((a, b) => b.createdAt - a.createdAt)[0];
  const quote = decision ? { text: firstSentence(decision.value), from: null }
    : summarized ? { text: firstSentence(summarized.tldr!), from: summarized.title?.trim() || null } : null;
  return {
    v: 1, id: period.id, kind: period.kind, start: period.start, end: period.end, createdAt: now.getTime(), lang,
    stats: {
      meetings: meetings.length, meetingMinutes: Math.round(meetings.reduce((sum, m) => sum + (m.durationMs ?? 0), 0) / 60000),
      chats: threads.length, people: new Set(names.filter((n): n is string => Boolean(n?.trim()))).size,
      kept: kept.length, made: madeCount, open: made.length, activeDays: active.size,
    },
    people, project, quote, line: null,
  };
}

/** What the engine may use for the one-line summary. Facts only; the daemon treats it as data. */
export function recapFacts(doc: RecapDoc): string {
  const s = doc.stats;
  return [
    `period: ${doc.kind} ${doc.start}..${doc.end}`,
    `meetings: ${s.meetings} (${s.meetingMinutes} min)`, `chats: ${s.chats}`, `people met: ${s.people}`,
    `promises kept: ${s.kept}`, `promises made: ${s.made}`, `days active: ${s.activeDays}`,
    doc.people.length ? `top people: ${doc.people.map((p) => `${p.name} x${p.count}`).join(", ")}` : "",
    doc.project ? `top project: ${doc.project.name} x${doc.project.count}` : "",
    doc.quote ? `highlight: ${doc.quote.text}` : "",
  ].filter(Boolean).join("\n").slice(0, 4000);
}

/** The plain sentence shown until (or without) the engine's line. */
export function fallbackKey(doc: RecapDoc): StringKey {
  if (doc.stats.meetings > 0 && doc.stats.kept > 0) return "recapLineMeetKept";
  if (doc.stats.meetings > 0) return "recapLineMeet";
  if (doc.stats.kept > 0) return "recapLineKept";
  return "recapLineChats";
}
export function fillCount(text: string, doc: RecapDoc): string {
  const s = doc.stats;
  return text.replace("{meetings}", String(s.meetings)).replace("{kept}", String(s.kept)).replace("{chats}", String(s.chats));
}

// ---------------------------------------------------------------------------
// Reading what a recap is built from
// ---------------------------------------------------------------------------

async function recapDays(data: DesktopData, period: Period, lang: Language): Promise<MemoryDay[]> {
  if (!data.memoryDays) return [];
  const days: MemoryDay[] = [];
  let before: string | null = addDays(period.end, 1);
  for (let page = 0; page < 6 && before; page++) {
    const { days: batch } = await data.memoryDays(before, timezoneOffset(), lang);
    if (!batch.length) break;
    days.push(...batch);
    const oldest = batch[batch.length - 1]!.day;
    if (oldest <= period.start) break;
    before = oldest;
  }
  return days;
}

export async function gatherRecapInput(data: DesktopData, period: Period, lang: Language): Promise<RecapInput> {
  const quiet = async <T,>(read: (() => Promise<T>) | undefined, fallback: T) => {
    try { return read ? await read() : fallback; } catch { return fallback; }
  };
  const from = dayDate(period.start).getTime();
  const to = dayDate(period.end).getTime() + DAY;
  const [meetings, threads, days, kept, index] = await Promise.all([
    quiet(data.localMeetings ? () => data.localMeetings!.list().then((i) => i.meetings) : undefined, [] as MeetingRow[]),
    quiet(() => data.listChatThreads(), [] as ChatThread[]),
    quiet(() => recapDays(data, period, lang), [] as MemoryDay[]),
    quiet(data.actions ? () => data.actions!.kept(from, to) : undefined, [] as KeptPromise[]),
    quiet(data.memoryIndex ? () => data.memoryIndex!() : undefined, null as MemoryIndex | null),
  ]);
  return {
    meetings, days, kept, index,
    threads: threads.filter((t) => t.id !== BRIEFING_THREAD_ID).map((t) => ({ at: Date.parse(t.updatedAt), project: t.projectTitle ?? null })),
  };
}

// ---------------------------------------------------------------------------
// The hook the shell owns: loads stored recaps, writes the ones that just finished, tracks "seen"
// ---------------------------------------------------------------------------

const SEEN_KEY = "arcaRecapSeen";
const EMPTY_KEY = "arcaRecapEmpty";
const NOTIFIED_KEY = "arcaRecapNotified";
function readSet(key: string): Set<string> {
  try { const raw = JSON.parse(localStorage.getItem(key) ?? "[]"); return new Set(Array.isArray(raw) ? raw.filter((v): v is string => typeof v === "string") : []); } catch { return new Set(); }
}
function writeSet(key: string, set: Set<string>) {
  try { localStorage.setItem(key, JSON.stringify([...set].slice(-200))); } catch { /* per-viewer convenience only */ }
}

const rank: Record<RecapKind, number> = { day: 0, week: 1, month: 2 };

export function useRecaps(data: DesktopData, lang: Language, onNotify?: (doc: RecapDoc) => void) {
  const api = data.actions;
  const [docs, setDocs] = useState<RecapDoc[]>([]);
  const [seen, setSeen] = useState(() => readSet(SEEN_KEY));
  const [fresh, setFresh] = useState<RecapDoc | null>(null);
  const running = useRef(false);
  const notify = useRef(onNotify);
  notify.current = onNotify;
  const replace = useCallback((doc: RecapDoc) => setDocs((list) => [doc, ...list.filter((d) => d.id !== doc.id)].sort((a, b) => b.end.localeCompare(a.end) || rank[b.kind] - rank[a.kind])), []);

  const writeLine = useCallback(async (doc: RecapDoc) => {
    if (!api || doc.line) return;
    try {
      const { line } = await api.recapLine({ lang: doc.lang, period: doc.kind, facts: recapFacts(doc) });
      if (!line) return;
      const next = { ...doc, line };
      await api.saveRecap(next);
      replace(next);
    } catch { /* the plain sentence stands in */ }
  }, [api, replace]);

  const ensure = useCallback(async () => {
    if (!api || running.current) return;
    running.current = true;
    try {
      const stored = (await api.recaps()).map((r) => r.doc);
      setDocs(stored.sort((a, b) => b.end.localeCompare(a.end) || rank[b.kind] - rank[a.kind]));
      const known = new Set(stored.map((d) => d.id));
      const empty = readSet(EMPTY_KEY);
      const made: RecapDoc[] = [];
      const now = new Date();
      for (const period of finishedPeriods(now)) {
        if (known.has(period.id) || empty.has(period.id)) continue;
        const doc = buildRecap(period, await gatherRecapInput(data, period, lang), lang, now);
        if (!doc) { empty.add(period.id); continue; }
        await api.saveRecap(doc);
        replace(doc);
        made.push(doc);
      }
      writeSet(EMPTY_KEY, empty);
      const newest = made.sort((a, b) => rank[b.kind] - rank[a.kind])[0];
      const notified = readSet(NOTIFIED_KEY);
      if (newest && !notified.has(newest.id)) {
        notified.add(newest.id);
        for (const doc of made) notified.add(doc.id);
        writeSet(NOTIFIED_KEY, notified);
        setFresh(newest);
        notify.current?.(newest);
      }
      // One-line summaries come last and one at a time; a busy engine just tries again on the next pass.
      for (const doc of [...made, ...stored.filter((d) => !d.line && Date.now() - d.createdAt < 7 * DAY)]) await writeLine(doc);
    } catch (error) {
      console.warn("Arca: recaps could not be prepared", error);
    } finally { running.current = false; }
  }, [api, data, lang, replace, writeLine]);

  useEffect(() => {
    if (!api) return;
    void ensure();
    let timer: ReturnType<typeof setTimeout>;
    const schedule = () => {
      const now = new Date();
      timer = setTimeout(() => { void ensure(); schedule(); }, dayDate(localDay(new Date(now.getTime() + DAY))).getTime() - now.getTime() + 60_000);
    };
    schedule();
    const onFocus = () => { void ensure(); };
    window.addEventListener("focus", onFocus);
    return () => { clearTimeout(timer); window.removeEventListener("focus", onFocus); };
  }, [api, ensure]);

  const markSeen = useCallback((id: string) => setSeen((current) => {
    if (current.has(id)) return current;
    const next = new Set(current).add(id);
    writeSet(SEEN_KEY, next);
    return next;
  }), []);
  // Only the latest recap of each kind can be opened (docs are newest first), so only those count as unread.
  const unseen = useMemo(() => docs.filter((d, i) => !seen.has(d.id) && docs.findIndex((o) => o.kind === d.kind) === i), [docs, seen]);
  return { docs, unseen, seen, markSeen, fresh, dismissFresh: () => setFresh(null), enabled: Boolean(api) };
}

export type Recaps = ReturnType<typeof useRecaps>;
