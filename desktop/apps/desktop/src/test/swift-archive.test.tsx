import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { LegacyArchiveData, LegacyArchiveItem, LegacyArchiveReview, LegacyArchiveSummary } from "../data/legacyArchive";
import { SwiftArchive } from "../components/settings/SwiftArchive";
import { catalogs } from "../strings/catalog";

const copy = catalogs.en;
const archive: LegacyArchiveSummary = { id: "one", account: { name: "Original", id: "original" }, createdAt: 1800000000000,
  entryCount: 2, fileCount: 2, byteCount: 128, dispositions: [{ collection: "RecordingSession", mode: "archive", reason: "Local only" }] };
const review: LegacyArchiveReview = { ...archive, reviewId: "for-review" };
const item: LegacyArchiveItem = { id: "session", kind: "meeting", title: "Workshop", createdAt: archive.createdAt,
  text: "<a href='https://example.invalid'>Raw text</a>", audio: [{ id: "asset", name: "mic.wav", size: 100 }] };
const account = "test@example.invalid";
const copied = { id: "library-recording", alreadyImported: false, hasAudio: true };
function fixture(entry = item) {
  const { id, kind, title, createdAt } = entry;
  return {
    list: vi.fn(async (): Promise<LegacyArchiveSummary[]> => []),
    inspect: vi.fn(async (): Promise<LegacyArchiveReview | null> => review),
    approve: vi.fn(async () => ({ archive, alreadyImported: false })), discard: vi.fn(async () => {}),
    search: vi.fn(async () => ({ items: [{ id, kind, title, createdAt }], nextOffset: null })),
    read: vi.fn(async () => entry),
    saveAudio: vi.fn(async () => "saved" as const), exportOriginal: vi.fn(async () => "saved" as const),
    copyToLibrary: vi.fn<LegacyArchiveData["copyToLibrary"]>(async () => copied),
  } satisfies LegacyArchiveData;
}
const button = (name: string | RegExp) => screen.getByRole<HTMLButtonElement>("button", { name });
const click = (name: string | RegExp) => fireEvent.click(button(name));

async function open(api = fixture()) {
  const view = render(<SwiftArchive api={api} account={account} />);
  await waitFor(() => expect(button(copy["archive.pick"]).disabled).toBe(false));
  return { api, view };
}

async function openDetail(entry = item) {
  const api = fixture(entry);
  api.list.mockResolvedValueOnce([archive]);
  await open(api);
  click(/Original/);
  const row = await screen.findByRole("button", { name: /Workshop/ });
  expect(screen.queryByRole("button", { name: copy["archive.copyToLibrary"] })).toBeNull();
  fireEvent.click(row);
  await screen.findByText(entry.text);
  return api;
}

