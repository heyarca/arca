import { Coordinator } from "./coordinator.ts";
import { consume, loadBacklog, type Cursor } from "./cursor.ts";
import { follow, Relay, RelayScopeChanged } from "./relay.ts";
import { statusEvent, type StatusEvent } from "./status.ts";
import type { MaxEventRow } from "./types.ts";

const MAX_STATUS_HISTORY = 2000;

export async function runPairedRelay(relay: Relay, cursorFor: (scope: string) => Cursor): Promise<void> {
  for (;;) {
    const { scope, after } = await relay.discoverScope();
    const cursor = cursorFor(scope);
    try {
      await runClaim(relay, scope, cursor, after);
    } catch (error) {
      if (!(error instanceof RelayScopeChanged)) throw error;
      cursor.retire();
    }
  }
}

async function runClaim(relay: Relay, scope: string, cursor: Cursor, baseline: number): Promise<void> {
  const history: StatusEvent[] = [];
  const remember = (event: MaxEventRow) => {
    const status = statusEvent(event);
    if (!status) return;
    history.push(status);
    if (history.length > MAX_STATUS_HISTORY) history.shift();
  };
  const poll = (after: number, wait: number) => relay.poll(scope, after, wait);
  const after = await loadBacklog(poll, cursor, baseline, remember);
  const coordinator = new Coordinator({ scope, post: (event) => relay.post(scope, event), history: () => history });
  await relay.heartbeat(scope, ["mac"]);
  const timer = setInterval(() => {
    void relay.heartbeat(scope, ["mac"]).catch((error: Error) => console.error(error.message));
  }, 20_000);
  try {
    await consume(follow(poll, after), cursor, (event) => coordinator.handle(event), remember);
  } finally {
    clearInterval(timer);
  }
}
