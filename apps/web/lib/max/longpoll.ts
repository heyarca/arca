export async function longPoll<T>(fetch: () => Promise<T[]>, opts: { waitMs: number; stepMs: number; now?: () => number; sleep?: (ms: number) => Promise<void> }): Promise<T[]> {
  const now = opts.now ?? Date.now;
  const sleep = opts.sleep ?? ((ms: number) => new Promise<void>((r) => setTimeout(r, ms)));
  const end = now() + opts.waitMs;
  for (;;) {
    const rows = await fetch();
    if (rows.length || now() >= end) return rows;
    await sleep(opts.stepMs);
  }
}