describe("Swift Mac archive", () => {
  it("shows source and destination before import, then offers inert local text and an explicit audio copy", async () => {
    const { api } = await open();
    expect(api.inspect).not.toHaveBeenCalled();
    click(copy["archive.pick"]);
    await screen.findByText(/test@example.invalid/);
    expect(screen.getByText(/Original/)).toBeTruthy();
    expect(api.approve).not.toHaveBeenCalled();
    click(copy["archive.approve"]);
    await screen.findByText(copy["archive.imported"]);
    expect(api.approve).toHaveBeenCalledWith(review.reviewId);
    click(/Original/);
    await screen.findByText(item.title);
    const input = screen.getByRole("searchbox");
    fireEvent.change(input, {target:{value:"workshop"}});
    click(copy.saSearch);
    await waitFor(() => expect(api.search).toHaveBeenCalledWith(archive.id, "workshop", undefined));
    click(/Workshop/);
    await screen.findByText(/Raw text/);
    expect(screen.queryByRole("link")).toBeNull();
    expect(api.saveAudio).not.toHaveBeenCalled();
    click(/Save audio copy/);
    await screen.findByText(copy["archive.saved"]);
    expect(api.saveAudio).toHaveBeenCalledWith(archive.id, item.id, "asset");
    click(copy["archive.export"]);
    await waitFor(() => expect(api.exportOriginal).toHaveBeenCalledWith(archive.id));
  });

  it("copies only after confirmation and does not replace the read-only source", async () => {
    const api = await openDetail();
    const start = button(copy["archive.copyToLibrary"]);
    fireEvent.click(start);
    expect(screen.getByText(copy["archive.copyConfirmHelp"])).toBeTruthy();
    expect(api.copyToLibrary).not.toHaveBeenCalled();
    click(copy.cancel);
    expect(screen.queryByRole("button", { name: copy["archive.copyConfirm"] })).toBeNull();
    expect(document.activeElement).toBe(start);
    expect(api.copyToLibrary).not.toHaveBeenCalled();

    fireEvent.click(start);
    click(copy["archive.copyConfirm"]);
    expect((await screen.findByRole("status")).textContent).toBe(copy["archive.copyDone"]);
    expect(api.copyToLibrary).toHaveBeenCalledExactlyOnceWith(archive.id, item.id);
    expect(screen.getByText(item.text)).toBeTruthy();
    expect(screen.queryByRole("link")).toBeNull();
    expect(button(/Save audio copy/)).toBeTruthy();
    expect(api.saveAudio).not.toHaveBeenCalled();

    api.copyToLibrary.mockResolvedValueOnce({ ...copied, alreadyImported: true, hasAudio: false });
    fireEvent.click(start);
    click(copy["archive.copyConfirm"]);
    expect((await screen.findByRole("status")).textContent).toBe(copy["archive.copyDuplicate"]);
    expect(api.copyToLibrary).toHaveBeenLastCalledWith(archive.id, item.id);
  });

  it("shows the missing-audio result and disables another copy while waiting", async () => {
    const api = await openDetail({ ...item, audio: [] });
    let resolve!: (value: typeof copied) => void;
    api.copyToLibrary.mockImplementationOnce(() => new Promise(done => { resolve = done; }));
    click(copy["archive.copyToLibrary"]);
    click(copy["archive.copyConfirm"]);
    expect(button(copy["archive.copyToLibrary"]).disabled).toBe(true);
    expect(button(copy.back).disabled).toBe(true);
    await act(async () => resolve({ ...copied, hasAudio: false }));
    expect((await screen.findByRole("status")).textContent).toBe(copy["archive.copyWithoutAudio"]);
    expect(screen.getByText(item.text)).toBeTruthy();
  });

  it.each(["task", "chat", "memory", "proposal"] as const)("keeps archived %s details read-only", async kind => {
    const api = await openDetail({ ...item, kind, audio: [] });
    expect(screen.queryByRole("button", { name: copy["archive.copyToLibrary"] })).toBeNull();
    expect(api.copyToLibrary).not.toHaveBeenCalled();
  });

  it("reports a copy failure without exposing internals or hiding the archive", async () => {
    const api = await openDetail();
    api.copyToLibrary.mockRejectedValueOnce(new Error("/private/artifact"));
    click(copy["archive.copyToLibrary"]);
    click(copy["archive.copyConfirm"]);
    expect((await screen.findByRole("alert")).textContent).toBe(copy["archive.copyFailed"]);
    expect(screen.queryByText(/private\/artifact/)).toBeNull();
    expect(screen.getByText(item.text)).toBeTruthy();
    expect(button(copy["archive.copyToLibrary"]).disabled).toBe(false);
  });

  it("drops a canceled review and a late folder selection on an account change", async () => {
    const { api, view } = await open();
    click(copy["archive.pick"]);
    await screen.findByText(copy["archive.approve"]);
    click(copy.cancel);
    expect(api.discard).toHaveBeenCalledWith(review.reviewId);
    let resolve!: (value: LegacyArchiveReview) => void;
    api.inspect.mockImplementationOnce(() => new Promise(done => { resolve = done; }));
    click(copy["archive.pick"]);
    view.unmount();
    await act(async () => resolve({ ...review, reviewId: "late" }));
    expect(api.discard).toHaveBeenLastCalledWith("late");
    expect(api.approve).not.toHaveBeenCalled();
  });

  it("does not display internal paths on verification failure", async () => {
    const { api } = await open();
    api.inspect.mockRejectedValueOnce(new Error("/private/artifact"));
    click(copy["archive.pick"]);
    expect((await screen.findByRole("alert")).textContent).toBe(copy["archive.failed"]);
    expect(screen.queryByText(/private\/artifact/)).toBeNull();
    expect(api.approve).not.toHaveBeenCalled();
  });
});
