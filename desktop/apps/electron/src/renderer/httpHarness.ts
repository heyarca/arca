// HarnessData over the Harness v3 HTTP API. The renderer calls fetch against
// the main-process proxy (which forwards to the daemon's loopback endpoint and
// injects the bearer), so every path here is exactly the daemon's /v3 route
// and every failure carries the daemon's ErrorBody code.

import type {
  ApprovalRespondRequest,
  ApprovalSummary,
  EventsPage,
  HarnessData,
  RunListItem,
  RunSummary,
} from "@arca/desktop/src/data/harness";

export type HttpHarnessOptions = { baseUrl: string; fetchImpl?: typeof fetch };

type ErrorBody = { code: string; message: string };

// Thrown failures are plain ErrorBody objects, the same shape the native
// implementation surfaces, so screens keep using errorBodyOf/asErrorBody.
function withCode(code: string, message = ""): ErrorBody {
  return { code, message };
}

async function errorOf(response: Response): Promise<ErrorBody> {
  try {
    const body = (await response.json()) as Partial<ErrorBody>;
    if (typeof body.code === "string") {
      return { code: body.code, message: typeof body.message === "string" ? body.message : "" };
    }
  } catch {
    // A non-JSON error body keeps only the status-derived code.
  }
  return withCode(response.status >= 500 ? "internal" : "badRequest");
}

export function httpHarnessData({ baseUrl, fetchImpl = fetch }: HttpHarnessOptions): HarnessData {
  const url = (path: string): string => `${baseUrl}${path}`;

  async function request<T>(path: string, init?: RequestInit): Promise<T> {
    let response: Response;
    try {
      response = await fetchImpl(url(path), {
        ...init,
        headers: { accept: "application/json", ...init?.headers },
      });
    } catch {
      throw withCode("unavailable");
    }
    if (!response.ok) throw await errorOf(response);
    return (await response.json()) as T;
  }

  const jsonRequest = (path: string, method: string, body: unknown): Promise<Response> => {
    let response: Promise<Response>;
    try {
      response = fetchImpl(url(path), {
        method,
        headers: { "content-type": "application/json", accept: "application/json" },
        body: JSON.stringify(body),
      });
    } catch {
      throw withCode("unavailable");
    }
    return response;
  };

  const postForSummary = async (
    path: string,
    body: Record<string, unknown>,
  ): Promise<RunSummary> => {
    const response = await jsonRequest(path, "POST", body).catch(() => {
      throw withCode("unavailable");
    });
    if (!response.ok) throw await errorOf(response);
    return (await response.json()) as RunSummary;
  };

  return {
    listRuns: async () => {
      const list = await request<{ runs: RunListItem[] }>("/v3/runs");
      return list.runs;
    },
    createRun: (projectId, text, idempotencyKey) =>
      postForSummary("/v3/runs", { projectId, text, idempotencyKey }),
    getRun: (runId) => request<RunSummary>(`/v3/runs/${encodeURIComponent(runId)}`),
    subscribe: async (runId, lastEventId, onItem) => {
      const controller = new AbortController();
      void consumeRunStream({
        baseUrl,
        fetchImpl,
        path: `/v3/runs/${encodeURIComponent(runId)}/events`,
        lastEventId,
        signal: controller.signal,
        onItem,
      });
      return () => controller.abort();
    },
    postMessage: (runId, request_) =>
      postForSummary(`/v3/runs/${encodeURIComponent(runId)}/messages`, {
        text: request_.text,
        idempotencyKey: request_.idempotencyKey,
      }),
    stopRun: (runId, request_) =>
      postForSummary(`/v3/runs/${encodeURIComponent(runId)}/stop`, {
        idempotencyKey: request_.idempotencyKey,
      }),
    respondApproval: (approvalId, request) =>
      respondApproval({ baseUrl, fetchImpl, approvalId, request }),
  };

  async function respondApproval(args: {
    baseUrl: string;
    fetchImpl: typeof fetch;
    approvalId: string;
    request: ApprovalRespondRequest;
  }): Promise<ApprovalSummary> {
    const { approvalId, request } = args;
    return respond(approvalId, request);

    async function respond(id: string, body: ApprovalRespondRequest): Promise<ApprovalSummary> {
      const response = await jsonRequest(
        `/v3/approvals/${encodeURIComponent(id)}/respond`,
        "POST",
        { decision: body.decision, idempotencyKey: body.idempotencyKey },
      ).catch(() => {
        throw withCode("unavailable");
      });
      if (!response.ok) throw await errorOf(response);
      return (await response.json()) as ApprovalSummary;
    }
  }
}

