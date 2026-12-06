import { useCallback, useEffect, useRef, useState } from "react";
import type { StringKey } from "../strings/catalog";
import type { DesktopData, ProviderLoginState } from "./contract";

/** A sign-in that is still running: the code or link is on screen, or Arca is checking the result. */
export const loginActive = (state: ProviderLoginState | null | undefined): boolean =>
  !!state && (state.phase === "starting" || state.phase === "downloading" || state.phase === "waiting" || state.phase === "verifying");

export type ProviderErrorKind = "signedOut" | "expired" | "notInstalled" | "limit" | "network" | "other";

/** What a raw engine or CLI message means for the person: the fix is a button, not the English text. */
export function classifyProviderError(raw: string | undefined | null): ProviderErrorKind | null {
  const text = raw?.trim();
  if (!text) return null;
  // Never signed in: the normal first-run state, not an error. The button is the whole message.
  if (/not authenticated|run `[^`]*login`|not (logged|signed) in yet/i.test(text)) return "signedOut";
  if (/\b401\b|\b403\b|unauthori[sz]ed|authentication (failed|required|error)|not (logged|signed) in|log ?in again|sign in again|log out and sign in|refresh token|token (has )?(expired|been revoked)|revoked|invalid[_ ]grant|credentials? (expired|invalid)|session expired|login required/i.test(text)) return "expired";
  if (/not installed|command not found|ENOENT|no such file or directory|could not find .*(cli|binary)|executable not found/i.test(text)) return "notInstalled";
  if (/rate.?limit|\b429\b|usage limit|quota|too many requests|limit reached/i.test(text)) return "limit";
  if (/ENOTFOUND|ECONN|ETIMEDOUT|EAI_AGAIN|network|offline|fetch failed|socket hang up|getaddrinfo/i.test(text)) return "network";
  return "other";
}

const ERROR_KEYS: Record<ProviderErrorKind, StringKey> = {
  signedOut: "errProviderExpired", expired: "errProviderExpired", notInstalled: "errProviderNotInstalled", limit: "errProviderLimit", network: "errProviderNetwork", other: "errProviderOther",
};
export type FriendlyError = { kind: ProviderErrorKind; key: StringKey; raw: string };
/** The plain-language line for a provider message, with the original kept for "Details". Null: nothing wrong. */
export function friendlyProviderError(raw: string | undefined | null): FriendlyError | null {
  const kind = classifyProviderError(raw);
  return kind && kind !== "signedOut" ? { kind, key: ERROR_KEYS[kind], raw: raw!.trim() } : null;
}

export type ProviderLogin = {
  state: ProviderLoginState | null;
  /** The in-app sign-in is available on this host. */
  available: boolean;
  /** `home`: a second account's folder. */
  start(driver: string, home?: string): Promise<void>;
  cancel(): Promise<void>;
  submitCode(code: string): Promise<boolean>;
  /** Forgets a finished sign-in (cancelled, timed out, failed) once it has been read. */
  dismiss(): void;
};

const POLL_MS = 700;

/** The renderer end of the main process's sign-in: start it, poll its state while it runs. */
export function useProviderLogin(data: DesktopData, onFinished?: (state: ProviderLoginState) => void): ProviderLogin {
  const api = data.providerLogin;
  const [state, setState] = useState<ProviderLoginState | null>(null);
  const finished = useRef(onFinished);
  finished.current = onFinished;
  const reported = useRef("");
  const apply = useCallback((next: ProviderLoginState | null) => {
    setState(next);
    if (next && !loginActive(next) && reported.current !== `${next.id}:${next.phase}`) {
      reported.current = `${next.id}:${next.phase}`;
      finished.current?.(next);
    }
  }, []);
  // A sign-in that was already running (the window reloaded) is picked up, not started twice.
  useEffect(() => { void api?.state().then(next => { if (loginActive(next)) setState(current => current ?? next); }, () => undefined); }, [api]);
  const id = state && loginActive(state) ? state.id : null;
  useEffect(() => {
    if (id === null || id < 0 || !api) return;
    let current = true;
    const timer = setInterval(() => {
      void api.state().then(next => {
        if (!current) return;
        // The main process forgot it (an app restart): treat it as stopped, never as still waiting.
        if (!next || next.id !== id) apply(next && next.id !== id ? next : { id, driver: "", phase: "cancelled" });
        else apply(next);
      }, () => undefined);
    }, POLL_MS);
    return () => { current = false; clearInterval(timer); };
  }, [id, api, apply]);
  const start = useCallback(async (driver: string, home?: string) => {
    if (!api) return;
    setState({ id: -1, driver, phase: "starting" });
    try { apply(await (home === undefined ? api.start(driver) : api.start(driver, home))); } catch { apply({ id: -2, driver, phase: "failed", reason: "exited" }); }
  }, [api, apply]);
  const live = useRef(state);
  live.current = state;
  const cancel = useCallback(async () => { try { await api?.cancel(); } catch { /* the state poll shows what is left */ } const now = live.current; if (now && loginActive(now)) apply({ ...now, phase: "cancelled" }); }, [api, apply]);
  const submitCode = useCallback(async (code: string) => { try { return (await api?.submitCode(code)) ?? false; } catch { return false; } }, [api]);
  const dismiss = useCallback(() => setState(null), []);
  return { state, available: !!api, start, cancel, submitCode, dismiss };
}
