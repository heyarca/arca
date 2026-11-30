// The openExternal guard: web URLs pass, everything that could reach local
// handlers (file:, custom schemes, garbage) refuses.

import { describe, expect, it } from "vitest";
import { assertWebUrl } from "../src/externalLinks";

describe("assertWebUrl", () => {
  it("accepts http and https URLs", () => {
    expect(assertWebUrl("https://arca.test/sign-in?flow=device")).toBe("https://arca.test/sign-in?flow=device");
    expect(assertWebUrl("http://127.0.0.1:8080/callback")).toBe("http://127.0.0.1:8080/callback");
  });

  it("refuses non-web schemes", () => {
    for (const url of ["file:///etc/passwd", "ssh://host", "javascript:alert(1)", "arca://oauth"]) {
      expect(() => assertWebUrl(url)).toThrow(/http and https/);
    }
  });

  it("refuses strings that do not parse as URLs", () => {
    expect(() => assertWebUrl("not a url")).toThrow(/does not parse/);
    expect(() => assertWebUrl("")).toThrow(/does not parse/);
  });
});
