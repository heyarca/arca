import assert from "node:assert/strict";
import { afterEach, test } from "node:test";
import { isPushAuthorized, isWallpaperKey, nowOwner, readAccess } from "./now.ts";

const keys = ["ARCA_NOW_OWNERS", "ARCA_NOW_SECRET", "ARCA_NOW_WALLPAPER_KEY"] as const;
const initial = Object.fromEntries(keys.map(key => [key, process.env[key]]));
afterEach(() => {
  for (const key of keys) {
    if (initial[key] === undefined) delete process.env[key];
    else process.env[key] = initial[key];
  }
});

test("the single mailbox must name exactly one owner", () => {
  delete process.env.ARCA_NOW_OWNERS;
  assert.equal(nowOwner(), null);
  process.env.ARCA_NOW_OWNERS = "sam@example.invalid,lee@example.invalid";
  assert.equal(nowOwner(), null);
  process.env.ARCA_NOW_OWNERS = "  Lee@example.invalid  ";
  assert.equal(nowOwner(), "lee@example.invalid");
});

test("push and wallpaper credentials are not authorization to read the private card", async () => {
  process.env.ARCA_NOW_SECRET = "test-push-only";
  process.env.ARCA_NOW_WALLPAPER_KEY = "test-image-only";
  const imageRequest = new Request("https://example.invalid/api/arca/now?k=test-image-only");
  const pushRequest = new Request("https://example.invalid/api/arca/now", { headers: { authorization: "Bearer test-push-only" } });
  assert.equal(isWallpaperKey("test-image-only"), true);
  assert.equal(isPushAuthorized(pushRequest), true);
  assert.equal(isPushAuthorized(imageRequest), false);
  assert.equal(isWallpaperKey("test-push-only"), false);
  assert.equal(await readAccess(imageRequest, "sam@example.invalid"), "unauthorized");
  assert.equal(await readAccess(pushRequest, "sam@example.invalid"), "unauthorized");
  process.env.ARCA_NOW_WALLPAPER_KEY = "test-push-only";
  assert.equal(isPushAuthorized(pushRequest), false);
  assert.equal(isWallpaperKey("test-push-only"), false);
});
