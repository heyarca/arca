import { useCallback, useEffect, useRef, useState } from "react";
import type { DesktopData, SignInState } from "./contract";

export type SignInViewState = SignInState | { status: "loading" | "error" | "accountChanged" };

export function useSignIn(data: DesktopData) {
  const [state, setState] = useState<SignInViewState>({ status: "loading" });
  const request = useRef(0);
  const restoring = useRef<{ data: DesktopData; response: Promise<SignInState> } | null>(null);
  const run = useCallback(async (action: () => Promise<SignInState>) => {
    const id = ++request.current;
    try {
      const next = await action();
      if (id === request.current) setState(next);
    } catch (error) {
      const changed = typeof error === "object" && error !== null && "kind" in error && error.kind === "accountChanged";
      if (id === request.current) setState({ status: changed ? "accountChanged" : "error" });
    }
  }, []);

  useEffect(() => {
    if (restoring.current?.data !== data) restoring.current = { data, response: data.restoreSignIn() };
    const { response } = restoring.current;
    void run(() => response);
    return () => { request.current++; };
  }, [data, run]);

  useEffect(() => {
    if (state.status !== "waiting" && state.status !== "saving") return;
    const timer = window.setTimeout(() => { void run(() => data.pollSignIn()); }, 2_000);
    return () => window.clearTimeout(timer);
  }, [state, data, run]);

  return {
    state,
    start: () => {
      setState({ status: "starting" });
      return run(() => data.startSignIn());
    },
    check: () => run(() => data.checkSignIn()),
    signOut: () => {
      setState({ status: "loading" });
      return run(() => data.signOut());
    },
    cancel: () => {
      setState({ status: "cancelled" });
      return run(() => data.cancelSignIn());
    },
  };
}
