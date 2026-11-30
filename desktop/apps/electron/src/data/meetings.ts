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
    detail: (id) => client.json("GET", base + "/" + encodeURIComponent(id)),
    retry: (id) => client.json("POST", base + "/" + encodeURIComponent(id) + "/retry", choice()),
    import: (file) => client.upload(base + "/import?" + new URLSearchParams(Object.entries(choice())), file),
    automatic: async () => !(await client.json<{ disabled: boolean }>("GET", base + "/settings")).disabled,
    setAutomatic: async (enabled) =>
      !(await client.json<{ disabled: boolean }>("POST", base + "/settings", { disabled: !enabled }))
        .disabled,
  };
}
export function localCapture(client: DaemonClient, generation: () => number): RecordingData {
  const call = <T>(action: string) => client.json<T>("POST", "/v3/meetings/capture/" + action, choice());
  const listeners = new Set<(state: RecordingStatus) => void>();
  async function state(action: string) {
    const epoch = generation();
    const value = { ...(await call<Omit<RecordingStatus, "generation">>(action)), generation: epoch };
    if (epoch === generation()) for (const listen of listeners) listen(value);
    return value;
  }
  const finish = async (action: string) => {
    const id = await call<string>(action);
    await state("status");
    return id;
  };
  return {
    status: () => state("status"),
    start: () => state("start"),
    pause: () => state("pause"),
    resume: () => state("resume"),
    stop: () => finish("stop"),
    recover: () => finish("recover"),
    subscribe: async (listener) => {
      listeners.add(listener);
      let timer: ReturnType<typeof setTimeout>;
      const tick = async () => {
        try {
          await state("status");
        } catch {
          /* A stopped daemon may reconnect. */
        }
        if (listeners.has(listener)) timer = setTimeout(() => void tick(), 800);
      };
      timer = setTimeout(() => void tick(), 800);
      return () => {
        listeners.delete(listener);
        clearTimeout(timer);
      };
    },
  };
}
