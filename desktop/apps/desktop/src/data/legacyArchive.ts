export type LegacyArchiveSummary = {
  id: string;
  account: { id: string; name: string; email?: string };
  createdAt: number;
  entryCount: number;
  recordingCount: number;
  fileCount: number;
  byteCount: number;
  dispositions: { collection: string; mode: "archive" | "exclude"; reason: string }[];
};

export type LegacyArchiveReview = LegacyArchiveSummary & { reviewId: string };
export type LegacyArchiveMigration = {
  archiveId: string;
  added: number;
  skipped: number;
  withoutAudio: number;
  failed: number;
  retainedOnly: number;
};

/** One reviewed local import. Paths and recovery bytes stay in the main process. */
export interface LegacyArchiveData {
  inspect(): Promise<LegacyArchiveReview | null>;
  discard(reviewId: string): Promise<void>;
  migrate(reviewId: string): Promise<LegacyArchiveMigration>;
  exportOriginal(archiveId: string): Promise<"saved" | "cancelled">;
}
