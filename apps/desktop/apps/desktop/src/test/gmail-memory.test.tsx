import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { afterEach, describe, expect, it, vi } from "vitest";
import { GmailMemoryPanel } from "../components/GmailMemoryPanel";
import type { GmailMemoryData, GmailStatus } from "../data/gmailMemory";
import { catalogs } from "../strings/catalog";
import { LanguageProvider } from "../strings/language";

const en = catalogs.en;
const status: GmailStatus = { mailbox: "ada@example.test", hasImports: false, filters: [
  { id: "in", filter: "inbox", analysis: { id: "verified", destination: "Synthetic AI", metered: true } },
  { id: "all", filter: "allMail", analysis: null },
] };
const row = { id: "a", mail: { sender: "Ada", subject: "A selected subject", snippet: "One synthetic excerpt.", date: 1797141000000 } };
const second = { ...row, id: "b", mail: { ...row.mail, subject: "Unselected subject" } };
function fixture() {
  return {
    status: vi.fn(async () => status),
    preview: vi.fn(async () => ({ ticket: "preview-key", rows: [row, second] })),
    cancel: vi.fn(async () => {}),
    import: vi.fn(async () => [{ ...row, id: "imported-a", added: true }]),
    analyze: vi.fn(async () => [{ id: "imported-a", summary: "Synthetic summary" }]),
    remove: vi.fn(async () => ({ removed: 1 })),
  } satisfies GmailMemoryData;
}
const panel = (api: GmailMemoryData) => render(<LanguageProvider><GmailMemoryPanel api={api} autoYes /></LanguageProvider>);
afterEach(() => localStorage.removeItem("appLanguage"));

describe("Gmail Memory", () => {
  it("starts linking only on an explicit click and never reads messages as part of linking", async () => {
    const api = fixture();
    api.status.mockResolvedValueOnce({ issue: "disconnected", filters: [], hasImports: false });
    const connect = vi.fn(async () => {});
    render(<GmailMemoryPanel api={api} autoYes connect={connect} />);
    const link = await screen.findByRole("button", { name: en["gmailMemory.connect"] });
    expect(connect).not.toHaveBeenCalled();
    fireEvent.click(link);
    await waitFor(() => expect(connect).toHaveBeenCalledOnce());
    expect(api.preview).not.toHaveBeenCalled();
  });
  it("opening the panel checks metadata only; explicit selection gates import and analysis separately", async () => {
    const api = fixture();
    panel(api);
    const preview = await screen.findByRole("button", { name: en["gmailMemory.preview"] });
    expect(api.status).toHaveBeenCalledTimes(1);
    expect(api.preview).not.toHaveBeenCalled();
    expect(api.analyze).not.toHaveBeenCalled();
    fireEvent.click(preview);
    await screen.findByText("A selected subject");
    expect(api.preview).toHaveBeenCalledWith("in");
    expect(api.import).not.toHaveBeenCalled();
    expect((screen.getAllByRole("checkbox") as HTMLInputElement[]).every(box => !box.checked)).toBe(true);
    fireEvent.click(screen.getByRole("checkbox", { name: /^A selected subject/ }));
    fireEvent.click(screen.getByRole("button", { name: en["gmailMemory.confirmImport"] + " (1)" }));
    await screen.findByText(en["gmailMemory.metered"], { exact: false });
    expect(api.import).toHaveBeenCalledWith("preview-key", ["a"]);
    expect(api.analyze).not.toHaveBeenCalled();
    expect(screen.queryByText("Unselected subject")).toBeNull();
    fireEvent.click(screen.getByRole("checkbox"));
    fireEvent.click(screen.getByRole("button", { name: en["gmailMemory.allowOnce"] + " (1)" }));
    await screen.findByText("Synthetic summary");
    expect(api.analyze).toHaveBeenCalledWith("in", "verified", ["imported-a"]);
    fireEvent.click(screen.getByRole("button", { name: en["gmailMemory.remove"] }));
    expect(api.remove).not.toHaveBeenCalled();
    fireEvent.click(screen.getByRole("button", { name: en["gmailMemory.confirmRemove"] }));
    await screen.findByText(en["gmailMemory.removed"]);
    expect(api.remove).toHaveBeenCalledTimes(1);
  });

  it("translates preview and cancellation in Korean and never imports a canceled preview", async () => {
    localStorage.setItem("appLanguage", "ko");
    const ko = catalogs.ko;
    const api = fixture();
    panel(api);
    fireEvent.click(await screen.findByRole("button", { name: ko["gmailMemory.preview"] }));
    await screen.findByRole("group", { name: ko["gmailMemory.select"] });
    fireEvent.click(screen.getByRole("button", { name: ko["gmailMemory.cancel"] }));
    await waitFor(() => expect(api.cancel).toHaveBeenCalledWith("preview-key"));
    expect(api.import).not.toHaveBeenCalled();
    expect(api.analyze).not.toHaveBeenCalled();
  });
});
