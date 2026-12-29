import { useCallback, useEffect, useReducer, useRef, useState } from "react";
import { first, LOOK_MS, step, WAIT_MS, type AppId, type Card, type ConnectionsData, type Event, type Reason } from "../../data/connections";

/**
 * One app's card: reads where it stands once, opens the sign-in page on request, then looks again
 * (every few seconds, and whenever the window comes back) until a read works or the wait is over.
 * `onConnected` fires once, when the card goes from waiting to connected in this window.
 */
export function useConnection(api: ConnectionsData, app: AppId, options: {
  openLink: (url: string) => Promise<void>;
  /** Brings Arca forward when the page in the browser has finished. */
  focusApp?: () => Promise<void>;
  onConnected?: () => void;
}) {
  const [card, dispatch] = useReducer((current: Card, event: Event) => step(current, event), first);
  const [busy, setBusy] = useState(false);
  const live = useRef(true);
  const wait = useRef<{ since: number } | null>(null);
  const latest = useRef(options);
  latest.current = options;
  const cardRef = useRef(card);
  cardRef.current = card;

  useEffect(() => { live.current = true; return () => { live.current = false; }; }, []);

  const look = useCallback(async () => {
    try {
      const verdict = await api.check(app);
      if (!live.current) return;
      const waiting = cardRef.current.phase === "waiting";
      dispatch({ type: "verdict", verdict });
      if (waiting && verdict.state === "connected") {
        wait.current = null;
        void latest.current.focusApp?.().catch(() => undefined);
        latest.current.onConnected?.();
      }
    } catch {
      if (live.current) dispatch({ type: "verdict", verdict: { toolkit: app, state: "failed", reason: "offline", otherAccounts: 0, canConnect: false } });
    }
  }, [api, app]);

  useEffect(() => { dispatch({ type: "checking" }); void look(); }, [look]);

  const waiting = card.phase === "waiting";
  useEffect(() => {
    if (!waiting) return;
    const again = () => void look();
    window.addEventListener("focus", again);
    const timer = setInterval(() => {
      if (wait.current && Date.now() - wait.current.since > WAIT_MS) { wait.current = null; dispatch({ type: "timeout" }); return; }
      again();
    }, LOOK_MS);
    return () => { window.removeEventListener("focus", again); clearInterval(timer); };
  }, [waiting, look]);

  const fail = (reason: Reason) => dispatch({ type: "openFailed", reason });
  const connect = useCallback(async () => {
    if (busy) return;
    setBusy(true);
    try {
      const { url, reason } = await api.connect(app);
      if (!live.current) return;
      if (!url) { fail(reason ?? "unavailable"); return; }
      await latest.current.openLink(url);
      if (!live.current) return;
      wait.current = { since: Date.now() };
      dispatch({ type: "opened" });
    } catch { if (live.current) fail("unavailable"); } finally { if (live.current) setBusy(false); }
  }, [api, app, busy]);

  const cancel = useCallback(() => { wait.current = null; dispatch({ type: "cancel" }); void look(); }, [look]);
  const removed = useCallback(() => dispatch({ type: "removed" }), []);
  const allowMac = useCallback(async () => {
    setBusy(true);
    try { await api.allowMacCalendar?.(); } catch { /* the next look shows what macOS decided */ }
    if (live.current) { setBusy(false); void look(); }
  }, [api, look]);

  return { card, busy, connect, cancel, recheck: look, removed, allowMac };
}
