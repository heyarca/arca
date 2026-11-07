import type { MaxEventInput, MaxEventRow } from "./types.ts";

export class Relay {
  private base: string; private token: string; private f: typeof fetch; readonly opts: { backoffMs?: (attempt: number) => number };
  constructor(base: string, token: string, f: typeof fetch = fetch, opts: { backoffMs?: (attempt: number) => number } = {}) {
    this.base = base; this.token = token; this.f = f; this.opts = opts;
  }
  private h() { return { authorization: `Bearer ${this.token}`, "content-type": "application/json" }; }
  async post(e: MaxEventInput): Promise<MaxEventRow> {
    const r = await this.f(`${this.base}/api/arca/max/events`, { method: "POST", headers: this.h(), body: JSON.stringify(e) });
    if (!r.ok) throw new Error(`post ${r.status}: ${await r.text()}`);
    return (await r.json()).event;
  }
  async poll(after: number, waitSec: number): Promise<MaxEventRow[]> {
    const r = await this.f(`${this.base}/api/arca/max/events?after=${after}&wait=${waitSec}`, { headers: this.h() });
    if (!r.ok) throw new Error(`poll ${r.status}`);
    return (await r.json()).events;
  }
  async heartbeat(caps: string[]): Promise<void> {
    await this.f(`${this.base}/api/arca/max/runners`, { method: "POST", headers: this.h(), body: JSON.stringify({ caps }) });
  }
}

export async function* follow(relay: Relay, startAfter: number): AsyncGenerator<MaxEventRow> {
  let after = startAfter, attempt = 0;
  const backoff = relay.opts.backoffMs ?? ((a: number) => Math.min(30_000, 1000 * 2 ** a));
  for (;;) {
    try {
      const events = await relay.poll(after, 25);
      attempt = 0;
      for (const e of events) { after = Math.max(after, e.id); yield e; }
    } catch {
      await new Promise((r) => setTimeout(r, backoff(attempt++)));
    }
  }
}
