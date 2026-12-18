import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { LegacyArchiveBackup, LegacyArchiveData, LegacyArchiveMigration, LegacyArchiveReview } from "../data/legacyArchive";
import { SwiftArchive } from "../components/settings/SwiftArchive";
import { catalogs } from "../strings/catalog";
import { findSelectTrigger, pickOption, querySelectTrigger, selectValue } from "./select";

const copy = catalogs.en;
const account = "target@example.invalid";
const review: LegacyArchiveReview = {
  id: "archive", reviewId: "for-review", account: { name: "Source", id: "source", email: "source@example.invalid" },
  createdAt: 1800000000000, entryCount: 4, recordingCount: 2, fileCount: 3, byteCount: 128,
  dispositions: [{ collection: "SwiftData", mode: "archive", reason: "Local only" }],
};
const migrated: LegacyArchiveMigration = { archiveId: "backup", added: 2, skipped: 0, withoutAudio: 1, failed: 0, retainedOnly: 2 };
function fixture() {
  return {
    inspect: vi.fn<LegacyArchiveData["inspect"]>(async () => review),
    discard: vi.fn(async () => {}),
    migrate: vi.fn<LegacyArchiveData["migrate"]>(async () => migrated),
    listBackups: vi.fn<LegacyArchiveData["listBackups"]>(async () => []),
    exportOriginal: vi.fn<LegacyArchiveData["exportOriginal"]>(async () => "saved"),
  } satisfies LegacyArchiveData;
}
const button = (name: string) => screen.getByRole<HTMLButtonElement>("button", { name });
const click = (name: string) => fireEvent.click(button(name));
function open(api = fixture(), onOpenLibrary?: () => void) {
  return render(<SwiftArchive api={api} account={account} onOpenLibrary={onOpenLibrary} />);
}
async function pick(name = copy["archive.pick"]) {
  click(name);
  await screen.findByRole("button", { name: copy["archive.migrate"] });
}

const expectTotal = (label: string, total: number) => {
  expect(within(screen.getByText(label).parentElement!).getByText(String(total))).toBeTruthy();
};