type ConsumeRunStreamArgs = {
  baseUrl: string;
  fetchImpl: typeof fetch;
  path: string;
  lastEventId: number | null;
  signal: AbortSignal;
  onItem: (page: EventsPage) => void;
};

// Reads the run's SSE stream (GET /v3/runs/{id}/events): `run-event` frames
// carry one RunEvent, `snapshot` carries a whole EventsPage, and `end` closes
// the stream. A stream that stops without `end` is surfaced as unavailable so
// the run view retires exactly like it does for a native stream error.
async function consumeRunStream(args: ConsumeRunStreamArgs): Promise<void> {
  const { baseUrl, fetchImpl, path, lastEventId, signal, onItem } = args;
  const headers: Record<string, string> = { accept: "text/event-stream" };
  if (lastEventId !== null) headers["last-event-id"] = String(lastEventId);

  let response: Response;
  try {
    response = await fetchImpl(`${baseUrl}${path}`, { headers, signal });
  } catch {
    if (!signal.aborted) onItem({ type: "error", code: "unavailable" });
    return;
  }

  if (!response.ok || !response.body) {
    if (!signal.aborted) onItem({ type: "error", code: (await errorOf(response)).code });
    return;
  }

  let ended = false;
  try {
    for await (const frame of sseFrames(response.body, signal)) {
      const payload = frame.data;
      if (frame.event === "run-event") {
        onItem({ type: "events", events: [JSON.parse(payload)] });
      } else if (frame.event === "snapshot") {
        onItem(JSON.parse(payload) as EventsPage);
      } else if (frame.event === "end") {
        ended = true;
        break;
      }
      // Unknown event names are ignored for forward compatibility.
    }
  } catch {
    if (!signal.aborted && !ended) onItem({ type: "error", code: "unavailable" });
    return;
  }
  if (!signal.aborted && !ended) onItem({ type: "error", code: "unavailable" });
}

type SseFrame = { event: string; data: string; id: string | null };

// The minimal SSE framing the daemon emits: event/data/id fields separated by
// a blank line, `:` comment lines as keep-alives.
async function* sseFrames(
  body: ReadableStream<Uint8Array>,
  signal: AbortSignal,
): AsyncGenerator<SseFrame> {
  const decoder = new TextDecoder();
  const reader = body.getReader();
  let buffer = "";
  try {
    for (;;) {
      if (signal.aborted) return;
      const { done, value } = await reader.read();
      if (done) break;
      buffer += decoder.decode(value, { stream: true });
      let boundary = buffer.indexOf("\n\n");
      while (boundary !== -1) {
        const block = buffer.slice(0, boundary);
        buffer = buffer.slice(boundary + 2);
        const frame = parseFrame(block);
        if (frame) yield frame;
        boundary = buffer.indexOf("\n\n");
      }
    }
    const tail = parseFrame(buffer);
    if (tail) yield tail;
  } finally {
    reader.releaseLock();
  }
}

function parseFrame(block: string): SseFrame | null {
  let event = "message";
  let data = "";
  let id: string | null = null;
  for (const rawLine of block.split("\n")) {
    const line = rawLine.replace(/\r$/, "");
    if (line.startsWith(":")) continue;
    const field = /^([^:]+): ?(.*)$/.exec(line);
    if (!field) continue;
    const [, name, value] = field as unknown as [string, string, string];
    if (name === "event") event = value;
    else if (name === "data") data = data ? `${data}\n${value}` : value;
    else if (name === "id") id = value;
  }
  if (!data && event === "message") return null;
  return { event, data, id };
}
