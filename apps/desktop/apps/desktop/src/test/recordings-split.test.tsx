// Library's list | reading split (shared by Recordings and Wiki), the meeting-note text colors,
// the per-meeting diagram and the meeting PDF attachment.
import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";
import { expect, it, vi } from "vitest";
import { LIBRARY_DEFAULT_WIDTH, LIBRARY_MIN_WIDTH, LIBRARY_WIDTH_KEY } from "../components/LibrarySplit";
import { MeetingDiagram, layoutDiagram, wrap } from "../components/MeetingDiagram";
import type { PrintedPdf } from "../data/contract";
import type { DiagramSpec, LocalDetail, LocalMeeting, LocalMeetings, MeetingSharing, ShareState } from "../data/localMeetings";
import { meetingPdfHtml, pdfName } from "../data/meetingPdf";
import { Library } from "../screens/Library";
import { LocalLibrary } from "../screens/LocalMeetings";
import { MeetingShareCard } from "../screens/MeetingShare";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
// Vitest runs from apps/desktop; read the stylesheets as files (CSS imports are stubbed in tests).
const css = (file: string) => readFileSync(resolve(process.cwd(), "src", file), "utf8");
const contentCss = css("design/content.css"), localMeetingsCss = css("styles/local-meetings.css");
const diagramCss = css("styles/meeting-diagram.css"), libraryCss = css("styles/swift-library.css");
const notes: NonNullable<LocalMeeting["notes"]> = {
  title: "Juniper review", tldr: "Ship on Friday.",
  topics: [{ title: "Team meeting log", body: "## Actions before Friday\n\n| Owner | Deliverable |\n|---|---|\n| Adam | Review |" }],
  decisions: ["We decided to ship."], promises: [{ who: "Mina", what: "Send report", due: null, segment: 0, beneficiary: "Alex" }],
};
const meeting: LocalMeeting = {
  id: "m1", createdAt: Date.UTC(2026, 11, 4, 9), phase: "complete", provider: null, model: null,
  segments: [{ startMs: 0, endMs: 1000, text: "I will send the report.", channel: null }],
  durationMs: 1000, transcriptionMs: 0, notesMs: 0, error: null, notes,
};
const spec: DiagramSpec = {
  kind: "flow", title: "Release",
  nodes: [
    { id: "a", label: "Ship on Friday", ref: "decision:0" },
    { id: "b", label: "Mina sends the report", ref: "promise:0" },
    { id: "c", label: "Plain note" },
  ],
  edges: [{ from: "a", to: "b", label: "then" }, { from: "b", to: "c" }],
};

function api(detail: Partial<LocalDetail> = {}): LocalMeetings {
  return {
    list: vi.fn().mockResolvedValue({ meetings: [], promises: [] }),
    library: vi.fn().mockResolvedValue([{ id: "m1", title: notes.title, tldr: notes.tldr, createdAt: meeting.createdAt, phase: "complete", provider: null, model: null }]),
    detail: vi.fn().mockResolvedValue({ meeting, downloaded: 0, total: 0, ...detail }),
    import: vi.fn(), retry: vi.fn(), automatic: vi.fn().mockResolvedValue(true), setAutomatic: vi.fn(),
    redrawDiagram: vi.fn().mockResolvedValue(undefined),
  };
}
const separator = () => screen.getByRole("separator", { name: "Resize list" });

function mountLibrary(wiki = false) {
  const data = fixtureData({ localMeetings: api() });
  return render(<Library data={data} relay={null} openProfile={() => {}} startWiki={wiki} />);
}

