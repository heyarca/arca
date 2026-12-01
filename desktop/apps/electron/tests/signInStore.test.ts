// The sign-in record store: envelope round trips, the plaintext fallback when
// safeStorage cannot encrypt, 0600 permissions, and null reads for absent or
// corrupted files.

import { mkdtempSync, existsSync, readFileSync, rmSync, statSync, writeFileSync } from "node:fs";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { afterEach, describe, expect, it } from "vitest";
import { createSignInStore, type SafeStorageLike } from "../src/signInStore";

const directories: string[] = [];
afterEach(() => {
  for (const directory of directories.splice(0)) rmSync(directory, { recursive: true, force: true });
});

function freshDirectory(): string {
  const directory = mkdtempSync(join(tmpdir(), "arca-sign-in-store-"));
  directories.push(directory);
  return directory;
}

// A fake keyring: XOR "encryption" so encrypted payloads differ from plaintext
// and only decryptStringAsync can reverse them.
const fakeSafeStorage = (): SafeStorageLike => ({
  isAsyncEncryptionAvailable: async () => true,
  encryptStringAsync: async (plain) => Buffer.from([...Buffer.from(plain, "utf8")].map((b) => b ^ 0x5a)),
  decryptStringAsync: async (encrypted) => ({ result: Buffer.from([...encrypted].map((b) => b ^ 0x5a)).toString("utf8"), shouldReEncrypt: false }),
});

describe("sign-in record store", () => {
  it("round-trips a record through safeStorage encryption", async () => {
    const directory = freshDirectory();
    const store = createSignInStore({ directory, safeStorage: fakeSafeStorage() });
    await store.save("{\"token\":\"device-secret\",\"owner\":{\"userId\":\"u1\"}}");
    expect(store.format()).toBe("encrypted");
    expect(await store.load()).toBe("{\"token\":\"device-secret\",\"owner\":{\"userId\":\"u1\"}}");
    const payload = readFileSync(join(directory, "sign-in-record")).toString("utf8");
    // The file never contains the plaintext record.
    expect(payload).not.toContain("device-secret");
  });

  it("falls back to plaintext 0600 when safeStorage cannot encrypt", async () => {
    const directory = freshDirectory();
    const fallback: SafeStorageLike = { ...fakeSafeStorage(), isAsyncEncryptionAvailable: async () => false };
    const plainStore = createSignInStore({ directory, safeStorage: fallback });
    await plainStore.save("record-body");
    expect(plainStore.format()).toBe("plain");
    expect(await plainStore.load()).toBe("record-body");
  });

  it("still decrypts an encrypted record after the keyring stops offering encryption", async () => {
    const directory = freshDirectory();
    const capable = createSignInStore({ directory, safeStorage: fakeSafeStorage() });
    await capable.save("encrypted-once");
    const degraded: SafeStorageLike = { ...fakeSafeStorage(), isAsyncEncryptionAvailable: async () => false };
    expect(await createSignInStore({ directory, safeStorage: degraded }).load()).toBe("encrypted-once");
  });

  it("creates and keeps the record file at mode 0600", async () => {
    const directory = freshDirectory();
    const store = createSignInStore({ directory, safeStorage: fakeSafeStorage() });
    await store.save("first");
    expect(statSync(join(directory, "sign-in-record")).mode & 0o777).toBe(0o600);
    // Rewriting an existing file keeps the mode (writeFileSync mode is
    // creation-only).
    await store.save("second");
    expect(statSync(join(directory, "sign-in-record")).mode & 0o777).toBe(0o600);
    expect(await store.load()).toBe("second");
  });

  it("reads null for a missing, corrupted, or unknown-format file", async () => {
    const directory = freshDirectory();
    const store = createSignInStore({ directory, safeStorage: fakeSafeStorage() });
    expect(await store.load()).toBeNull();

    writeFileSync(join(directory, "sign-in-record"), "garbage without a format tag");
    expect(await store.load()).toBeNull();
    expect(store.format()).toBeNull();

    // An encrypted record without a usable keyring cannot be decoded.
    writeFileSync(join(directory, "sign-in-record"), Buffer.concat([
      Buffer.from("arca-sign-in-record v1 encrypted "),
      Buffer.from([1, 2, 3]),
    ]));
    expect(await createSignInStore({ directory, safeStorage: null }).load()).toBeNull();
  });

  it("reads null instead of throwing when the keychain denies decryption", async () => {
    const directory = freshDirectory();
    await createSignInStore({ directory, safeStorage: fakeSafeStorage() }).save("secret");
    const denied: SafeStorageLike = { ...fakeSafeStorage(), decryptStringAsync: () => Promise.reject(new Error("denied")) };
    expect(await createSignInStore({ directory, safeStorage: denied }).load()).toBeNull();
  });

  it("deletes the record and tolerates repeated deletes", async () => {
    const directory = freshDirectory();
    const store = createSignInStore({ directory, safeStorage: fakeSafeStorage() });
    await store.save("gone-soon");
    store.delete();
    expect(existsSync(join(directory, "sign-in-record"))).toBe(false);
    expect(await store.load()).toBeNull();
    store.delete();
    expect(store.format()).toBeNull();
  });

  it("honors a custom file name", async () => {
    const directory = freshDirectory();
    const store = createSignInStore({ directory, safeStorage: fakeSafeStorage(), file: "sign-in-record.test" });
    await store.save("named");
    expect(statSync(join(directory, "sign-in-record.test")).mode & 0o777).toBe(0o600);
    expect(await store.load()).toBe("named");
  });
});
