import { describe, expect, test } from "vitest";
import { fullFilePath, parse, toPlainText, validateMarkdownLink } from "../src/core/index.js";

describe("Markdown link policy", () => {
  test.each([
    "HTTPS://example.test/path?p=1", "http://www.example.test", "https://[::1]:8080/",
    "mailto:hello+tag@example.test", "https://example.test/%E1%84%80",
  ])("accepts %s without rewriting the destination", (url) => {
    expect(validateMarkdownLink(url)).toEqual({ kind: "external", url });
  });

  test.each([
    "//example.test", "/notes", "www.example.test", "http:/example.test", "https:///example.test", "https://",
    "https://bad_host.test", "https://-bad.test", "https://example.test:65536", "https://user:pass@example.test",
    "https://@example.test", "https://example.test/%0d%0a", "https://example.test/%C2%85", "https://example.test/%00",
    "https://example.test/\t", "https://example.test\\other", "https://example.test/%zz", "JaVaScRiPt:alert",
    "data:text/plain,hello", "file:///tmp/synthetic", "arca-memory://synthetic", "arca-desktop://synthetic",
    "mailto:a@example.test?subject=test", "mailto:a@example.test#thing", "mailto:a@example.test,b@example.test",
    "mailto:a@example.test%0a", "mailto:two..dots@example.test", "mailto:x@-domain.test", "mailto:x@domain",
  ])("rejects %s", (url) => {
    expect(validateMarkdownLink(url)).toEqual({ kind: "rejected" });
  });

  test.each([
    ["/work/plans.csv", "/work/plans.csv"], ["/work/a%20b.csv", "/work/a b.csv"], ["/work/100%.csv", "/work/100%.csv"],
    ["/src/app.ts:12", "/src/app.ts#L12"], ["/src/app.ts#L12-L20", "/src/app.ts#L12"], ["/src/app.ts#L12C3", "/src/app.ts#L12"],
    ["/repo/Makefile", "/repo/Makefile"], ["/repo/Makefile:12", "/repo/Makefile#L12"], ["/repo/.gitignore", "/repo/.gitignore"],
    ["/repo/Arca.xcodeproj/project.pbxproj", "/repo/Arca.xcodeproj/project.pbxproj"], ["/repo/a.entitlements", "/repo/a.entitlements"],
    ["/repo/conf.d/app_v2.tar-old", "/repo/conf.d/app_v2.tar-old"],
  ])("reads %s as a file by its full path", (destination, path) => {
    expect(fullFilePath(destination)).toBe(path);
    expect(validateMarkdownLink(destination)).toEqual({ kind: "rejected" });
  });

  test.each(["/notes", "//example.test/a.csv", "plans.csv", "../plans.csv", "file:///work/plans.csv", "/work/", "/work/a/", "/work/a?b=c", "/work/a%0a.csv", "/work\\a.csv"])(
    "does not read %s as one", (destination) => { expect(fullFilePath(destination)).toBeNull(); });

  test("decoded entity and reference destinations are rejected while raw HTML and alt text stay inert", () => {
    const doc = parse("Label [encoded][target] [control](https://example.test/%0a) ![Visible *alt*](https://example.test/hidden.png) <!-- inert -->\n\n[target]: jav&#x61;script:noop", { profile: "arca" });
    expect(doc.blocks).toMatchObject([{ kind: "paragraph", children: [
      { kind: "text", run: { text: "Label " } },
      { kind: "link", target: { kind: "rejected" } }, { kind: "text" },
      { kind: "link", target: { kind: "rejected" } }, { kind: "text" },
      { kind: "imageAlt", run: { text: "Visible alt" } }, { kind: "text" },
      { kind: "html", run: { text: "<!-- inert -->" } },
    ] }]);
    expect(toPlainText(doc, "search")).toBe("Label encoded control Visible alt <!-- inert -->");
  });
});