describe("Swift Mac recording import", () => {
  it("shows source and destination before a single migration, then offers Library and the original backup", async () => {
    const api = fixture();
    const onOpenLibrary = vi.fn();
    let resolve!: (value: LegacyArchiveMigration) => void;
    api.migrate.mockImplementationOnce(() => new Promise(done => { resolve = done; }));
    open(api, onOpenLibrary);
    expect(api.inspect).not.toHaveBeenCalled();
    await pick();
    expect(screen.getByText(/source@example.invalid/)).toBeTruthy();
    expect(screen.getByText(account)).toBeTruthy();
    expect(screen.getByText(copy["archive.confirmHelp"])).toBeTruthy();
    expect(screen.getByText(copy["archive.backupHelp"])).toBeTruthy();
    expect(screen.getByText(copy["archive.counts"]
      .replace("{recordings}", String(review.recordingCount)).replace("{items}", String(review.entryCount))
      .replace("{files}", String(review.fileCount)).replace("{size}", "128 B"))).toBeTruthy();
    expect(api.migrate).not.toHaveBeenCalled();
    expect(api.exportOriginal).not.toHaveBeenCalled();
    expect(screen.queryByRole("button", { name: copy["archive.openLibrary"] })).toBeNull();

    click(copy["archive.migrate"]);
    expect(button(copy["archive.pick"]).disabled).toBe(true);
    expect(screen.getByRole("status").textContent).toBe(copy.saImporting);
    await act(async () => resolve(migrated));
    expect(api.migrate).toHaveBeenCalledExactlyOnceWith(review.reviewId);
    expect(api.discard).not.toHaveBeenCalled();
    await screen.findByText(copy["archive.complete"]);
    expectTotal(copy["archive.added"], migrated.added);
    expectTotal(copy["archive.withoutAudio"], migrated.withoutAudio);
    expectTotal(copy["archive.retainedOnly"], migrated.retainedOnly);
    expect(onOpenLibrary).not.toHaveBeenCalled();
    click(copy["archive.openLibrary"]);
    expect(onOpenLibrary).toHaveBeenCalledExactlyOnceWith();

    click(copy["archive.export"]);
    await screen.findByText(copy["archive.saved"]);
    expect(api.exportOriginal).toHaveBeenCalledExactlyOnceWith(migrated.archiveId);
    expect(api.listBackups).not.toHaveBeenCalled();
  });

  it("saves a retained backup after reopening Import without choosing the source again", async () => {
    const opened = open();
    await pick();
    click(copy["archive.migrate"]);
    await screen.findByText(copy["archive.complete"]);
    opened.unmount();

    const reopened = fixture();
    reopened.listBackups.mockResolvedValue([{ id: migrated.archiveId, retainedAt: review.createdAt }]);
    open(reopened);
    expect(reopened.listBackups).not.toHaveBeenCalled();
    click(copy["archive.recover"]);
    await screen.findByText(copy["archive.saved"]);
    expect(reopened.exportOriginal).toHaveBeenCalledExactlyOnceWith(migrated.archiveId);
    expect(reopened.inspect).not.toHaveBeenCalled();
    expect(reopened.migrate).not.toHaveBeenCalled();
    expect(querySelectTrigger(copy["archive.chooseBackup"])).toBeNull();
  });

  it("defaults to the latest retained backup when there is a choice and can save another", async () => {
    const api = fixture();
    api.listBackups.mockResolvedValue([
      { id: "latest", retainedAt: review.createdAt },
      { id: "older", retainedAt: review.createdAt - 1000 },
    ]);
    api.exportOriginal.mockResolvedValueOnce("cancelled");
    open(api);
    click(copy["archive.recover"]);
    const selector = await findSelectTrigger(copy["archive.chooseBackup"]);
    await waitFor(() => expect(document.activeElement).toBe(selector));
    expect(selectValue(selector)).toBe("latest");
    expect(api.exportOriginal).not.toHaveBeenCalled();
    await act(async () => { click(copy["archive.export"]); });
    expect(api.exportOriginal).toHaveBeenCalledExactlyOnceWith("latest");
    expect(screen.queryByText(copy["archive.saved"])).toBeNull();
    pickOption(copy["archive.chooseBackup"], /^Backup 2\b/);
    expect(selectValue(selector)).toBe("older");
    click(copy["archive.export"]);
    expect(selector.disabled).toBe(true);
    await screen.findByText(copy["archive.saved"]);
    expect(selector.disabled).toBe(false);
    expect(api.exportOriginal).toHaveBeenLastCalledWith("older");
  });

  it("does not open a save dialog when lookup finishes after Import closes", async () => {
    const api = fixture();
    let resolve!: (backups: LegacyArchiveBackup[]) => void;
    api.listBackups.mockImplementationOnce(() => new Promise(done => { resolve = done; }));
    const view = open(api);
    click(copy["archive.recover"]);
    view.unmount();
    await act(async () => resolve([{ id: migrated.archiveId, retainedAt: review.createdAt }]));
    expect(api.exportOriginal).not.toHaveBeenCalled();
  });

  it("reports a partial result and allows the same export to be reviewed again", async () => {
    const api = fixture();
    api.migrate.mockResolvedValueOnce({ ...migrated, added: 1, failed: 1 })
      .mockResolvedValueOnce({ ...migrated, added: 1, skipped: 1, withoutAudio: 0 });
    api.inspect.mockResolvedValueOnce(review).mockResolvedValueOnce({ ...review, reviewId: "retry" });
    const onOpenLibrary = vi.fn();
    open(api, onOpenLibrary);
    await pick();
    click(copy["archive.migrate"]);
    await screen.findByText(copy["archive.partial"]);
    expectTotal(copy["archive.failed"], 1);
    expect(screen.getByText(copy["archive.retryHelp"])).toBeTruthy();
    expect(button(copy["archive.export"])).toBeTruthy();
    expect(button(copy["archive.openLibrary"])).toBeTruthy();
    await pick(copy["archive.pickAgain"]);
    expect(api.migrate).toHaveBeenCalledTimes(1);
    click(copy["archive.migrate"]);
    await screen.findByText(copy["archive.complete"]);
    expect(api.migrate).toHaveBeenLastCalledWith("retry");
  });

  it("does not link to Library when all recordings were skipped, but still offers the backup", async () => {
    const api = fixture();
    api.migrate.mockResolvedValueOnce({ ...migrated, skipped: 2, added: 0, withoutAudio: 0 });
    open(api, vi.fn());
    await pick();
    click(copy["archive.migrate"]);
    await screen.findByText(copy["archive.noNew"]);
    expectTotal(copy["archive.skipped"], 2);
    expect(screen.getByText(copy["archive.skippedHelp"])).toBeTruthy();
    expect(button(copy["archive.export"])).toBeTruthy();
    expect(screen.queryByRole("button", { name: copy["archive.openLibrary"] })).toBeNull();
  });

  it("does not render a Library action when navigation is unavailable", async () => {
    open();
    await pick();
    click(copy["archive.migrate"]);
    await screen.findByText(copy["archive.complete"]);
    expect(screen.queryByRole("button", { name: copy["archive.openLibrary"] })).toBeNull();
  });

  it("blocks migration for a recording-free export and discards the review on cancel", async () => {
    const api = fixture();
    api.inspect.mockResolvedValueOnce({ ...review, recordingCount: 0 });
    open(api);
    await pick();
    expect(screen.getByRole("status").textContent).toBe(copy["archive.noRecordings"]);
    expect(button(copy["archive.migrate"]).disabled).toBe(true);
    click(copy["archive.migrate"]);
    expect(api.migrate).not.toHaveBeenCalled();
    click(copy.cancel);
    expect(api.discard).toHaveBeenCalledExactlyOnceWith(review.reviewId);
    expect(button(copy["archive.pick"]).disabled).toBe(false);
  });

  it("discards a late folder selection after the owner leaves the panel", async () => {
    const api = fixture();
    let resolve!: (value: LegacyArchiveReview) => void;
    api.inspect.mockImplementationOnce(() => new Promise(done => { resolve = done; }));
    const view = open(api);
    click(copy["archive.pick"]);
    view.unmount();
    await act(async () => resolve(review));
    expect(api.discard).toHaveBeenCalledExactlyOnceWith(review.reviewId);
    expect(api.migrate).not.toHaveBeenCalled();
  });

  it("reports import and recovery failures without exposing internal paths", async () => {
    const api = fixture();
    const error = new Error("/private/artifact");
    api.inspect.mockRejectedValueOnce(error);
    api.migrate.mockRejectedValueOnce(error);
    api.listBackups.mockRejectedValueOnce(error);
    open(api);
    click(copy["archive.pick"]);
    expect((await screen.findByRole("alert")).textContent).toBe(copy["archive.inspectFailed"]);
    expect(api.migrate).not.toHaveBeenCalled();
    await pick();
    click(copy["archive.migrate"]);
    expect((await screen.findByRole("alert")).textContent).toBe(copy["archive.migrateFailed"]);
    expect(button(copy["archive.pick"]).disabled).toBe(false);
    click(copy["archive.recover"]);
    await screen.findByText(copy["archive.backupFailed"]);
    expect(screen.queryByText(/private\/artifact/)).toBeNull();
    click(copy["archive.recover"]);
    await screen.findByText(copy["archive.noBackups"]);
    expect(api.exportOriginal).not.toHaveBeenCalled();
  });
});
