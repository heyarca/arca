// The PDF printer: the page count read from the PDF's page objects, and the document checks that
// run before any window is created.
import { describe, expect, it, vi } from "vitest";

const created = vi.hoisted(() => ({ count: 0 }));
vi.mock("electron", () => ({
  BrowserWindow: vi.fn(() => { created.count += 1; throw new Error("no window in tests"); }),
  ipcMain: { handle: vi.fn() },
}));

import { MAX_PRINT_HTML, pdfPages, printHtml } from "../src/printPdf";

describe("printPdf", () => {
  it("counts pages, not the page tree", () => {
    const pdf = new TextEncoder().encode("%PDF-1.7\n1 0 obj << /Type /Pages /Count 2 >>\n2 0 obj << /Type /Page >>\n3 0 obj << /Type/Page >>");
    expect(pdfPages(pdf)).toBe(2);
    expect(pdfPages(new TextEncoder().encode("%PDF-1.7"))).toBe(1);
  });

  it("refuses anything but a bounded HTML document before opening a window", async () => {
    await expect(printHtml("<p>fragment</p>")).rejects.toThrow("invalid document");
    await expect(printHtml("<!doctype html>" + "x".repeat(MAX_PRINT_HTML))).rejects.toThrow("invalid document");
    expect(created.count).toBe(0);
  });
});
