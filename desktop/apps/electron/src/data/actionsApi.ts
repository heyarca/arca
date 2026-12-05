import type { ActionsApi } from "../../../desktop/src/data/actionsApi";

type Client = { json<T>(method: "GET" | "POST" | "PUT", path: string, body?: unknown): Promise<T> };

/** The Actions place's daemon routes: tracked asks, quick-add to-dos, promise state, kept promises and recaps. */
export function electronActions(daemon: () => Client): ActionsApi {
  const segment = encodeURIComponent;
  return {
    asks: () => daemon().json("GET", "/v3/chat/asks"),
    actOnAsk: async (threadId, askId, action) => {
      await daemon().json("POST", `/v3/chat/threads/${segment(threadId)}/asks/${segment(askId)}`, { action });
    },
    addTodo: async (input) => (await daemon().json<{ promise: never }>("POST", "/v3/brain/promises", input)).promise,
    changePromise: async (id, change) => (await daemon().json<{ promise: never }>("POST", `/v3/brain/promises/${segment(id)}/state`,
      change.action === "snooze" ? change : { action: change.action })).promise,
    kept: async (from, to) => (await daemon().json<{ kept: never[] }>("GET", `/v3/recaps/kept?from=${Math.floor(from)}&to=${Math.floor(to)}`)).kept,
    recaps: async () => (await daemon().json<{ recaps: never[] }>("GET", "/v3/recaps")).recaps,
    saveRecap: async (doc) => { await daemon().json("PUT", `/v3/recaps/${segment(doc.id)}`, doc); },
    recapLine: (input) => daemon().json("POST", "/v3/recaps/line", input),
  };
}
