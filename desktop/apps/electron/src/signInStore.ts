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
  isAsyncEncryptionAvailable(): Promise<boolean>;
  encryptStringAsync(plainText: string): Promise<Buffer>;
  decryptStringAsync(encrypted: Buffer): Promise<{ result: string; shouldReEncrypt: boolean }>;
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
  /// Async because the keyring may show a prompt (or block while the screen is
  /// locked); a denied or failed decrypt reads back as null.
  load(): Promise<string | null>;
  save(record: string): Promise<void>;
  delete(): void;
  /// How the current file is stored, for diagnostics: null when absent.
  format(): "encrypted" | "plain" | null;
}

const ENCRYPTED_PREFIX = "arca-sign-in-record v1 encrypted ";
const PLAIN_PREFIX = "arca-sign-in-record v1 plain ";

async function encodeEncrypted(safeStorage: SafeStorageLike, record: string): Promise<Buffer> {
  return Buffer.concat([
    Buffer.from(ENCRYPTED_PREFIX),
    await safeStorage.encryptStringAsync(record),
  ]);
}

function encodePlain(record: string): Buffer {
  return Buffer.concat([
    Buffer.from(PLAIN_PREFIX),
    Buffer.from(record, "utf8"),
  ]);
}

async function decode(payload: Buffer, safeStorage: SafeStorageLike | null | undefined): Promise<string | null> {
  if (payload.subarray(0, ENCRYPTED_PREFIX.length).toString("utf8") === ENCRYPTED_PREFIX) {
    if (!safeStorage) return null;
    try {
      return (await safeStorage.decryptStringAsync(payload.subarray(ENCRYPTED_PREFIX.length))).result;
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
    async load() {
      if (!existsSync(path)) return null;
      try {
        return await decode(readFileSync(path), safeStorage);
      } catch {
        return null;
      }
    },
    async save(record) {
      const encrypted = (await safeStorage?.isAsyncEncryptionAvailable()) ?? false;
      write(encrypted ? await encodeEncrypted(safeStorage!, record) : encodePlain(record));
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
