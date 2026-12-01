import { useCallback, useEffect, useRef, useState } from "react";
import type { BriefingRun, BriefingSettings, BriefingState, DesktopData, WeatherLocation } from "./contract";

/** The daemon's reserved read-only thread; also the chat-event thread id. */
export const BRIEFING_THREAD_ID = "arca-briefings";

export type BriefingsApi = NonNullable<DesktopData["briefings"]>;

/** A run the user asked for by hand; the id comes from the first request and a retry reuses it. */
export function briefingCommandId(): string {
  return crypto.randomUUID();
}

/// Stable reason codes -> string keys. Unknown codes stay technical
/// identifiers: the UI shows them verbatim rather than inventing prose.
const REASONS = {
  "no-provider": "briefingReasonNoProvider",
  "toolless-unsupported": "briefingReasonUnsupported",
  "empty-reply": "briefingReasonEmpty",
  "no-content": "briefingReasonNoContent",
  "settings-changed": "briefingReasonSettingsChanged",
  disabled: "briefingReasonDisabled",
  "missed-window": "briefingReasonMissed",
  "budget-exhausted": "briefingReasonBudget",
  "busy-deferred": "briefingReasonDeferred",
  "update-reserved": "briefingReasonUpdating",
  stale: "briefingReasonStale",
  timeout: "briefingReasonTimeout",
  "too-large": "briefingReasonTooLarge",
  "content-type": "briefingReasonContentType",
  tls: "briefingReasonTls",
  "dns-failed": "briefingReasonDns",
  "dns-private": "briefingReasonDns",
} as const satisfies Record<string, import("../strings/catalog").StringKey>;

/** A source status (`status-503`) or a validation rule (`validation:citation`). */
const REASON_PREFIXES: [string, import("../strings/catalog").StringKey][] = [
  ["status-", "briefingReasonSourceStatus"],
  ["validation:", "briefingReasonValidation"],
];

export function briefingReasonKey(reason: string): import("../strings/catalog").StringKey | null {
  if (reason in REASONS) return REASONS[reason as keyof typeof REASONS];
  for (const [prefix, key] of REASON_PREFIXES) if (reason.startsWith(prefix)) return key;
  return null;
}

/// One-line status for a run: localized when the reason is known, otherwise the
/// raw technical code. `undefined` for delivered runs (they have a reason to show).
export function briefingReasonText(run: BriefingRun, t: (key: import("../strings/catalog").StringKey) => string): string | null {
  if (!run.reason) return null;
  const key = briefingReasonKey(run.reason);
  return key ? t(key).replace("{code}", run.reason) : run.reason;
}

export const briefingStatusKeys = {
  queued: "briefingStatusQueued", collecting: "briefingStatusCollecting", generating: "briefingStatusGenerating",
  delivered: "briefingStatusDelivered", suppressed: "briefingStatusSuppressed", failed: "briefingStatusFailed",
} as const;
export const briefingKindKeys = { morning: "briefingRunMorning", deadline: "briefingRunDeadline", manual: "briefingRunManual" } as const;

export function briefingStatusKey(status: BriefingRun["status"]): import("../strings/catalog").StringKey {
  return briefingStatusKeys[status];
}

/** HH:mm wall time as the settings contract defines it. */
export function isHhMm(value: string): boolean {
  return /^([01]\d|2[0-3]):[0-5]\d$/.test(value);
}

const DEFAULT_SETTINGS: BriefingSettings = {
  enabled: false, consentToModelProcessing: false, language: "en", timezone: "UTC",
  morningTime: "08:00", quietStart: "22:00", quietEnd: "07:00",
  deadlineNudges: true, notifications: true, interests: "", displayName: "",
  weather: null, sources: [],
};

export function thisMacTimezone(): string {
  try { return Intl.DateTimeFormat().resolvedOptions().timeZone || DEFAULT_SETTINGS.timezone; }
  catch { return DEFAULT_SETTINGS.timezone; }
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
  const revisionOf = (value: BriefingState) => { revision.current = value.revision; };

  const apply = useCallback((value: BriefingState) => {
    revisionOf(value);
    setState(value);
    setDraft(value.settings);
  }, []);

  const reload = useCallback(async () => {
    try {
      apply(await api.state());
      setLoadFailed(false);
    } catch { setLoadFailed(true); }
  }, [api, apply]);

  useEffect(() => { void reload(); }, [reload]);

  const save = useCallback(async (settings: BriefingSettings): Promise<boolean> => {
    if (revision.current === null) return false;
    setSaving(true);
    setConflict(false);
    setSaveFailed(false);
    const sent = revision.current;
    try {
      apply(await api.saveSettings(sent, settings));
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

  const runNow = useCallback(() => api.run(briefingCommandId()), [api]);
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
    reload, save, runNow, clearHistory, locations,
  };
}
