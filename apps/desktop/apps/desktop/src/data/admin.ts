// Settings-side data: the engine's settings, diagnostics, usage, storage, provider instances,
// project settings, shortcuts, secrets and imports. One capability object, so a host without a
// daemon (previews, the frozen Tauri host) simply has no `admin` and the pages stay hidden.

export type CleanupKeep = "any-local-files" | "uncommitted-changes" | "tracked-changes";
export type StorageRules = {
  worktreeKeepWhen: CleanupKeep;
  worktreeAfterDays: number | null;
  worktreeSettledAfterDays: number | null;
  worktreeOnMerge: boolean;
  worktreeOnDelete: boolean;
  worktreeUnchanged: boolean;
  browserArtifactsAfterDays: number | null;
  logsAfterDays: number | null;
};
export type EngineSettings = {
  continueThreadsAfterServerUpdate: boolean;
  keepAwakeWhileAgentsWork: boolean;
  storageCleanup: StorageRules;
  /** Arca's own: send unfinished chat asks back to the agent once (default on). */
  askFollowUp?: boolean;
};
export type EngineSettingsPatch = Partial<Omit<EngineSettings, "storageCleanup">> & { storageCleanup?: Partial<StorageRules> };

export type Diagnostics = {
  host: { cpuUtilization: number | null; cpuCount: number; availableMemoryBytes: number; totalMemoryBytes: number };
  processes: { count: number; totalRssBytes: number; totalCpuPercent: number;
    top: { pid: number; command: string; cpuPercent: number; rssBytes: number; elapsed: string }[] };
  trace: { recordCount: number; failureCount: number; slowSpanCount: number; interruptionCount: number; error: string | null;
    failures: { name: string; count: number; cause: string; lastSeenAt: string }[];
    warnings: { level: string; message: string; seenAt: string }[] };
};

export type CleanupReport = {
  trigger: "automatic" | "manual"; finishedAt: string; bytesFreed: number; omittedCount: number;
  counts: { removed: number; kept: number; failed: number };
  entries: { kind: string; outcome: "removed" | "kept" | "failed"; reason: string; path: string | null; threadTitle: string | null; bytes: number | null }[];
};
export type StorageInfo = { databaseBytes: number; reclaimableBytes: number; lastCleanup: CleanupReport | null };

export type UsageBucket = { day: string; provider: string; model: string; costUsd: number; inputTokens: number; cachedTokens: number; outputTokens: number; unpriced: boolean; sessions: number };
export type Usage = { pricing: "fresh" | "cached" | "unavailable"; readAt: string; buckets: UsageBucket[];
  sources: { provider: string; status: "ok" | "missing" | "partial" | "failed"; sessions: number }[] };

export type EnvironmentVariable = { name: string; value: string; sensitive: boolean; redacted?: boolean };
export type ProviderInstance = {
  id: string; driver: string; displayName: string | null; enabled: boolean;
  /** The CLI was downloaded by the engine, so it can be removed again. */
  managed: boolean;
  binaryPath: string | null; homePath: string | null; shadowHomePath: string | null;
  launchArgs: string; customModels: string[]; environment: EnvironmentVariable[];
};
export type ProviderInstancePatch = Partial<Pick<ProviderInstance, "displayName" | "binaryPath" | "homePath" | "shadowHomePath" | "launchArgs" | "customModels" | "environment">>;

export type ProjectIcon =
  | { kind: "lucide"; name: string; color: string }
  | { kind: "emoji"; emoji: string }
  | { kind: "monogram"; text: string; color: string };
