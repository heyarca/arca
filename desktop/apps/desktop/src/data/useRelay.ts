import { useCallback, useEffect, useRef, useState } from "react";
import { attachRefusal } from "./contract";
import type { AttachState, DesktopData, Repository, Scoped } from "./contract";

export type AttachViewState = AttachState | { status: "loading" };

export function useRelay(data: DesktopData) {
  const [state, setState] = useState<AttachViewState>({ status: "loading" });
  const [busy, setBusy] = useState(false);
  const [generation, setGeneration] = useState(-1);
  const latest = useRef(-1);
  const request = useRef(0);

  const accept = useCallback((result: Scoped<unknown>) => {
    if (result.generation < latest.current) return false;
    if (result.generation > latest.current) {
      latest.current = result.generation;
      setGeneration(result.generation);
    }
    return true;
  }, []);

  const fail = useCallback((error: unknown) => {
    const reason = attachRefusal(error);
    setState(reason ? { status: "refused", reason } : { status: "error" });
  }, []);

  const execute = useCallback(async <T,>(
    action: () => Promise<Scoped<T>>,
    map: (value: T) => AttachViewState,
  ) => {
    const id = ++request.current;
    setBusy(true);
    try {
      const result = await action();
      if (id === request.current && accept(result)) setState(map(result.value));
    } catch (error) {
      if (id === request.current) fail(error);
    } finally {
      if (id === request.current) setBusy(false);
    }
  }, [accept, fail]);

  useEffect(() => {
    void execute(() => data.restoreRelay(), (connection) =>
      connection ? { status: "attached", connection } : { status: "needsAuthorization" },
    );
    return () => { request.current++; };
  }, [data, execute]);

  useEffect(() => {
    if (state.status !== "authorizing") return;
    const timer = window.setTimeout(async () => {
      const id = ++request.current;
      try {
        const result = await data.pollRelayAuthorization();
        if (id !== request.current || !accept(result)) return;
        if (result.value.kind === "pending") {
          setState({ status: "authorizing", authorization: {
            ...state.authorization, intervalSeconds: result.value.intervalSeconds,
          } });
        } else {
          const { account } = result.value;
          await execute(() => data.listRepositories(), (repositories) => ({ status: "choose", account, repositories }));
        }
      } catch (error) {
        if (id === request.current) fail(error);
      }
    }, state.authorization.intervalSeconds * 1_000);
    return () => window.clearTimeout(timer);
  }, [state, data, accept, execute, fail]);

  return {
    state, busy, generation, accept, fail,
    start: () => execute(() => data.startRelayAuthorization(), (authorization) => ({ status: "authorizing", authorization })),
    open: async () => {
      const id = request.current;
      try {
        await data.openRelayAuthorization();
      } catch (error) {
        if (id === request.current) fail(error);
      }
    },
    cancel: () => execute(() => data.cancelRelayAuthorization(), () => ({ status: "needsAuthorization" })),
    refresh: () => {
      if (state.status !== "choose") return;
      return execute(() => data.listRepositories(), (repositories) => ({ ...state, repositories }));
    },
    choose: (repository: Repository) => {
      if (state.status !== "choose") return;
      request.current++;
      setBusy(false);
      setState({ ...state, status: "confirm", repository });
    },
    back: () => {
      if (state.status !== "confirm") return;
      setState({ status: "choose", account: state.account, repositories: state.repositories });
    },
    confirm: () => {
      if (state.status !== "confirm") return;
      return execute(() => data.confirmRepository(state.account.login, state.repository.fullName), (connection) => ({ status: "attached", connection }));
    },
  };
}
