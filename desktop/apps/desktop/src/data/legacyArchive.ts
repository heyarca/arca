export type LegacyArchiveItemKind = "meeting" | "task" | "chat" | "memory" | "proposal";

export type LegacyArchiveSummary = {
  id: string;
  account: { id: string; name: string; email?: string };
  createdAt: number;
  entryCount: number;
  fileCount: number;
  byteCount: number;
  dispositions: { collection: string; mode: "archive" | "exclude"; reason: string }[];
};

export type LegacyArchiveReview = LegacyArchiveSummary & { reviewId: string };
export type LegacyArchiveItemSummary = {
  id: string;
  kind: LegacyArchiveItemKind;
  title: string;
  createdAt: number;
};
export type LegacyArchiveItem = LegacyArchiveItemSummary & {
  text: string;
  audio: { id: string; name: string; size: number }[];
};

/** Offline, read-only Swift Mac handoff. Paths and original media bytes stay in the main process. */
export interface LegacyArchiveData {
  inspect(): Promise<LegacyArchiveReview | null>;
  approve(reviewId: string): Promise<{ archive: LegacyArchiveSummary; alreadyImported: boolean }>;
  discard(reviewId: string): Promise<void>;
  list(): Promise<LegacyArchiveSummary[]>;
  search(archiveId: string, query: string, offset?: number): Promise<{ items: LegacyArchiveItemSummary[]; nextOffset: number | null }>;
  read(archiveId: string, itemId: string): Promise<LegacyArchiveItem>;
  copyToLibrary(archiveId: string, itemId: string): Promise<{ id: string; alreadyImported: boolean; hasAudio: boolean }>;
  saveAudio(archiveId: string, itemId: string, fileId: string): Promise<"saved" | "cancelled">;
  exportOriginal(archiveId: string): Promise<"saved" | "cancelled">;
}
