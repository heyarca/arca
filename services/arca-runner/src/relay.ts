import type { MaxEventInput, MaxEventRow } from "./types.ts";

const SCOPE_HEADER = "x-arca-max-scope";
const SCOPE_FORMAT = /^v1\.[0-9a-f]{64}$/;
const PROOF_FORMAT = /^[A-Za-z0-9_-]{43}$/;

export class RelayScopeChanged extends Error {}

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
  private proof: string;
  private f: typeof fetch;
  private backoffMs: (attempt: number) => number;

  constructor(base: string, token: string, proof: string, f: typeof fetch = fetch, opts: RelayOptions = {}) {
    const url = new URL(base);
    if (url.protocol !== "https:" || url.username || url.password || url.pathname !== "/" || url.search || url.hash) {
      throw new Error("ARCA_MAX_RELAY must be an HTTPS origin");
    }
    if (!token) throw new Error("Max runner device token is missing");
    if (!PROOF_FORMAT.test(proof) || Buffer.from(proof, "base64url").toString("base64url") !== proof) {
      throw new Error("Max runner proof must be an independently provisioned 32-byte base64url value");
    }
    this.base = url.origin;
    this.token = token;
    this.proof = proof;
    this.f = f;
    this.backoffMs = opts.backoffMs ?? ((attempt) => Math.min(30_000, 1000 * 2 ** attempt));
  }

  private async request(path: string, scope: string | null, body?: string): Promise<Response> {
    if (scope !== null && !SCOPE_FORMAT.test(scope)) throw new RelayRequestError("Invalid runner scope", 400);
    const method = body === undefined ? "GET" : "POST";
    const response = await this.f(`${this.base}${path}`, {
      method, body, redirect: "error", signal: AbortSignal.timeout(35_000),
      headers: {
        authorization: `Bearer ${this.token}`, "content-type": "application/json",
        "x-arca-max-runner": "1",
        "x-arca-max-runner-proof": this.proof,
        ...(scope ? { [SCOPE_HEADER]: scope } : {}),
      },
    });
    if (scope && response.status === 412) throw new RelayScopeChanged("The device claim changed");
    if (!response.ok) throw new RelayRequestError(`${method} ${path.split("?")[0]}`, response.status);
    const receipt = response.headers.get(SCOPE_HEADER);
    if (receipt === null || !SCOPE_FORMAT.test(receipt) || (scope !== null && receipt !== scope)) {
      throw new RelayRequestError("Max relay returned no matching runner scope", 426);
    }
    return response;
  }

  private async retry<T>(fn: () => Promise<T>): Promise<T> {
    for (let attempt = 0; ; attempt++) {
      try { return await fn(); }
      catch (error) {
        if (error instanceof RelayScopeChanged || (error instanceof RelayRequestError && error.status < 500 && error.status !== 408 && error.status !== 429)) throw error;
        await new Promise((resolve) => setTimeout(resolve, this.backoffMs(attempt)));
      }
    }
  }

  async discoverScope(): Promise<{ scope: string; after: number }> {
    const response = await this.retry(() => this.request("/api/arca/max/events?after=0&wait=0", null));
    const { events, after } = await response.json();
    if (!Array.isArray(events) || events.length !== 0 || !Number.isSafeInteger(after) || after < 0) {
      throw new Error("Max runner discovery did not return an empty feed and a bootstrap cursor");
    }
    return { scope: response.headers.get(SCOPE_HEADER)!, after };
  }

  async post(scope: string, e: MaxEventInput): Promise<MaxEventRow> {
    const send = async () => {
      const { event } = await (await this.request("/api/arca/max/events", scope, JSON.stringify(e))).json();
      if (!Number.isSafeInteger(event?.id) || event.id <= 0) throw new Error("Max relay did not confirm the requested event");
      if (event.kind !== e.kind || event.actor !== e.actor || event.clientId !== (e.clientId ?? null) || event.payload?.forId !== e.payload.forId) {
        throw new RelayRequestError("Max event receipt conflicts with the request", 409);
      }
      return event;
    };
    // Only API requests with an idempotency key may be repeated after an ambiguous network failure.
    return e.clientId ? this.retry(send) : send();
  }

  async poll(scope: string, after: number, waitSec: number): Promise<MaxEventRow[]> {
    return this.retry(async () => {
      const { events } = await (await this.request(`/api/arca/max/events?after=${after}&wait=${waitSec}`, scope)).json();
      if (!Array.isArray(events) || events.some((e, i) => !Number.isSafeInteger(e?.id) || e.id <= (i ? events[i - 1].id : after))) {
        throw new Error("Max relay returned unordered or malformed events");
      }
      return events;
    });
  }

  async heartbeat(scope: string, caps: string[]): Promise<void> {
    await this.request("/api/arca/max/runners", scope, JSON.stringify({ caps }));
  }
}

export async function* follow(poll: (after: number, waitSec: number) => Promise<MaxEventRow[]>, startAfter: number): AsyncGenerator<MaxEventRow> {
  let after = startAfter;
  for (;;) {
    for (const event of await poll(after, 25)) {
      yield event;
      after = event.id;
    }
  }
}
