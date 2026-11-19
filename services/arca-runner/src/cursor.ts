import { createHash, randomUUID } from "node:crypto";
import { readFileSync, renameSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { MaxEventRow } from "./types.ts";

export type Cursor = { read: () => number | null; save: (id: number) => void; retire: () => void };

/** A relink changes the server scope even when the origin and device token have not changed. */
export function scopedCursor(directory: string, base: string, scope: string): Cursor {
  const key = createHash("sha256").update(JSON.stringify([new URL(base).origin, scope])).digest("hex");
  const file = join(directory, `cursor-${key}.json`);
  return {
    read: () => {
      let raw: string;
      try { raw = readFileSync(file, "utf8"); }
      catch (error) {
        if ((error as NodeJS.ErrnoException).code === "ENOENT") return null;
        throw error;
      }
      const { after } = JSON.parse(raw);
      if (!Number.isSafeInteger(after) || after < 0) throw new Error("Invalid Max runner cursor");
      return after;
    },
    save: (after) => {
      const tmp = `${file}.${randomUUID()}.tmp`;
      try {
        writeFileSync(tmp, JSON.stringify({ after }), { mode: 0o600, flag: "wx" });
        renameSync(tmp, file);
      } finally {
        rmSync(tmp, { force: true });
      }
    },
    retire: () => rmSync(file, { force: true }),
  };
}

/** Rebuild status through the saved cursor, or through the server's discovery baseline for a new claim. */
export async function loadBacklog(
  poll: (after: number, wait: number) => Promise<MaxEventRow[]>,
  cursor: Cursor,
  baseline: number,
  remember: (event: MaxEventRow) => void,
): Promise<number> {
  const saved = cursor.read();
  const checkpoint = saved ?? baseline;
  let after = 0;
  while (after < checkpoint) {
    const page = await poll(after, 0);
    if (!page.length || page[0].id > checkpoint) break;
    for (const event of page) {
      if (event.id > checkpoint) break;
      remember(event);
      after = event.id;
    }
  }
  if (saved === null) cursor.save(checkpoint);
  return checkpoint;
}

export async function consume(
  events: AsyncIterable<MaxEventRow>, cursor: Cursor, handle: (event: MaxEventRow) => Promise<void>, remember: (event: MaxEventRow) => void,
): Promise<void> {
  for await (const event of events) {
    if (event.kind === "user_msg") await handle(event);
    cursor.save(event.id);
    remember(event);
  }
}
