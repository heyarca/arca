// Gmail is intentionally outside the generic import picker and unattended resume.
export type GmailIssue = "disconnected" | "mailboxAmbiguous" | "readDenied" | "unavailable" | "scopeChanged" | "previewExpired" | "selectionInvalid" | "analysisUnavailable";
export type GmailModel = { id: string; destination: string; metered: boolean };
export type GmailFilter = { id: string; filter: "inbox" | "allMail"; analysis: GmailModel | null };
export type GmailStatus = { mailbox?: string; issue?: GmailIssue; filters: GmailFilter[]; hasImports: boolean };
export type GmailMessage = { sender: string; subject: string; date: number; snippet: string };
export type GmailRow = { id: string; mail: GmailMessage };
export type SavedGmailRow = GmailRow & { added: boolean };
export type GmailPreview = { ticket: string; rows: GmailRow[] };
export type GmailSummary = { id: string; summary: string };

export interface GmailMemoryData {
  status(): Promise<GmailStatus>;
  preview(scope: string): Promise<GmailPreview>;
  cancel(ticket: string): Promise<void>;
  import(ticket: string, selected: string[]): Promise<SavedGmailRow[]>;
  analyze(scope: string, model: string, selected: string[]): Promise<GmailSummary[]>;
  remove(): Promise<{ removed: number }>;
}
