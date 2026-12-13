import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { LegacyArchiveData, LegacyArchiveReview, LegacyArchiveSummary } from "../data/legacyArchive";
import { SwiftArchive } from "../components/settings/SwiftArchive";
import { catalogs } from "../strings/catalog";

const copy = catalogs.en;
const archive: LegacyArchiveSummary = { id: "one", account: { name: "Original", id: "original" }, createdAt: 1800000000000,
  entryCount: 2, fileCount: 2, byteCount: 128, dispositions: [{ collection: "RecordingSession", mode: "archive", reason: "Local only" }] };
const review: LegacyArchiveReview = { ...archive, reviewId: "for-review" };
const item = { id: "session", kind: "meeting", title: "Workshop", createdAt: archive.createdAt } as const;
const account = "test@example.invalid";
function fixture() {
  return {
    list: vi.fn(async (): Promise<LegacyArchiveSummary[]> => []),
    inspect: vi.fn(async (): Promise<LegacyArchiveReview | null> => review),
    approve: vi.fn(async () => ({ archive, alreadyImported: false })), discard: vi.fn(async () => {}),
    search: vi.fn(async () => ({ items: [item], nextOffset: null })),
    read: vi.fn(async () => ({ ...item, text: "<a href='https://example.invalid'>Raw text</a>", audio: [{id: "asset", name: "mic.wav", size: 100}] })),
    saveAudio: vi.fn(async () => "saved" as const), exportOriginal: vi.fn(async () => "saved" as const),
  } satisfies LegacyArchiveData;
}
const click = (name: string | RegExp) => fireEvent.click(screen.getByRole("button", { name }));

async function open() {
  const api = fixture();
  const view = render(<SwiftArchive api={api} account={account} />);
  await waitFor(() => expect(screen.getByRole<HTMLButtonElement>("button", { name: copy["archive.pick"] }).disabled).toBe(false));
  return { api, view };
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
