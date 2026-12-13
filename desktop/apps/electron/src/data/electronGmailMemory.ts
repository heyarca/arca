import type { GmailMemoryData, GmailSummary, SavedGmailRow } from "../../../desktop/src/data/gmailMemory";
import type { DaemonClient } from "./daemon";

const BASE = "/v3/memory/gmail";
export function electronGmailMemory(client: DaemonClient): GmailMemoryData {
  return {
    status: () => client.json("GET", BASE),
    preview: scope => client.json("POST", `${BASE}/preview`, { scope }),
    cancel: async ticket => { await client.json("POST", `${BASE}/cancel`, { ticket }); },
    import: async (ticket, selected) => (await client.json<{ saved: SavedGmailRow[] }>("POST", `${BASE}/import`, { ticket, selected })).saved,
    analyze: async (scope, model, selected) => (await client.json<{ summaries: GmailSummary[] }>("POST", `${BASE}/analyze`, { scope, model, selected })).summaries,
    remove: () => client.json("POST", `${BASE}/remove`, {}),
  };
}
