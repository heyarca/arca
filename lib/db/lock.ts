import { sql } from "drizzle-orm";

import type { db } from "@/lib/db/client";

type Database = NonNullable<ReturnType<typeof db>>;
export type DbTransaction = Parameters<Parameters<Database["transaction"]>[0]>[0];

export async function lockTransaction(tx: DbTransaction, key: string): Promise<void> {
  // Under READ COMMITTED, reads after this statement see changes committed by
  // whoever released the lock.
  await tx.execute(sql`select pg_advisory_xact_lock(hashtextextended(${key}, 0))`);
}

export async function withTransactionLock<T>(database: Database, key: string, fn: (tx: DbTransaction) => Promise<T>): Promise<T> {
  return database.transaction(async (tx) => {
    await lockTransaction(tx, key);
    return fn(tx);
  }, { isolationLevel: "read committed" });
}

export async function transactionNow(tx: DbTransaction): Promise<Date> {
  const [{ epoch_ms }] = await tx.execute<{ epoch_ms: number }>(sql`select extract(epoch from clock_timestamp())::float8 * 1000 as epoch_ms`);
  return new Date(epoch_ms);
}