it("drags the list divider, keeps it in bounds, remembers it and resets on double-click", async () => {
  const view = mountLibrary();
  const handle = separator();
  expect(handle.getAttribute("aria-valuenow")).toBe(String(LIBRARY_DEFAULT_WIDTH));
  const split = document.querySelector<HTMLElement>(".library-split")!;
  expect(split.style.getPropertyValue("--list-width")).toBe("300px");
  fireEvent.pointerDown(handle, { pointerId: 3, button: 0, clientX: 300 });
  fireEvent.pointerMove(handle, { pointerId: 3, clientX: 380 });
  // Mid-drag: the width follows the pointer and the split is marked as dragging.
  expect(split.style.getPropertyValue("--list-width")).toBe("380px");
  expect(split.dataset.dragging).toBe("true");
  expect(localStorage.getItem(LIBRARY_WIDTH_KEY)).toBeNull();
  fireEvent.pointerUp(handle, { pointerId: 3 });
  expect(localStorage.getItem(LIBRARY_WIDTH_KEY)).toBe("380");
  fireEvent.pointerDown(handle, { pointerId: 4, button: 0, clientX: 380 });
  fireEvent.pointerMove(handle, { pointerId: 4, clientX: -400 });
  expect(handle.getAttribute("aria-valuenow")).toBe(String(LIBRARY_MIN_WIDTH));
  fireEvent.pointerCancel(handle, { pointerId: 4 });
  expect(handle.getAttribute("aria-valuenow")).toBe("380");
  view.unmount();
  mountLibrary();
  expect(separator().getAttribute("aria-valuenow")).toBe("380");
  fireEvent.doubleClick(separator());
  expect(separator().getAttribute("aria-valuenow")).toBe(String(LIBRARY_DEFAULT_WIDTH));
  expect(localStorage.getItem(LIBRARY_WIDTH_KEY)).toBeNull();
  await act(async () => {});
});

it("resizes from the keyboard with the arrow keys, Home, End and Enter", async () => {
  mountLibrary();
  const handle = separator();
  expect(handle.tabIndex).toBe(0);
  fireEvent.keyDown(handle, { key: "ArrowRight" });
  expect(handle.getAttribute("aria-valuenow")).toBe("316");
  fireEvent.keyDown(handle, { key: "ArrowLeft", shiftKey: true });
  expect(handle.getAttribute("aria-valuenow")).toBe("252");
  expect(localStorage.getItem(LIBRARY_WIDTH_KEY)).toBe("252");
  fireEvent.keyDown(handle, { key: "Home" });
  expect(handle.getAttribute("aria-valuenow")).toBe(String(LIBRARY_MIN_WIDTH));
  fireEvent.keyDown(handle, { key: "Enter" });
  expect(handle.getAttribute("aria-valuenow")).toBe(String(LIBRARY_DEFAULT_WIDTH));
  await act(async () => {});
});

it("gives Recordings and Wiki the same split and one shared width", async () => {
  mountLibrary();
  fireEvent.keyDown(separator(), { key: "ArrowRight" });
  fireEvent.click(screen.getByRole("button", { name: labels.libraryUiWiki }));
  await act(async () => {});
  expect(document.querySelector(".library-split > .swiftLib.memory-lib")).not.toBeNull();
  expect(separator().getAttribute("aria-valuenow")).toBe("316");
  fireEvent.keyDown(separator(), { key: "ArrowRight" });
  fireEvent.click(screen.getByRole("button", { name: labels.recordings }));
  await act(async () => {});
  expect(document.querySelector(".library-split > .swiftLib.meeting-library")).not.toBeNull();
  expect(separator().getAttribute("aria-valuenow")).toBe("332");
  // Both lists read the same column width: no tab overrides it.
  expect(localMeetingsCss).not.toMatch(/\.meeting-library \.swiftLib-list\s*\{[^}]*width/);
  expect(libraryCss).toMatch(/width: var\(--list-width\)/);
});

