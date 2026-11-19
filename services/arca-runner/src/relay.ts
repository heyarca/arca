import type { MaxEventInput, MaxEventRow } from "./types.ts";

class RelayRequestError extends Error {
  readonly status: number;
  constructor(operation: string, status: number) {
    super(`${operation} failed (HTTP ${status})`);
    this.status = status;
  }
}

type RelayOptions = { backoffMs?: (attempt: number) => number };

export class Relay {
  private base: string;
  private token: string;
  private f: typeof fetch;
  private backoffMs: (attempt: number) => number;

  constructor(base: string, token: string, f: typeof fetch = fetch, opts: RelayOptions = {}) {
    const url = new URL(base);
    if (url.protocol !== "https:" || url.username || url.password || url.pathname !== "/" || url.search || url.hash) {
      throw new Error("ARCA_MAX_RELAY must be an HTTPS origin");
    }
    if (!token) throw new Error("Max runner token is missing");
    this.base = url.origin;
    this.token = token;
    this.f = f;
    this.backoffMs = opts.backoffMs ?? ((attempt) => Math.min(30_000, 1000 * 2 ** attempt));
  }

  private async request(path: string, body?: string): Promise<Response> {
    const method = body === undefined ? "GET" : "POST";
    const response = await this.f(`${this.base}${path}`, {
      method, body, redirect: "error", signal: AbortSignal.timeout(35_000),
      headers: { authorization: `Bearer ${this.token}`, "content-type": "application/json" },
    });
    if (!response.ok) throw new RelayRequestError(`${method} ${path.split("?")[0]}`, response.status);
    return response;
  }

  private async retry<T>(fn: () => Promise<T>): Promise<T> {
    for (let attempt = 0; ; attempt++) {
      try { return await fn(); }
      catch (error) {
        if (error instanceof RelayRequestError && error.status < 500 && error.status !== 408 && error.status !== 429) throw error;
        await new Promise((resolve) => setTimeout(resolve, this.backoffMs(attempt)));
      }
    }
  }

  async post(e: MaxEventInput): Promise<MaxEventRow> {
    const send = async () => {
      const { event } = await (await this.request("/api/arca/max/events", JSON.stringify(e))).json();
      if (!Number.isSafeInteger(event?.id) || event.id <= 0) throw new Error("Max relay did not confirm the requested event");
      if (event.kind !== e.kind || event.actor !== e.actor || event.clientId !== (e.clientId ?? null) || event.payload?.forId !== e.payload.forId) {
        throw new RelayRequestError("Max event receipt conflicts with the request", 409);
      }
      return event;
    };
    // Only API requests with an idempotency key may be repeated after an ambiguous network failure.
    return e.clientId ? this.retry(send) : send();
  }

  async poll(after: number, waitSec: number): Promise<MaxEventRow[]> {
    return this.retry(async () => {
      const { events } = await (await this.request(`/api/arca/max/events?after=${after}&wait=${waitSec}`)).json();
      if (!Array.isArray(events) || events.some((e, i) => !Number.isSafeInteger(e?.id) || e.id <= (i ? events[i - 1].id : after))) {
        throw new Error("Max relay returned unordered or malformed events");
      }
      return events;
    });
  }

  async heartbeat(caps: string[]): Promise<void> {
    await this.request("/api/arca/max/runners", JSON.stringify({ caps }));
  }
}

export async function* follow(relay: Pick<Relay, "poll">, startAfter: number): AsyncGenerator<MaxEventRow> {
  let after = startAfter;
  for (;;) {
    for (const event of await relay.poll(after, 25)) {
      yield event;
      after = event.id;
    }
  }
}
