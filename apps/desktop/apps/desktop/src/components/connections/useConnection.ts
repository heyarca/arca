import { useCallback, useEffect, useReducer, useRef, useState } from "react";
import { first, LOOK_MS, step, WAIT_MS, type AppId, type ConnectionsData, type Verdict } from "../../data/connections";

export function signInLink(raw: string) {
  try {
    const u = new URL(raw);
    return u.protocol === "https:" && u.host === "connect.composio.dev" && !u.username && !u.password && u.pathname.startsWith("/link/");
  } catch { return false; }
}

export function useConnection(api: ConnectionsData, app: AppId, options: {
  openLink: (url: string) => Promise<void>;
  focusApp?: () => Promise<void>;
  onConnected?: () => void;
  onReady?: () => void;
}) {
  const [card, dispatch] = useReducer(step, first);
  const [busy, setBusy] = useState(false);
  const latest = useRef(options);
  latest.current = options;
  const run = useRef(0);
  const checking = useRef<number | null>(null);
  const attempt = useRef<string | undefined>(undefined);
  const deadline = useRef<ReturnType<typeof setTimeout> | undefined>(undefined);
  const end = useCallback((cancel = false) => {
    ++run.current;
    clearTimeout(deadline.current);
    if (cancel && attempt.current) void api.cancel?.(app, attempt.current).catch(() => {});
    attempt.current = undefined;
  }, [api, app]);

  const look = useCallback(async () => {
    const ticket = run.current;
    if (checking.current === ticket) return;
    checking.current = ticket;
    const client = attempt.current;
    let verdict: Verdict;
    try { verdict = await api.check(app, client); }
    catch { verdict = { toolkit: app, state: "failed", reason: "offline", otherAccounts: 0, canConnect: true }; }
    finally { if (checking.current === ticket) checking.current = null; }
    if (ticket !== run.current) return;
    dispatch({ type: "verdict", verdict });
    if (verdict.state === "connected") {
      end();
      latest.current.onReady?.();
      if (client) {
        void latest.current.focusApp?.().catch(() => {});
        latest.current.onConnected?.();
        window.dispatchEvent(new CustomEvent("arca-connections", { detail: { app, source: run } }));
      }
    } else if (client && (verdict.state === "attention" || verdict.reason === "signedOut" ||
      (verdict.state === "failed" && verdict.reason !== "offline" && verdict.reason !== "unavailable"))) end(true);
  }, [api, app, end]);

  useEffect(() => {
    dispatch({ type: "checking" });
    void look();
    const changed = (event: Event) => {
      const detail = (event as CustomEvent<{ app: AppId; source: unknown }>).detail;
      if (!attempt.current && detail?.source !== run && (!detail || detail.app === app)) { end(); void look(); }
    };
    window.addEventListener("arca-connections", changed);
    return () => { window.removeEventListener("arca-connections", changed); end(true); };
  }, [end, look]);
  useEffect(() => {
    if (card.phase !== "waiting" || busy) return;
    const again = () => { if (attempt.current) void look(); };
    window.addEventListener("focus", again);
    const timer = setInterval(again, LOOK_MS);
    return () => { window.removeEventListener("focus", again); clearInterval(timer); };
  }, [card.phase, busy, look]);

  const connect = async () => {
    if (attempt.current) return;
    end();
    const ticket = run.current;
    const client = crypto.randomUUID();
    attempt.current = client;
    dispatch({ type: "opened" });
    setBusy(true);
    deadline.current = setTimeout(() => {
      if (ticket !== run.current) return;
      end(true); setBusy(false); dispatch({ type: "timeout" });
    }, WAIT_MS);
    try {
      const { url, reason } = await api.connect(app, client);
      if (ticket !== run.current) return;
      if (reason) { dispatch({ type: "openFailed", reason }); end(true); return; }
      if (app === "MACCALENDAR") await api.allowMacCalendar?.();
      else if (url && signInLink(url)) await latest.current.openLink(url);
      else throw new Error("Invalid sign-in link");
      if (ticket === run.current && app === "MACCALENDAR") void look();
    } catch {
      if (ticket === run.current) { end(true); dispatch({ type: "openFailed", reason: "unavailable" }); }
    } finally { if (ticket === run.current || !attempt.current) setBusy(false); }
  };
  const cancel = () => { end(true); setBusy(false); dispatch({ type: "cancel" }); void look(); };
  const removed = () => { end(true); dispatch({ type: "removed" }); window.dispatchEvent(new CustomEvent("arca-connections", { detail: { app, source: run } })); };
  return { card, busy, connect, cancel, recheck: look, removed };
}