it("keeps meeting notes on the theme ink in both themes (no light paper palette, no fade)", () => {
  const content = contentCss;
  const block = (selector: string) => content.match(new RegExp(selector.replace(/[.[\]"=]/g, "\\$&") + "[^{]*\\{([^}]*)\\}"))?.[1] ?? "";
  // The wiki variant may soften its lines but never swaps the ink or the table header for paper colors.
  expect(block(".arca-markdown-wiki")).not.toMatch(/--arca-markdown-(ink|header|dim|surface)/);
  expect(content).not.toMatch(/\.arca-markdown-wiki[^{]*\{[^}]*var\(--p(Ink|Tint|Dim)\)/);
  expect(content).toMatch(/\.arca-markdown \{\s*--arca-markdown-ink: var\(--ink\)/);
  expect(content).toMatch(/--arca-markdown-header: var\(--surface3\)/);
  for (const [file, css] of Object.entries({ localMeetingsCss, libraryCss, diagramCss })) {
    expect(css, file).not.toMatch(/\.(meeting-document|swiftLib-card|swiftLib-note)[^{]*\{[^}]*opacity/);
  }
});

it("renders a settled note's markdown with the theme variant, not a fading streaming state", async () => {
  render(<LocalLibrary data={fixtureData()} api={api()} chrome={null} query="" />);
  const heading = await screen.findByRole("heading", { name: "Actions before Friday" });
  const root = heading.closest(".arca-markdown")!;
  expect(root.className).toContain("arca-markdown-wiki");
  expect(root.closest("[data-streaming]")).toBeNull();
  expect(root.closest("[data-role=user]")).toBeNull();
});

it("lays out a diagram deterministically and wraps long labels into two lines", () => {
  const one = layoutDiagram(spec), two = layoutDiagram(spec);
  expect(one).toEqual(two);
  expect(one.nodes.map((n) => n.y)).toEqual([...one.nodes.map((n) => n.y)].sort((a, b) => a - b));
  expect(one.nodes[0]!.y).toBeLessThan(one.nodes[1]!.y);
  expect(one.edges).toHaveLength(2);
  expect(wrap("a very long label that will certainly not fit in a single small box")).toHaveLength(2);
  expect(wrap("회의 결과를 금요일까지 정리해서 공유하기 그리고 다음 주 일정")[1]).toMatch(/…$/);
  const timeline = layoutDiagram({ kind: "timeline", title: "t", nodes: [{ id: "1", label: "A", group: "12/4" }, { id: "2", label: "B" }], edges: [] });
  expect(timeline.edges).toHaveLength(1);
});

it("shows the meeting's diagram, jumps to the note part a node points at, and redraws on request", async () => {
  const scroll = vi.fn();
  Element.prototype.scrollIntoView = scroll;
  const meetings = api({ diagram: spec });
  render(<LocalLibrary data={fixtureData()} api={meetings} chrome={null} query="" />);
  const figure = await screen.findByRole("group", { name: "Release" });
  expect(within(figure).getAllByRole("button")).toHaveLength(2);
  fireEvent.click(within(figure).getByRole("button", { name: "Mina sends the report" }));
  const target = document.querySelector("[data-note-ref='promise:0']")!;
  expect(scroll).toHaveBeenCalledOnce();
  expect(scroll.mock.contexts[0]).toBe(target);
  expect(target.classList.contains("meeting-note-flash")).toBe(true);
  fireEvent.keyDown(within(figure).getByRole("button", { name: "Ship on Friday" }), { key: "Enter" });
  expect(scroll.mock.contexts[1]).toBe(document.querySelector("[data-note-ref='decision:0']"));
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: "Redraw" })); });
  expect(meetings.redrawDiagram).toHaveBeenCalledWith("m1");
});

it("shows no diagram box when there is no diagram (failed or not drawn)", async () => {
  render(<LocalLibrary data={fixtureData()} api={api({ diagram: null })} chrome={null} query="" />);
  await screen.findByRole("heading", { name: "Actions before Friday" });
  expect(document.querySelector(".meeting-diagram-card")).toBeNull();
  expect(document.querySelector(".meeting-diagram")).toBeNull();
  expect(screen.queryByRole("button", { name: "Redraw" })).toBeNull();
});

it("offers a first diagram for an explicitly generated note without drawing on render", async () => {
  const meetings = api({ diagram: null, diagramNeedsDraw: true });
  render(<LocalLibrary data={fixtureData()} api={meetings} chrome={null} query="" />);
  const draw = await screen.findByRole("button", { name: "Draw diagram" });
  expect(meetings.redrawDiagram).not.toHaveBeenCalled();
  fireEvent.click(draw);
  expect(meetings.redrawDiagram).toHaveBeenCalledWith("m1");
});

it("keeps a stale diagram visible in the note but omits it from the PDF", async () => {
  URL.createObjectURL = vi.fn(() => "blob:arca/pdf");
  URL.revokeObjectURL = vi.fn();
  const printPdf = vi.fn<(html: string) => Promise<PrintedPdf>>().mockResolvedValue(printed);
  const local = { ...api({ diagram: spec, diagramStale: true }), share: sharing(vi.fn()) };
  render(<LocalLibrary data={fixtureData({ printPdf })} api={local} chrome={null} query="" />);
  expect(await screen.findByRole("group", { name: "Release" })).toBeTruthy();
  await waitFor(() => expect(printPdf).toHaveBeenCalledOnce());
  expect(await screen.findByRole("button", { name: "Open Juniper review.pdf" })).toBeTruthy();
  const [html] = printPdf.mock.calls[0]!;
  expect(html).toContain("Ship on Friday.");
  expect(html).not.toContain("<svg");
});

it("prints one self-contained document with the note and the diagram", async () => {
  const html = await meetingPdfHtml(meeting, spec, { summary: "Summary", decisions: "Decisions", promises: "Promises", noDue: "No due date", footer: "By Arca" }, "en", "Untitled");
  expect(html.startsWith("<!doctype html>")).toBe(true);
  expect(html).toContain("default-src 'none'");
  expect(html).not.toMatch(/<script|https?:\/\//);
  expect(html).toContain("<h1>Juniper review</h1>");
  expect(html).toContain("<svg");
  expect(html).toContain("Actions before Friday");
  expect(html).toContain("<table");
  expect(html).not.toContain("I will send the report.");
  expect(pdfName("Q4 / plan: \"final\"")).toBe("Q4 plan final.pdf");
  expect(pdfName("  ")).toBe("Meeting notes.pdf");
});

const fresh: ShareState = { shared: null, recipients: ["owner@example.com"], slackChannel: null, autoSend: true, gmail: true, slack: false };
function sharing(approve: MeetingSharing["approve"]): MeetingSharing {
  return {
    state: vi.fn().mockResolvedValue(fresh), approve,
    settings: vi.fn(), setSettings: vi.fn(), slack: vi.fn().mockResolvedValue({ connected: false, me: null, channels: [] }),
  };
}
const printed: PrintedPdf = { base64: btoa("%PDF-1.7 synthetic"), pages: 2, bytes: 48_213 };

it("shows the PDF chip, opens the preview, and sends the same PDF from the preview", async () => {
  URL.createObjectURL = vi.fn(() => "blob:arca/pdf");
  URL.revokeObjectURL = vi.fn();
  const approve = vi.fn<MeetingSharing["approve"]>().mockResolvedValue({ approvedAt: 1, subject: "Juniper review", summary: "x", slack: null,
    emails: [{ to: "owner@example.com", startedAt: 1, sentAt: 2, error: null, receipt: null }], attachment: { name: "Juniper review.pdf", bytes: 18 } });
  const make = vi.fn().mockResolvedValue(printed);
  const pdf = { make };
  render(<MeetingShareCard api={sharing(approve)} meeting={meeting} pdf={pdf} />);
  const chip = await screen.findByRole("button", { name: "Open Juniper review.pdf" });
  await act(async () => {});
  expect(chip.textContent).toContain("PDF · 2 pages · 47 KB");
  expect(make).toHaveBeenCalledOnce();
  fireEvent.click(chip);
  const preview = screen.getByRole("dialog", { name: "Juniper review.pdf" });
  expect(preview.querySelector("iframe")!.getAttribute("src")).toBe("blob:arca/pdf");
  await act(async () => { fireEvent.click(within(preview).getByRole("button", { name: labels.meetingShareApprove })); });
  expect(approve).toHaveBeenCalledWith("m1", expect.objectContaining({
    recipients: ["owner@example.com"], send: true, attachment: { name: "Juniper review.pdf", data: printed.base64 },
  }));
  expect(screen.getByText("Sent with Juniper review.pdf")).toBeTruthy();
});

it("still sends the text when the PDF could not be made", async () => {
  const approve = vi.fn<MeetingSharing["approve"]>().mockResolvedValue({ approvedAt: 1, subject: "s", summary: "x", slack: null, emails: [] });
  render(<MeetingShareCard api={sharing(approve)} meeting={meeting} pdf={{ make: vi.fn().mockRejectedValue(new Error("print failed")) }} />);
  expect(await screen.findByText("Couldn't make the PDF. The notes still go out as text.")).toBeTruthy();
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: labels.meetingShareApprove })); });
  expect(approve.mock.calls[0]![1]).not.toHaveProperty("attachment");
});

