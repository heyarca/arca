import { useCallback, useEffect, useRef, useState } from "react";
import type { StringKey, Translate } from "../strings/catalog";
import type { ArcaEvent, ArcaReason, BriefingSettings, BriefingState, DesktopData, WeatherLocation } from "./contract";

/** The old Briefings chat, which keeps its history and gets nothing new. */
export const BRIEFING_THREAD_ID = "arca-briefings";

export type BriefingsApi = NonNullable<DesktopData["briefings"]>;

const REASON = {
  recording: { plain: "arcaWhyRecording", titled: "arcaWhyRecordingTitled" },
  transcript: { plain: "arcaWhyTranscript", titled: "arcaWhyTranscriptTitled" },
  morning: { plain: "arcaWhyMorning", titled: "arcaWhyMorning" },
  deadline: { plain: "arcaWhyDeadline", titled: "arcaWhyDeadlineTitled" },
  done: { plain: "arcaWhyDone", titled: "arcaWhyDoneTitled" },
  failed: { plain: "arcaWhyFailed", titled: "arcaWhyFailedTitled" },
} as const satisfies Record<string, { plain: StringKey; titled: StringKey }>;
/** Reasons named in full; the rest are counted. */
const NAMED = 2;

/** Why Arca wrote first, in one short line for above its message. */
export function reasonLine(reasons: readonly ArcaReason[], t: Translate): string {
  const line = (reason: ArcaReason) => {
    const kind = reason.kind === "task" ? reason.outcome === "failed" ? "failed" : "done"
      : reason.kind === "recording" && reason.outcome === "transcript" ? "transcript" : reason.kind;
    const { title } = reason;
    return title ? t(REASON[kind].titled).replace("{title}", () => title) : t(REASON[kind].plain);
  };
  const named = [...new Set(reasons.map(line))];
  const rest = named.length - NAMED;
  return [...named.slice(0, NAMED), ...(rest > 0 ? [t("arcaWhyMore").replace("{count}", String(rest))] : [])].join(t("actionsUi.separator"));
}

export const EVENT_KEYS = { recording: "briefingEventRecording", morning: "briefingEventMorning", deadline: "briefingEventDeadline", task: "briefingEventTask" } as const satisfies Record<ArcaEvent["kind"], StringKey>;
export const STATUS_KEYS = { waiting: "briefingEventWaiting", said: "briefingEventSaid", quiet: "briefingEventQuiet", dropped: "briefingEventDropped" } as const satisfies Record<ArcaEvent["status"], StringKey>;

const WHY = { deleted: "briefingWhyDeleted", late: "briefingWhyLate", off: "briefingWhyOff", failed: "briefingWhyFailed" } as const satisfies Record<string, StringKey>;

/** Why an event was not told. A waiting one's reason holds an engine's own words, so it only says that Arca tries again. */
export function eventReason(event: ArcaEvent, t: Translate): string | null {
  if (!event.reason) return null;
  if (event.status === "waiting") return t("briefingWhyRetry");
  return Object.hasOwn(WHY, event.reason) ? t(WHY[event.reason as keyof typeof WHY]) : null;
}

export const SILENT_KEYS = { signedOut: "briefingSilentSignedOut", cannotRun: "briefingSilentCannotRun", pickModel: "briefingSilentPickModel" } as const satisfies Record<NonNullable<BriefingState["silent"]>, StringKey>;

/** HH:mm wall time as the settings contract defines it. */
export function isHhMm(value: string): boolean {
  return /^([01]\d|2[0-3]):[0-5]\d$/.test(value);
}

/** Empty for this Mac's, else an IANA zone the local Intl can schedule in (the daemon validates with jiff). */
export function isValidTimezone(zone: string): boolean {
  const candidate = zone.trim();
  if (!candidate) return true;
  try {
    new Intl.DateTimeFormat("en", { timeZone: candidate }).format(new Date());
    return true;
  } catch { return false; }
}

/// Server state plus the draft the form edits. A save sends the revision it
/// was loaded with; a 409 reloads the latest state and reports the conflict.
export function useBriefings(api: BriefingsApi) {
  const [state, setState] = useState<BriefingState | null>(null);
  const [draft, setDraft] = useState<BriefingSettings | null>(null);
  const [loadFailed, setLoadFailed] = useState(false);
  const [conflict, setConflict] = useState(false);
  const [saveFailed, setSaveFailed] = useState(false);
  const [saving, setSaving] = useState(false);
  const revision = useRef<number | null>(null);
  const serverSettings = useRef<BriefingSettings | null>(null);

  const apply = useCallback((value: BriefingState, edits?: Partial<BriefingSettings>) => {
    revision.current = value.revision;
    setState(value);
    serverSettings.current = value.settings;
    setDraft({ ...value.settings, ...edits });
  }, []);

  const reload = useCallback(async () => {
    try {
      apply(await api.state());
      setLoadFailed(false);
    } catch { setLoadFailed(true); }
  }, [api, apply]);

  useEffect(() => { void reload(); }, [reload]);

  const save = useCallback(async (settings: BriefingSettings, edits?: Partial<BriefingSettings>): Promise<boolean> => {
    if (revision.current === null) return false;
    setSaving(true);
    setConflict(false);
    setSaveFailed(false);
    const sent = revision.current;
    try {
      apply(await api.saveSettings(sent, settings), edits);
      return true;
    } catch {
      // A rejected write changes nothing server-side. Reload, and read the
      // conflict off the revision itself: the daemon bumps it on every
      // accepted write, so a different revision means someone saved meanwhile.
      await reload();
      if (revision.current !== null && revision.current !== sent) setConflict(true);
      else setSaveFailed(true);
      return false;
    } finally { setSaving(false); }
  }, [api, apply, reload]);

  /** Saves one switch at once. What else the form holds stays there, unsaved. */
  const saveNow = useCallback(async (change: Partial<BriefingSettings>): Promise<boolean> => {
    const saved = serverSettings.current;
    if (!saved || !draft) return false;
    const edits = Object.fromEntries(Object.entries(draft).filter(([key, value]) =>
      !(key in change) && JSON.stringify(value) !== JSON.stringify(saved[key as keyof BriefingSettings])));
    return save({ ...saved, ...change }, edits);
  }, [draft, save]);

  const runNow = useCallback(() => api.run(crypto.randomUUID()), [api]);

  /// A background refresh (following an event): state and revision follow the
  /// server, but the form draft only follows when it holds no unsaved edits.
  const refreshState = useCallback(async (): Promise<BriefingState | null> => {
    try {
      const value = await api.state();
      revision.current = value.revision;
      setState(value);
      const previous = serverSettings.current;
      serverSettings.current = value.settings;
      setDraft((current) => current !== null && JSON.stringify(current) === JSON.stringify(previous) ? value.settings : current);
      return value;
    } catch { return null; }
  }, [api]);
  const clearHistory = useCallback(async (): Promise<boolean> => {
    if (revision.current === null) return false;
    try {
      apply(await api.clearHistory(revision.current));
      return true;
    } catch { return false; }
  }, [api, apply]);
  const locations = useCallback((query: string): Promise<WeatherLocation[]> => api.locations(query), [api]);

  return {
    state, draft, setDraft,
    loadFailed, conflict, saveFailed, saving,
    reload, save, saveNow, runNow, refreshState, clearHistory, locations,
  };
}
