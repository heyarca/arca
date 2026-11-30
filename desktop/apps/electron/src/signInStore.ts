// Storage of the sign-in record in the Electron main process. The record is
// the device credential the renderer produces during the cloud sign-in flow;
// it never enters the webview content and lives in one file under userData.
//
// Encryption uses Electron safeStorage (OS keyring) when it is available and
// falls back to plaintext with 0600 permissions otherwise. The file carries a
// format tag, so a record saved encrypted is still decrypted after the
// keyring becomes unavailable (safeStorage can decrypt even when it cannot
// encrypt anew), and a corrupted file reads back as null instead of throwing.

import { chmodSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { join } from "node:path";

/// The slice of Electron safeStorage the store needs; tests inject a fake.
export interface SafeStorageLike {
  isEncryptionAvailable(): boolean;
  encryptString(plainText: string): Buffer;
  decryptString(encrypted: Buffer): string;
}

export interface SignInStoreOptions {
  /// The directory holding the record file (Electron userData in production).
  directory: string;
  /// Electron safeStorage; null or an unavailable keyring falls back to
  /// plaintext 0600.
  safeStorage?: SafeStorageLike | null;
  /// The record file name; tests use a throwaway name.
  file?: string;
}

export interface SignInStore {
  load(): string | null;
  save(record: string): void;
  delete(): void;
  /// How the current file is stored, for diagnostics: null when absent.
  format(): "encrypted" | "plain" | null;
}

const ENCRYPTED_PREFIX = "arca-sign-in-record v1 encrypted ";
const PLAIN_PREFIX = "arca-sign-in-record v1 plain ";

function encodeEncrypted(safeStorage: SafeStorageLike, record: string): Buffer {
  return Buffer.concat([
    Buffer.from(ENCRYPTED_PREFIX),
    safeStorage.encryptString(record),
  ]);
}

function encodePlain(record: string): Buffer {
  return Buffer.concat([
    Buffer.from(PLAIN_PREFIX),
    Buffer.from(record, "utf8"),
  ]);
}

function decode(payload: Buffer, safeStorage: SafeStorageLike | null | undefined): string | null {
  if (payload.subarray(0, ENCRYPTED_PREFIX.length).toString("utf8") === ENCRYPTED_PREFIX) {
    if (!safeStorage) return null;
    try {
      return safeStorage.decryptString(payload.subarray(ENCRYPTED_PREFIX.length));
    } catch {
      return null;
    }
  }
  if (payload.subarray(0, PLAIN_PREFIX.length).toString("utf8") === PLAIN_PREFIX) {
    return payload.subarray(PLAIN_PREFIX.length).toString("utf8");
  }
  return null;
}

export function createSignInStore(options: SignInStoreOptions): SignInStore {
  const path = join(options.directory, options.file ?? "sign-in-record");
  const safeStorage = options.safeStorage ?? null;

  const write = (payload: Buffer): void => {
    mkdirSync(options.directory, { recursive: true });
    writeFileSync(path, payload, { mode: 0o600 });
    // mode only applies at creation; an existing file keeps its old mode.
    chmodSync(path, 0o600);
  };

  return {
    load() {
      if (!existsSync(path)) return null;
      try {
        return decode(readFileSync(path), safeStorage);
      } catch {
        return null;
      }
    },
    save(record) {
      const encrypted = safeStorage?.isEncryptionAvailable() ?? false;
      write(encrypted ? encodeEncrypted(safeStorage!, record) : encodePlain(record));
    },
    delete() {
      try {
        rmSync(path, { force: true });
      } catch {
        // A record file that cannot be removed leaves load() deciding; the
        // next save replaces it.
      }
    },
    format() {
      if (!existsSync(path)) return null;
      try {
        const payload = readFileSync(path);
        if (payload.subarray(0, ENCRYPTED_PREFIX.length).toString("utf8") === ENCRYPTED_PREFIX) return "encrypted";
        if (payload.subarray(0, PLAIN_PREFIX.length).toString("utf8") === PLAIN_PREFIX) return "plain";
        return null;
      } catch {
        return null;
      }
    },
  };
}
