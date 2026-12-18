import { useCallback, useEffect, useRef, useState } from "react";
import { errorKind } from "./contract";
import type { AccountIdentity, AttachState, DesktopData, DeviceAuthorization, Repository, Scoped } from "./contract";
import type { useSignIn } from "./useSignIn";

const needsAuthorization = { status: "needsAuthorization" } as const;
const refreshKinds = new Set(["stale", "invalidToken", "wrongAccount", "publicRepository", "repositoryUnavailable", "notAttached", "noProfile"]);

export function useRelay(data: DesktopData, signIn: ReturnType<typeof useSignIn>, identity: AccountIdentity) {
  const { relayScope, advanceRelay, relayGeneration } = signIn;
  const [view, setView] = useState<Scoped<AttachState> | null>(null);
  const [issue, setIssue] = useState<{ error: unknown } | null>(null);
  const [busy, setBusy] = useState(false);
  const request = useRef(0);
  const restored = useRef(false);
  const { userId, organizationId } = identity;

  const refreshScope = useCallback(async () => {
    const snapshot = await data.signInState();
    const account = snapshot.state.status === "linked" ? snapshot.state.identity : null;
    if (!account || account.userId !== userId || account.organizationId !== organizationId ||
        !advanceRelay(snapshot.relayGeneration, snapshot.relayConfigured)) throw { kind: "stale" };
    return snapshot.relayGeneration;
  }, [data, userId, organizationId, advanceRelay]);

  const fail = useCallback(async (error: unknown, current: () => boolean) => {
    if (!current()) return;
    const kind = errorKind(error);
    if (kind === "deviceFlowExpired" || kind === "deviceFlowDenied") {
      setView({ generation: relayGeneration(), value: needsAuthorization });
    }
    if (typeof kind === "string" && refreshKinds.has(kind)) {
      setView(null);
      try { await refreshScope(); } catch { /* Keep the original refusal visible. */ }
    }
    if (current()) setIssue({ error });
  }, [refreshScope, relayGeneration]);

  const execute = useCallback(async <T,>(
    action: (generation: number) => Promise<Scoped<T>>,
    map: (value: T) => AttachState,
    reread = false,
    showBusy = true,
  ) => {
    const id = ++request.current;
    const current = () => id === request.current;
    if (showBusy) setBusy(true);
    setIssue(null);
    try {
      const generation = reread ? await refreshScope() : relayGeneration();
      if (!current()) return false;
      const result = await action(generation);
      if (!current()) return false;
      if (!advanceRelay(result.generation)) throw { kind: "stale" };
      setView({ generation: result.generation, value: map(result.value) });
      return true;
    } catch (error) {
      await fail(error, current);
      return false;
    } finally {
      if (current() && showBusy) setBusy(false);
    }
  }, [advanceRelay, fail, refreshScope, relayGeneration]);

  const restore = useCallback(() => execute(data.restoreRelay, (connection) =>
    connection ? { status: "attached", connection } : needsAuthorization, true), [data, execute]);
  const configured = relayScope.configured;
  const restoreOnMount = configured && signIn.signOutRelayError === null;

  useEffect(() => {
    if (!restoreOnMount) return;
    let current = true;
    queueMicrotask(() => {
      if (!current || restored.current) return;
      restored.current = true;
      void restore();
    });
    return () => { current = false; request.current++; };
  }, [restoreOnMount, restore]);

  const state = view?.generation === relayScope.generation ? view.value : null;
  const authorizing = state?.status === "authorizing" ? state : null;
  const poll = useCallback((authorization: DeviceAuthorization, expectedGeneration: number) => {
    if (expectedGeneration !== relayGeneration()) return;
    return execute<AttachState>(async (generation) => {
      const result = await data.pollRelayAuthorization(generation);
      if (result.generation !== relayGeneration()) throw { kind: "stale" };
      if (result.value.kind === "pending") return { generation: result.generation, value: {
        status: "authorizing", authorization: { ...authorization, intervalSeconds: result.value.intervalSeconds },
      } };
      return { generation: result.generation, value: { status: "listing", account: result.value.account } };
    }, (next) => next, false, false);
  }, [data, execute, relayGeneration]);

  useEffect(() => {
    if (!authorizing || issue || busy) return;
    const timer = window.setTimeout(() => { void poll(authorizing.authorization, relayScope.generation); }, authorizing.authorization.intervalSeconds * 1_000);
    return () => window.clearTimeout(timer);
  }, [authorizing, issue, busy, poll, relayScope.generation]);

  const listing = state?.status === "listing" ? state : null;
  const loadRepositories = useCallback((account: Extract<AttachState, { status: "listing" }>["account"], generation: number) => {
    if (generation !== relayGeneration()) return;
    return execute(async () => {
      const result = await data.listRepositories();
      if (result.generation !== generation) throw { kind: "stale" };
      return result;
    }, (repositories) => ({ status: "choose", account, repositories }));
  }, [data, execute, relayGeneration]);

  useEffect(() => {
    if (listing) void loadRepositories(listing.account, relayScope.generation);
  }, [listing, loadRepositories, relayScope.generation]);

  const readFailure = useCallback((error: unknown) => {
    const kind = errorKind(error);
    if (typeof kind !== "string" || !refreshKinds.has(kind)) return false;
    const id = request.current;
    void fail(error, () => id === request.current);
    return true;
  }, [fail]);
  const accept = useCallback((generation: number) => generation === relayGeneration(), [relayGeneration]);

  return {
    state, issue: issue?.error ?? null, busy, generation: relayScope.generation, configured, accept, readFailure,
    stale: !state && !busy && (view !== null || signIn.signOutRelayError !== null),
    start: () => execute(data.startRelayAuthorization, (authorization) => ({ status: "authorizing", authorization }), issue !== null || !state),
    open: async () => {
      if (!authorizing || !accept(relayScope.generation)) return;
      try { await data.openMarkdownLink(authorizing.authorization.verificationUrl); }
      catch (error) { setIssue({ error }); }
    },
    restore,
    resumePoll: () => { if (authorizing) void poll(authorizing.authorization, relayScope.generation); },
    cancel: () => {
      if (!authorizing || !accept(relayScope.generation)) return;
      return execute(data.cancelRelayAuthorization, () => needsAuthorization);
    },
    disconnect: () => {
      if (state?.status !== "attached" || !accept(relayScope.generation)) return;
      return execute(data.disconnectRelay, () => needsAuthorization);
    },
    refresh: () => {
      if (state?.status !== "choose" && state?.status !== "listing") return;
      return loadRepositories(state.account, relayScope.generation);
    },
    choose: (repository: Repository) => {
      if (state?.status !== "choose" || !accept(relayScope.generation)) return;
      setView({ generation: relayScope.generation, value: { ...state, status: "confirm", repository } });
    },
    back: () => {
      if (state?.status !== "confirm" || !accept(relayScope.generation)) return;
      setView({ generation: relayScope.generation, value: { status: "choose", account: state.account, repositories: state.repositories } });
    },
    confirm: () => {
      if (state?.status !== "confirm" || !accept(relayScope.generation)) return;
      return execute((generation) => data.confirmRepository(generation, state.account.login, state.repository.fullName),
        (connection) => ({ status: "attached", connection }));
    },
  };
}
