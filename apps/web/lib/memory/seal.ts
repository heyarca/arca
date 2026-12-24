import { createCipheriv, createDecipheriv, randomBytes } from "node:crypto";

export function masterKey() {
  const value = process.env.ARCA_MEMORY_KEY;
  if (!value || value.length !== 44 || value === process.env.ARCA_SESSION_SECRET?.trim()) return null;
  const key = Buffer.from(value, "base64");
  return key.length === 32 && key.toString("base64") === value ? key : null;
}

export function seal(key: Buffer, context: string[], value: unknown) {
  const iv = randomBytes(12);
  const cipher = createCipheriv("aes-256-gcm", key, iv);
  cipher.setAAD(Buffer.from(JSON.stringify(context)));
  const data = Buffer.concat([cipher.update(JSON.stringify(value), "utf8"), cipher.final()]);
  return "v1." + Buffer.concat([iv, cipher.getAuthTag(), data]).toString("base64url");
}

export function unseal(key: Buffer, context: string[], sealed: string) {
  const bytes = Buffer.from(sealed.slice(3), "base64url");
  if (bytes.length <= 28 || "v1." + bytes.toString("base64url") !== sealed) throw new Error("invalid seal");
  const cipher = createDecipheriv("aes-256-gcm", key, bytes.subarray(0, 12), { authTagLength: 16 });
  cipher.setAAD(Buffer.from(JSON.stringify(context)));
  cipher.setAuthTag(bytes.subarray(12, 28));
  return JSON.parse(Buffer.concat([cipher.update(bytes.subarray(28)), cipher.final()]).toString("utf8"));
}
