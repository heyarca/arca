import { readFileSync, renameSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import type { DesktopData, ThreadSearchHit } from "../../desktop/src/data/contract";
import { searchSessions } from "./sessionReader";

type Reader = NonNullable<DesktopData["agentSessions"]>;
const available = ["arca", "codex", "claude", "prime", "pickle"];

function selection(value: unknown): string[] {
  if (!Array.isArray(value) || value.some(item => !available.includes(item))) {
    throw new Error("Unknown session source");
  }
  return available.filter(item => value.includes(item));
}

// Stored with the private chat profile, never in a project or a provider's skill directory.
export function createAgentSessions(state: string, home: string, version: string,
  threads: (query: string) => Promise<ThreadSearchHit[]>): Reader {
  const file = join(state, "agent-session-sources.json");
  let sources: string[] = [];
  try { sources = selection(JSON.parse(readFileSync(file, "utf8"))); }
  catch { /* A missing or unreadable choice never grants access. */ }
  return {
    async status() { return { version, available: [...available], sources: [...sources] }; },
    async configure(value) {
      const next = selection(value);
      writeFileSync(file + ".tmp", JSON.stringify(next), { mode: 0o600 });
      renameSync(file + ".tmp", file);
      sources = next;
    },
    async search(query) {
      if (typeof query !== "string" || query.trim().length < 2 || query.length > 200) {
        throw new Error("Enter a search term of 2 to 200 characters");
      }
      const enabled = sources;
      const external = enabled.filter(id => id !== "arca");
      const term = query.trim();
      const [local, rows] = await Promise.all([
        enabled.includes("arca") ? threads(term) : [],
        external.length ? searchSessions(home, term, external) : [],
      ]);
      if (enabled !== sources) return [];
      const hits = local.filter(hit => (hit.source === "user" || hit.source === "assistant") &&
        typeof hit.snippet === "string" && hit.snippet.trim()).slice(0, 20).map(hit => ({
        source: "arca", title: "Arca · " + hit.threadId.slice(0, 8), excerpt: hit.snippet.slice(0, 800), date: "",
      }));
      return [...hits, ...rows].slice(0, 70);
    },
  };
}