it("draws the diagram with theme tokens only", () => {
  expect(diagramCss).not.toMatch(/#[0-9a-f]{3,6}\b|rgb\(/i);
  render(<MeetingDiagram spec={spec} />);
  expect(screen.queryAllByRole("button")).toHaveLength(0);
});

it("hides a to-do on the notes page unless the Brain still has it open or snoozed", async () => {
  const two = { ...notes, promises: [
    { receipt: "open-1", who: "Mina", what: "Send report", due: null, segment: 0, beneficiary: null },
    { receipt: "done-1", who: "Mina", what: "Book room", due: null, segment: 0, beneficiary: null },
    { receipt: "gone-1", who: "Mina", what: "Email Sam", due: null, segment: 0, beneficiary: null },
    { receipt: "snooze-1", who: "Mina", what: "Call Lee", due: null, segment: 0, beneficiary: null },
  ] };
  const promise = (id: string, status: "open" | "snoozed" | "done") => ({ id, status, promisorId: "me", beneficiaryId: "me", projectIds: [], action: id, dueAt: null, dueLocalDate: null, dueTimezone: null, source: null });
  // The Brain only lists open and snoozed promises, so a finished one is simply absent.
  const memoryIndex = async () => ({ ownerId: "me", entries: [], decisions: [], promises: [promise("open-1", "open"), promise("snooze-1", "snoozed"), promise("done-1", "done")] });
  render(<LocalLibrary data={fixtureData({ memoryIndex })} api={api({ meeting: { ...meeting, notes: two } })} chrome={null} query="" />);
  expect(await screen.findByText(/Send report/)).toBeTruthy();
  expect(screen.getByText(/Call Lee/)).toBeTruthy();
  expect(screen.queryByText(/Book room/)).toBeNull();
  expect(screen.queryByText(/Email Sam/)).toBeNull();
});

it("updates the notes page's to-dos while it is open: a new one appears and a finished one leaves on the next read", async () => {
  vi.useFakeTimers({ toFake: ["setTimeout", "clearTimeout"] });
  try {
    const todo = (receipt: string, what: string) => ({ receipt, who: "Mina", what, due: null, segment: 0, beneficiary: null });
    const withNew = { ...notes, promises: [todo("a-1", "Send report"), todo("b-1", "Book room")] };
    const promise = (id: string) => ({ id, status: "open" as const, promisorId: "me", beneficiaryId: "me", projectIds: [], action: id, dueAt: null, dueLocalDate: null, dueTimezone: null, source: null });
    const reads = [["a-1", "b-1"], ["a-1", "b-1"], ["a-1", "c-1"]];
    const memoryIndex = vi.fn(async () => ({ ownerId: "me", entries: [], decisions: [], promises: (reads.shift() ?? ["a-1", "c-1"]).map(promise) }));
    const sharing = api({ meeting: { ...meeting, notes: withNew } });
    const detail = sharing.detail as ReturnType<typeof vi.fn>;
    render(<LocalLibrary data={fixtureData({ memoryIndex })} api={sharing} chrome={null} query="" />);
    await act(async () => { await vi.advanceTimersByTimeAsync(10); });
    expect(screen.getByText(/Send report/)).toBeTruthy();
    expect(screen.getByText(/Book room/)).toBeTruthy();
    // A to-do the notes just gained is not in the Brain yet (hidden), then the next read shows it; the finished one leaves.
    detail.mockResolvedValue({ meeting: { ...meeting, notes: { ...withNew, promises: [...withNew.promises, todo("c-1", "Call Lee")] } }, downloaded: 0, total: 0 });
    await act(async () => { await vi.advanceTimersByTimeAsync(1600); });
    await act(async () => { await vi.advanceTimersByTimeAsync(1600); });
    expect(screen.getByText(/Call Lee/)).toBeTruthy();
    expect(screen.queryByText(/Book room/)).toBeNull();
    expect(memoryIndex.mock.calls.length).toBeGreaterThan(2);
  } finally { vi.useRealTimers(); }
});
