import { useCallback, useEffect, useRef, useState } from "react";
import type { DesktopData, SignInState } from "./contract";

type SignInIssue = "error" | "accountChanged" | "openBrowser" | "retrySignOut" | "signOutWhileSaving";
export type SignInViewState = SignInState | { status: "loading" | SignInIssue };
type Linked = Extract<SignInState, { status: "linked" }>;

function sameOwner(left: Linked, right: SignInState) {
  return right.status === "linked" && left.identity.userId === right.identity.userId &&
    left.identity.organizationId === right.identity.organizationId && left.identity.email === right.identity.email;
}

function signInIssue(error: unknown): SignInIssue {
  if (typeof error !== "object" || !error || !("kind" in error)) return "error";
  if (error.kind === "signOut") return "retrySignOut";
  if (error.kind === "openBrowser") return "openBrowser";
  if (error.kind === "arca" && "error" in error) {
    const cause = error.error;
    if (typeof cause === "object" && cause && "kind" in cause) {
      if (cause.kind === "accountChanged") return "accountChanged";
      if (cause.kind === "signOutWhileSaving") return "signOutWhileSaving";
    }
  }
  return "error";
}

export function useSignIn(data: DesktopData) {
  const [state, setState] = useState<SignInViewState>({ status: "loading" });
  const [checkFailed, setCheckFailed] = useState(false);
  const [signOutRelayError, setSignOutRelayError] = useState<{ error: unknown } | null>(null);
  const [relayScope, setRelayScope] = useState({ generation: -1, configured: false });
  const relayScopeRef = useRef(relayScope);
  const lastLinked = useRef<Linked | null>(null);
  const commands = useRef(0);
  const reads = useRef(0);
  const signingOut = useRef(false);

  const advanceRelay = useCallback((generation: number, configured = relayScopeRef.current.configured) => {
    const current = relayScopeRef.current;
    if (generation < current.generation) return false;
    if (generation !== current.generation || configured !== current.configured) {
      const next = { generation, configured };
      relayScopeRef.current = next;
      setRelayScope(next);
    }
    return true;
  }, []);
  const relayGeneration = useCallback(() => relayScopeRef.current.generation, []);

  const present = useCallback((state: SignInState | undefined, error: unknown) => {
    const relayFailure = typeof error === "object" && error && "kind" in error && error.kind === "signOutRelay";
    if (signingOut.current && state?.status === "linked" && !relayFailure) return;
    const linked = state?.status === "linked" ? state : state === undefined ? lastLinked.current : null;
    if (relayFailure && linked) {
      setState(linked);
      setSignOutRelayError({ error: "error" in error ? error.error : null });
      setCheckFailed(false);
      return;
    }
    setSignOutRelayError(null);
    lastLinked.current = state?.status === "linked" ? state : null;
    if (error == null && state) {
      setState(state);
      setCheckFailed(false);
      return;
    }
    const issue = signInIssue(error);
    const waiting = issue === "error" && state?.status === "waiting";
    setState(waiting ? state : { status: issue });
    setCheckFailed(waiting);
  }, []);

  useEffect(() => {
    let current = true;
    let unsubscribe: (() => void) | undefined;

    async function refresh() {
      if (!current) return;
      const read = ++reads.current;
      const command = commands.current;
      const isCurrent = () => current && read === reads.current && command === commands.current;
      try {
        const snapshot = await data.signInState();
        if (isCurrent() && advanceRelay(snapshot.relayGeneration, snapshot.relayConfigured)) present(snapshot.state, snapshot.error);
      } catch (error) {
        if (isCurrent()) present(undefined, error);
      }
    }

    void data.subscribeSignIn((snapshot) => {
      if (!current || !advanceRelay(snapshot.relayGeneration, snapshot.relayConfigured)) return;
      const accountChanged = snapshot.error?.kind === "arca" && snapshot.error.error.kind === "accountChanged";
      const previous = lastLinked.current;
      if (accountChanged || (previous && !sameOwner(previous, snapshot.state))) {
        lastLinked.current = null;
        setSignOutRelayError(null);
        setCheckFailed(false);
        setState({ status: accountChanged ? "accountChanged" : "loading" });
      }
      // An event invalidates the old view; only a current read populates a replacement.
      void refresh();
    }).then((unlisten) => {
      if (!current) { unlisten(); return; }
      unsubscribe = unlisten;
      void refresh();
    }, (error: unknown) => { if (current) present(undefined, error); });

    return () => {
      current = false;
      commands.current++;
      signingOut.current = false;
      unsubscribe?.();
    };
  }, [data, present, advanceRelay]);

  async function run(action: () => Promise<SignInState>, interim?: SignInViewState, signOut = false) {
    const command = ++commands.current;
    const observed = reads.current;
    signingOut.current = signOut;
    if (interim) setState(interim);
    setCheckFailed(false);
    try {
      const next = await action();
      if (command !== commands.current) return;
      signingOut.current = false;
      if (observed === reads.current) present(next, null);
    } catch (error) {
      if (command !== commands.current) return;
      signingOut.current = false;
      if (observed === reads.current) present(undefined, error);
    }
  }

  return {
    state, checkFailed, signOutRelayError, relayScope, advanceRelay, relayGeneration,
    start: () => run(data.startSignIn, { status: "starting" }),
    check: () => run(data.checkSignIn),
    signOut: () => run(data.signOut, { status: "loading" }, true),
    cancel: () => run(data.cancelSignIn, { status: "cancelled" }),
  };
}
