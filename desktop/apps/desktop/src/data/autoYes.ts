export const autoActions = ["gmailImport", "gmailAnalysis", "scribe", "audioSync", "draftSync"] as const;
export type AutoAction = typeof autoActions[number];
export type AutoScope = { kind: AutoAction; id: string; label: string; group?: string; requires?: string; filter?: "inbox" | "allMail"; metered?: boolean };
export type AutoEvent = {
  at: number;
  event: "completed" | "receiptTimeUnavailable" | "failed" | "skipped" | "enabled" | "revoked" | "paused" | "excluded" | "included";
  scope: AutoScope | null;
};
export type AutoPolicy = {
  profile: string;
  revision: number;
  paused: boolean;
  selected: AutoScope[];
  history: AutoEvent[];
};
export type AutoUpdate = { op: "pause" | "disable" } |
  { op: "enable"; profile: string; revision: number; choices: AutoScope[] };
export interface AutoYesApi {
  read(): Promise<AutoPolicy>;
  choices(): Promise<AutoScope[]>;
  update(input: AutoUpdate): Promise<AutoPolicy>;
  excluded(meetingId: string): Promise<boolean>;
  exclude(meetingId: string, excluded: boolean): Promise<boolean>;
}