export type ProjectScript = { id: string; name: string; command: string; icon: "play" | "test" | "lint" | "configure" | "build" | "debug"; runOnWorktreeCreate: boolean; previewUrl?: string };
export type ProjectCleanup = { mode: "inherit" | "off" | "custom"; rules: Pick<StorageRules, "worktreeKeepWhen" | "worktreeAfterDays" | "worktreeSettledAfterDays" | "worktreeOnMerge" | "worktreeOnDelete" | "worktreeUnchanged"> | null };
export type ProjectSettings = {
  id: string; title: string; workspaceRoot: string;
  defaultModelSelection: { instanceId: string; model: string; options?: { id: string; value: string | boolean }[] } | null;
  defaultThreadEnvMode: "local" | "worktree" | null;
  autoPull: boolean; projectIcon: ProjectIcon | null; scripts: ProjectScript[]; worktreeCleanup: ProjectCleanup;
};
export type ProjectSettingsPatch = Partial<Pick<ProjectSettings, "defaultModelSelection" | "defaultThreadEnvMode" | "autoPull" | "projectIcon" | "scripts">> & { worktreeCleanup?: { mode: ProjectCleanup["mode"]; rules?: Partial<NonNullable<ProjectCleanup["rules"]>> } };

export type SecretProvider = { id: string; label: string; kind: string; account: string | null };
export type SecretsState = { enabled: boolean; providers: SecretProvider[] };

export type SessionCandidate = { path: string; title: string; sources: string[]; threadCount: number; lastActiveAt: string | null; alreadyImported: boolean };
export type AcpAgent = { id: string; name: string; description?: string; version?: string; distribution?: string; website?: string | null };

/** Chosen shortcuts by command: a chord, "" for none. Commands not listed use their default. */
export type KeybindingChoices = Record<string, string>;

export type UpdateStatus = { version: string; feed: boolean; auto: boolean; state: "idle" | "checking" | "downloaded" | "latest" | "error"; checkedAt: number | null };
/** What only the Electron shell can do: open the log folder, start at login, and manage updates. */
export type SystemData = {
  openLogs(): Promise<void>;
  loginItem(): Promise<boolean>;
  setLoginItem(open: boolean): Promise<boolean>;
  updates: { status(): Promise<UpdateStatus>; check(): Promise<UpdateStatus>; setAuto(auto: boolean): Promise<UpdateStatus> };
  /** Arca in the Mac notch: the setting, and what a click or a drop there asks the window to open. */
  notch?: NotchData;
};

export type NotchData = {
  enabled(): Promise<boolean>;
  setEnabled(on: boolean): Promise<boolean>;
  /** "Ask when a meeting starts": the notch's "Should Arca listen?" when a call begins. Absent on older shells. */
  meetingPrompt?(): Promise<boolean>;
  setMeetingPrompt?(on: boolean): Promise<boolean>;
  /** The saved character color as #rrggbb, or null for the original art: the notch draws the same Arca. */
  setCharacter?(hex: string | null): void;
  onOpenMeeting(listener: (meetingId: string) => void): () => void;
  /** Files dropped on the notch, read by the shell, for a new chat. Plain bytes: a File cannot cross the bridge. */
  onAttach(listener: (files: { name: string; bytes: Uint8Array<ArrayBuffer> }[]) => void): () => void;
  /** Tells the notch which chat is the main chat (null: none yet). Absent on older shells. */
  setMain?(id: string | null): void;
  /** The notch's Talk overlay opened (true) or closed: run or end the voice session against the main chat. */
  onTalk?(listener: (on: boolean) => void): () => void;
  /** What that voice session is doing, for the overlay. */
  setTalkPhase?(phase: NotchTalkPhase): void;
  /** A to-do without a chat behind it was clicked in the notch. */
  onOpenActions?(listener: () => void): () => void;
};

export type NotchTalkPhase = "idle" | "preparing" | "listening" | "thinking" | "speaking" | "error";

export type PendingSecret = {
  id: string; label: string; reason: string; url: string | null; placeholder: string | null;
  fields: { name: string; label: string; placeholder: string | null; secret: boolean }[] | null;
};
export type SecretAnswer = { type: "decline" } | { type: "save"; secret: string } | { type: "save"; values: Record<string, string> };

