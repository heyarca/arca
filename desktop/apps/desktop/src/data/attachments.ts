import type { StringKey } from "../strings/catalog";
import type { ChatUpload } from "./contract";

// T3 packages/contracts/src/chatAttachment.ts limits; the daemon checks them again.
export const MAX_ATTACHMENTS = 100;
export const MAX_IMAGE_BYTES = 10 * 1024 * 1024;
export const MAX_FILE_BYTES = 50 * 1024 * 1024;
const MAX_TOTAL_IMAGE_BYTES = 80 * 1024 * 1024;
const IMAGE_BY_EXTENSION: Record<string, string> = { gif: "image/gif", jpeg: "image/jpeg", jpg: "image/jpeg", png: "image/png", webp: "image/webp" };
const IMAGE_TYPES = new Set(Object.values(IMAGE_BY_EXTENSION));

/** A file waiting in the composer strip. */
export type ComposerAttachment = ChatUpload & { key: string; previewUrl?: string };
export type AttachRefusal = { reason: StringKey; name: string };

function kind(file: File): { type: "image" | "file"; mimeType: string } | null {
  let mimeType = file.type.toLowerCase();
  // Drags from other apps can arrive without a type.
  if (!mimeType || mimeType === "application/octet-stream") {
    const inferred = IMAGE_BY_EXTENSION[file.name.split(".").pop()?.toLowerCase() ?? ""];
    if (inferred) mimeType = inferred;
  }
  if (IMAGE_TYPES.has(mimeType)) return { type: "image", mimeType };
  // SVG goes as a file (T3); other image types cannot reach a provider as images.
  if (mimeType.startsWith("image/") && mimeType !== "image/svg+xml") return null;
  return { type: "file", mimeType: mimeType || "application/octet-stream" };
}

/** Adds what fits the limits; the first file that does not is reported with its reason. */
export function admit(current: ComposerAttachment[], files: File[], pasted = false): { added: ComposerAttachment[]; refusal: AttachRefusal | null } {
  const added: ComposerAttachment[] = [];
  let refusal: AttachRefusal | null = null;
  let imageBytes = current.reduce((sum, a) => sum + (a.type === "image" ? a.file.size : 0), 0);
  for (const file of files) {
    const name = (file.name.trim() || "image.png").slice(0, 255);
    const found = kind(file);
    const reason: StringKey | null = !found ? "attachUnsupported"
      : file.size === 0 ? "attachEmpty"
      : found.type === "image" && file.size > MAX_IMAGE_BYTES ? "attachImageTooLarge"
      : found.type === "file" && file.size > MAX_FILE_BYTES ? "attachFileTooLarge"
      : current.length + added.length >= MAX_ATTACHMENTS ? "attachTooMany"
      : found.type === "image" && imageBytes + file.size > MAX_TOTAL_IMAGE_BYTES ? "attachImagesTotal"
      : null;
    if (reason || !found) { refusal ??= { reason: reason ?? "attachUnsupported", name }; continue; }
    if (found.type === "image") imageBytes += file.size;
    const previewUrl = found.type === "image" && typeof URL.createObjectURL === "function" ? URL.createObjectURL(file) : undefined;
    added.push({ ...found, name, file, key: crypto.randomUUID(), ...(previewUrl ? { previewUrl } : {}), ...(pasted && found.type === "file" ? { pasted: true } : {}) });
  }
  return { added, refusal };
}

export function release(items: ComposerAttachment[]) {
  for (const item of items) if (item.previewUrl && typeof URL.revokeObjectURL === "function") URL.revokeObjectURL(item.previewUrl);
}

export function formatSize(bytes: number) {
  if (bytes < 1024) return `${bytes} B`;
  if (bytes < 1024 * 1024) return `${Math.round(bytes / 1024)} KB`;
  return `${(bytes / 1024 / 1024).toFixed(1)} MB`;
}
