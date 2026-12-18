// "Bring in my memory": what the Mac already holds (Obsidian, Google Drive, Apple Notes, what coding
// agents remember, Slack), shown as a checklist, then imported into the local Brain. The daemon does
// the reading (crates/arca-harnessd desktop_chat/memory_import); the screen only gets counts and names.

export type ImportSourceId = "obsidian" | "drive" | "notes" | "agents" | "slack";
export const IMPORT_SOURCES: ImportSourceId[] = ["obsidian", "drive", "notes", "agents", "slack"];

/** `ready` has something to import; `ask` is Apple Notes before macOS was asked; `connect` is Slack not yet linked. */
export type SourceState = "ready" | "empty" | "ask" | "denied" | "connect" | "unavailable";

export type SourceScan = {
  id: ImportSourceId;
  state: SourceState;
  count: number | null;
  bytes: number | null;
  /** Vault names, Drive accounts. */
  labels: string[];
  truncated: boolean;
  /** Drive files that exist only in the cloud and are skipped. */
  cloudOnly: number;
};

export type ImportState = "idle" | "scanning" | "indexing" | "extracting" | "paused" | "done" | "canceled";

export type ImportStatus = {
  state: ImportState;
  sources: ImportSourceId[];
  current: ImportSourceId | null;
  total: number;
  indexed: number;
  skipped: number;
  unreadable: number;
  extracted: number;
  /** Indexed documents not yet read for people and projects. */
  remaining: number;
  /** `ai` when no signed-in AI could read the documents. */
  error: "ai" | null;
  notices: { source: ImportSourceId; reason: "denied" | "unavailable" | "slack" }[];
  startedAt: number;
};

export type ImportedDocument = {
  eventId: string;
  source: ImportSourceId | "gmail";
  title: string;
  path: string;
  modifiedAt: number;
  snippet: string;
};

export interface MemoryImportData {
  /** One source at a time, so a slow one never holds the others back. `ask` lets macOS show its permission dialog. */
  scan(source: ImportSourceId, ask?: boolean): Promise<SourceScan>;
  status(): Promise<ImportStatus>;
  /** Starts the chosen sources, or with none continues the last import. */
  start(sources?: ImportSourceId[]): Promise<ImportStatus>;
  cancel(): Promise<ImportStatus>;
  /** The page to open so the person can connect Slack. */
  slackConnectUrl(): Promise<string>;
  search(query: string): Promise<ImportedDocument[]>;
}

export const isRunning = (s: ImportStatus | null) => s?.state === "scanning" || s?.state === "indexing" || s?.state === "extracting";