export interface AdminData {
  settings(): Promise<EngineSettings>;
  updateSettings(patch: EngineSettingsPatch): Promise<EngineSettings>;
  diagnostics(): Promise<Diagnostics>;
  storage(): Promise<StorageInfo>;
  runCleanup(): Promise<CleanupReport | null>;
  usage(since: string, until: string, zone: string): Promise<Usage>;
  refreshPrices(): Promise<void>;
  keybindings(): Promise<KeybindingChoices>;
  setKeybinding(command: string, key: string | null): Promise<KeybindingChoices>;
  instance(id: string): Promise<ProviderInstance>;
  updateInstance(id: string, patch: ProviderInstancePatch): Promise<ProviderInstance>;
  /** A second account of a driver, with its own sign-in folder. */
  addAccount(driver: string, displayName: string): Promise<ProviderInstance>;
  projectSettings(projectId: string): Promise<ProjectSettings>;
  updateProjectSettings(projectId: string, patch: ProjectSettingsPatch): Promise<ProjectSettings>;
  secrets(): Promise<SecretsState>;
  addSecretProvider(name: string, account: string): Promise<SecretsState>;
  removeSecretProvider(id: string): Promise<SecretsState>;
  checkSecret(provider: string, reference: string): Promise<{ ok: boolean; detail: string | null }>;
  scanSessions(): Promise<{ candidates: SessionCandidate[]; truncated: boolean }>;
  importSessions(path: string): Promise<{ projectId: string }>;
  searchAcp(query: string): Promise<AcpAgent[]>;
  addAcp(agentId: string): Promise<{ id: string }>;
}

export const GIB = 1024 ** 3;
/** "1.2 GB", "340 MB", "12 KB". */
export function formatBytes(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0) return "—";
  if (bytes >= GIB) return `${(bytes / GIB).toFixed(bytes >= 10 * GIB ? 0 : 1)} GB`;
  if (bytes >= 1024 ** 2) return `${Math.round(bytes / 1024 ** 2)} MB`;
  if (bytes >= 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${bytes} B`;
}

/** "$0.42", "$12.30", "<$0.01". */
export function formatCost(usd: number): string {
  if (usd > 0 && usd < 0.01) return "<$0.01";
  return `$${usd.toFixed(2)}`;
}
export function formatTokens(n: number): string {
  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`;
  if (n >= 10_000) return `${Math.round(n / 1000)}K`;
  if (n >= 1000) return `${(n / 1000).toFixed(1).replace(/\.0$/, "")}K`;
  return String(n);
}

export type UsagePeriod = "day" | "week" | "month" | "quarter";
/** The first and last local day of a period ending today, as YYYY-MM-DD. */
export function usageWindow(period: UsagePeriod, now = new Date()): { since: string; until: string } {
  const pad = (n: number) => String(n).padStart(2, "0");
  const key = (d: Date) => `${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}`;
  const back = { day: 0, week: 6, month: 29, quarter: 89 }[period];
  const start = new Date(now.getFullYear(), now.getMonth(), now.getDate() - back);
  return { since: key(start), until: key(now) };
}

export type UsageTotals = { costUsd: number; inputTokens: number; cachedTokens: number; outputTokens: number; unpriced: boolean };
export function usageTotals(rows: UsageBucket[]): UsageTotals {
  return rows.reduce<UsageTotals>((sum, b) => ({
    costUsd: sum.costUsd + b.costUsd, inputTokens: sum.inputTokens + b.inputTokens, cachedTokens: sum.cachedTokens + b.cachedTokens,
    outputTokens: sum.outputTokens + b.outputTokens, unpriced: sum.unpriced || b.unpriced,
  }), { costUsd: 0, inputTokens: 0, cachedTokens: 0, outputTokens: 0, unpriced: false });
}
/** Rows of one key (model, provider or day), biggest cost first. */
export function usageBy(rows: UsageBucket[], key: "model" | "provider" | "day"): ({ key: string } & UsageTotals)[] {
  const groups = new Map<string, UsageBucket[]>();
  for (const row of rows) groups.set(row[key], [...(groups.get(row[key]) ?? []), row]);
  return [...groups].map(([k, list]) => ({ key: k, ...usageTotals(list) }))
    .sort((a, b) => key === "day" ? a.key.localeCompare(b.key) : b.costUsd - a.costUsd || b.outputTokens - a.outputTokens);
}
