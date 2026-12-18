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

export type LegacyArchiveBackup = { id: string; retainedAt: number };

/** Reviewed local import and recovery. Paths and recovery bytes stay in the main process. */
export interface LegacyArchiveData {
  inspect(): Promise<LegacyArchiveReview | null>;
  discard(reviewId: string): Promise<void>;
  migrate(reviewId: string): Promise<LegacyArchiveMigration>;
  /** Published backups in the linked profile, newest first. */
  listBackups(): Promise<LegacyArchiveBackup[]>;
  exportOriginal(archiveId: string): Promise<"saved" | "cancelled">;
}
