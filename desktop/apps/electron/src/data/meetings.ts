import type { RecordingData, RecordingStatus } from "../../../desktop/src/data/recording";
import type { LocalMeetings } from "../../../desktop/src/data/localMeetings";
import type { DaemonClient } from "./daemon";

function choice() {
  const today = new Date();
  const result = {
    date: [
      today.getFullYear(),
      String(today.getMonth() + 1).padStart(2, "0"),
      String(today.getDate()).padStart(2, "0"),
    ].join("-"),
    timezone: Intl.DateTimeFormat().resolvedOptions().timeZone,
  };
  try {
    const selected: unknown = JSON.parse(localStorage.getItem("arcaThreadModel:new") ?? "null");
    if (
      selected &&
      typeof selected === "object" &&
      "provider" in selected &&
      typeof selected.provider === "string" &&
      "model" in selected &&
      typeof selected.model === "string"
    )
      return { ...result, provider: selected.provider, model: selected.model };
  } catch {
    /* A missing preference uses the engine's signed-in subscription. */
  }
  return result;
}
export function localMeetings(client: DaemonClient): LocalMeetings {
  const base = "/v3/meetings";
  return {
    list: () => client.json("GET", base),
    library: (query) => client.json("GET", base + "/library" + (query ? "?" + new URLSearchParams({ q: query }) : "")),
    recent: () => client.json("GET", base + "/recent"),
    detail: (id) => client.json("GET", base + "/" + encodeURIComponent(id)),
    retry: (id) => client.json("POST", base + "/" + encodeURIComponent(id) + "/retry", choice()),
    import: (file) => client.upload(base + "/import?" + new URLSearchParams(Object.entries(choice())), file),
    automatic: async () => !(await client.json<{ disabled: boolean }>("GET", base + "/settings")).disabled,
    setAutomatic: async (enabled) =>
      !(await client.json<{ disabled: boolean }>("POST", base + "/settings", { disabled: !enabled }))
        .disabled,
  };
}
export function localCapture(client: DaemonClient, generation: () => number, microphoneAccess?: () => Promise<boolean>): RecordingData {
  const call = <T>(action: string) => client.json<T>("POST", "/v3/meetings/capture/" + action, action === "status" ? {} : choice());
  const listeners = new Set<(state: RecordingStatus) => void>();
  let timer: ReturnType<typeof setTimeout> | undefined;
  let idle = true;
  function schedule(immediate = false) {
    clearTimeout(timer);
    if (!listeners.size || globalThis.document?.hidden) return;
    timer = setTimeout(() => {
      void state("status").catch(() => schedule());
    }, immediate ? 0 : idle ? 4000 : 800);
  }
  const onVisibility = () => schedule(true);
  async function state(action: string) {
    const epoch = generation();
    const value = { ...(await call<Omit<RecordingStatus, "generation">>(action)), generation: epoch };
    if (epoch === generation()) {
      idle = value.phase === "idle";
      for (const listen of listeners) listen(value);
    }
    schedule();
    return value;
  }
  const finish = async (action: string) => {
    const id = await call<string>(action);
    await state("status");
    return id;
  };
  return {
    status: () => state("status"),
    start: async () => {
      // macOS only shows the permission prompt to this app, not to the daemon that records.
      if (microphoneAccess && !(await microphoneAccess())) throw { kind: "microphoneDenied" };
      try { return await state("start"); }
      catch (error) {
        if (error && typeof error === "object" && "message" in error && error.message === "microphone could not start") {
          throw { kind: "microphoneDenied" };
        }
        throw error;
      }
    },
    pause: () => state("pause"),
    resume: () => state("resume"),
    stop: () => finish("stop"),
    recover: () => finish("recover"),
    subscribe: async (listener) => {
      listeners.add(listener);
      if (listeners.size === 1) {
        globalThis.document?.addEventListener("visibilitychange", onVisibility);
        schedule();
      }
      return () => {
        listeners.delete(listener);
        if (!listeners.size) {
          clearTimeout(timer);
          globalThis.document?.removeEventListener("visibilitychange", onVisibility);
        }
      };
    },
  };
}
