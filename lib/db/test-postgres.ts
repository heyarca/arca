// Integration tests provision and connect only to a private Unix-socket-only cluster.
import { execFileSync } from "node:child_process";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { join } from "node:path";
import { drizzle } from "drizzle-orm/postgres-js";
import postgres from "postgres";
import * as schema from "./schema.ts";

export async function startTestPostgres() {
  // Keep the path short enough for Unix sockets on macOS and Linux.
  const root = mkdtempSync("/tmp/arca-pg-");
  const data = join(root, "data");
  const args = { env: { PATH: process.env.PATH, LC_ALL: "C", NODE_ENV: "test" }, encoding: "utf8" } as const;
  let started = false;
  const stop = () => {
    if (started) execFileSync("pg_ctl", ["-D", data, "-m", "fast", "-w", "stop"], args);
    rmSync(root, { recursive: true, force: true });
  };
  try {
    execFileSync("initdb", ["-D", data, "-A", "trust", "-U", "arca_test", "--no-locale", "-E", "UTF8"], args);
    execFileSync("pg_ctl", ["-D", data, "-l", join(root, "server.log"), "-o", `-h '' -k ${root}`, "-w", "start"], args);
    started = true;
  } catch (error) {
    stop();
    throw error;
  }
  const client = postgres({ host: root, port: 5432, database: "postgres", username: "arca_test", password: "unused-local-trust", ssl: false, max: 4, prepare: false, target_session_attrs: "read-write" });
  return {
    client,
    database: drizzle(client, { schema }),
    apply: (name: string) => client.unsafe(readFileSync(new URL(`../../drizzle/${name}.sql`, import.meta.url), "utf8")),
    close: async () => { try { await client.end(); } finally { stop(); } },
  };
}
