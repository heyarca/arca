// "Bring in my memory" over the private chat daemon (crates/arca-harnessd desktop_chat/memory_import).
// Every call is one fixed route; the daemon reads the files, this side only carries counts and names.

import type { ImportedDocument, MemoryImportData, SourceScan } from "../../../desktop/src/data/memoryImport";
import type { DaemonClient } from "./daemon";

export function electronMemoryImport(client: DaemonClient): MemoryImportData {
  return {
    scan: (source, ask) => client.json<SourceScan>("GET", `/v3/memory/import/scan?source=${source}${ask ? "&ask=1" : ""}`),
    status: () => client.json("GET", "/v3/memory/import"),
    start: sources => client.json("POST", "/v3/memory/import", sources ? { sources } : {}),
    cancel: () => client.json("POST", "/v3/memory/import/cancel", {}),
    slackConnectUrl: async () => (await client.json<{ url: string }>("POST", "/v3/memory/import/slack/connect", {})).url,
    search: async query => (await client.json<{ documents: ImportedDocument[] }>("GET", "/v3/memory/documents?q=" + encodeURIComponent(query))).documents,
  };
}
