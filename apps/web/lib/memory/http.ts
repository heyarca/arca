import { and, eq, lt, sql } from "drizzle-orm";
import type { ZodType } from "zod";
import { deviceIdFromRequest } from "@/lib/arca/device";
import { sessionFromRequest } from "@/lib/arca/session";
import { resolveOwner } from "@/lib/brain/owner";
import { db } from "@/lib/db/client";
import { devices, memoryKeys, memoryReads, users } from "@/lib/db/schema";
import type { DbTransaction as Tx } from "@/lib/db/lock";
import { masterKey, unseal } from "./seal";

export type Context = {
  tx: Tx;
  owner: string;
  device: string | null;
  master: Buffer;
  key: typeof memoryKeys.$inferSelect | undefined;
};

export function reject(status: number, error: string): never {
  throw Response.json({ error }, { status });
}

async function body(req: Request) {
  const limit = 1024 * 1024;
  if (Number(req.headers.get("content-length")) > limit) reject(413, "tooLarge");
  const reader = req.body?.getReader();
  if (!reader) return {};
  const chunks = [];
  let size = 0;
  for (;;) {
    const { done, value } = await reader.read();
    if (done) break;
    size += value.length;
    if (size > limit) {
      void reader.cancel();
      reject(413, "tooLarge");
    }
    chunks.push(value);
  }
  try {
    return JSON.parse(Buffer.concat(chunks).toString("utf8"));
  } catch {
    reject(400, "invalid");
  }
}

export function route<T>(schema: ZodType<T>, run: (ctx: Context, input: T) => Promise<Response>) {
  return async (req: Request) => {
    let response: Response;
    try {
      const master = masterKey();
      if (!master) reject(503, "unavailable");
      const owner = await resolveOwner(req);
      if (owner instanceof Response) throw owner;
      if (!owner.startsWith("user:")) reject(403, "accountRequired");
      const expected = req.headers.get("x-arca-expected-owner");
      if (expected !== null && owner !== "user:" + expected) reject(403, "accountChanged");
      let device = deviceIdFromRequest(req);
      const raw = req.method === "GET" ? Object.fromEntries(new URL(req.url).searchParams) : await body(req);
      const input = schema.safeParse(raw);
      if (!input.success) reject(400, "invalid");
      const database = db();
      if (!database) reject(503, "unavailable");
      response = await database.transaction(async (tx) => {
        // Even when off, enable, legacy export and erase must have a common lock.
        const [account] = await tx.select({ id: users.id }).from(users)
          .where(eq(users.id, owner.slice(5))).for("no key update");
        if (!account) reject(403, "accountRequired");
        if (device) {
          // A device can change accounts while waiting for the account lock.
          const [claim] = await tx.select({ userId: devices.userId }).from(devices)
            .where(eq(devices.id, device)).for("share");
          const userId = claim?.userId ?? (await sessionFromRequest(req))?.userId;
          if (userId !== account.id) reject(403, "accountChanged");
          // Beside a session, a device nobody linked says nothing about who holds it.
          if (!claim?.userId) device = null;
        }
        const [key] = await tx.select().from(memoryKeys).where(eq(memoryKeys.owner, owner)).for("update");
        return run({ tx, owner, device, master, key }, input.data);
      });
    } catch (error) {
      // Never return or log driver parameters, parser input or crypto errors.
      response = error instanceof Response ? error : Response.json({ error: "unavailable" }, { status: 503 });
    }
    response.headers.set("cache-control", "no-store");
    return response;
  };
}

export function openKey({ owner, key, master }: Context) {
  if (!key) reject(409, "off");
  return Buffer.from(unseal(master, [owner, key.epoch], key.wrappedKey), "base64");
}

export const cutoff = sql`clock_timestamp() - interval '90 days'`;

export async function audit({ tx, owner, key, device }: Context, why: "sync" | "phone" | "export", count: number) {
  // Asking and getting nothing is not a read. A Mac asks every few minutes.
  if (count === 0) return;
  const who = !device ? "web" : device === key?.writer ? "mac" : "device";
  await tx.delete(memoryReads).where(and(eq(memoryReads.owner, owner), lt(memoryReads.at, cutoff)));
  await tx.insert(memoryReads).values({ owner, who, why, count });
}
