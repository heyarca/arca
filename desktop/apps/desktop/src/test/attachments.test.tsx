import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { beforeEach, describe, expect, it, vi } from "vitest";
import { LanguageProvider } from "../strings/language";
import { Chat } from "../screens/Chat";
import { Composer } from "../components/Composer";
import { admit, MAX_ATTACHMENTS } from "../data/attachments";
import type { ChatMessage, ChatThread, ChatUpload, DesktopData } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

const labels = catalogs.en;
const at = "2026-11-30T12:00:00Z";
const png = (name = "Screenshot.png", size = 3) => new File([new Uint8Array(size)], name, { type: "image/png" });
const MB = 1024 * 1024;
const big = (name: string, type: string, size: number) => {
  const file = new File([], name, { type });
  Object.defineProperty(file, "size", { value: size });
  return file;
};

describe("attachment intake", () => {
  it("admits T3's image and file types and names the reason for the first refusal", () => {
    const ok = admit([], [png(), new File(["x"], "plan.pdf", { type: "application/pdf" }), new File(["x"], "drag.webp", { type: "" }), new File(["<svg/>"], "logo.svg", { type: "image/svg+xml" })]);
    expect(ok.refusal).toBeNull();
    expect(ok.added.map(a => [a.type, a.mimeType])).toEqual([["image", "image/png"], ["file", "application/pdf"], ["image", "image/webp"], ["file", "image/svg+xml"]]);
    expect(admit([], [new File(["x"], "photo.heic", { type: "image/heic" })]).refusal).toEqual({ reason: "attachUnsupported", name: "photo.heic" });
    expect(admit([], [new File([], "empty.txt", { type: "text/plain" })]).refusal?.reason).toBe("attachEmpty");
    expect(admit([], [big("huge.png", "image/png", 10 * MB + 1)]).refusal?.reason).toBe("attachImageTooLarge");
    expect(admit([], [big("ok.png", "image/png", 10 * MB)]).refusal).toBeNull();
    expect(admit([], [big("huge.zip", "application/zip", 50 * MB + 1)]).refusal?.reason).toBe("attachFileTooLarge");
    expect(admit([], Array.from({ length: 9 }, (_, i) => big(`p${i}.png`, "image/png", 9 * MB))).refusal?.reason).toBe("attachImagesTotal");
    const full = admit([], Array.from({ length: MAX_ATTACHMENTS }, (_, i) => png(`p${i}.png`))).added;
    const over = admit(full, [png("one-more.png")]);
    expect(over).toEqual({ added: [], refusal: { reason: "attachTooMany", name: "one-more.png" } });
  });
});

function chat(overrides: Partial<DesktopData> = {}) {
  const thread: ChatThread = { id: "thread", title: "Review", createdAt: at, updatedAt: at,
    messages: [{ id: "start", role: "assistant", markdown: "Ready", createdAt: at }] };
  const sent: { text: string; attachments?: ChatUpload[] }[] = [];
  const sendChatMessage = vi.fn<DesktopData["sendChatMessage"]>(async (_id, text, onDelta, _s, _a, onDispatched, messageId, attachments) => {
    sent.push({ text, attachments });
    onDispatched?.();
    thread.messages.push({ id: messageId ?? "m", role: "user", markdown: text, createdAt: at,
      attachments: attachments?.map((a, i) => ({ id: `stored-${i}`, type: a.type, name: a.name, mimeType: a.mimeType, sizeBytes: a.file.size })) },
    { id: "reply", role: "assistant", markdown: "Got it", createdAt: at });
    onDelta("Got it");
    return { id: "reply", role: "assistant", markdown: "Got it", createdAt: at } satisfies ChatMessage;
  });
  const data = fixtureData({ listChatThreads: async () => [thread], readChatThread: async () => structuredClone(thread), sendChatMessage,
    attachmentUrl: (id, file) => `http://daemon.test/${id}/${file}`, ...overrides });
  return { data, sent, sendChatMessage, thread };
}

async function open(data: DesktopData, lang: "en" | "ko" = "en") {
  render(<LanguageProvider><Chat data={data} /></LanguageProvider>);
  fireEvent.click(await screen.findByRole("button", { name: "Review" }));
  await screen.findByText("Ready");
  return screen.getByRole<HTMLTextAreaElement>("textbox", { name: catalogs[lang].talkToArca });
}

describe("composer attachments", () => {
  // jsdom has no object URLs; the strip shows each image from its local blob URL.
  beforeEach(() => {
    vi.stubGlobal("URL", Object.assign(URL, { createObjectURL: (file: File) => "blob:" + file.name, revokeObjectURL: () => {} }));
  });
  it("attaches a pasted screenshot, removes with ×, and sends an image-only message with thumbnails", async () => {
    const { data, sent } = chat();
    const editor = await open(data);
    fireEvent.paste(editor, { clipboardData: { files: [png()], types: ["Files"] } });
    fireEvent.paste(editor, { clipboardData: { files: [png("Second.png")], types: ["Files"] } });
    const strip = within(screen.getByRole("list", { name: labels.attachments }));
    expect(strip.getAllByRole("img").map(i => i.getAttribute("alt"))).toEqual(["Screenshot.png", "Second.png"]);
    fireEvent.click(strip.getByRole("button", { name: labels.attachRemove.replace("{name}", "Second.png") }));
    expect(strip.getAllByRole("img")).toHaveLength(1);
    // Text-free: the attachment alone enables Send.
    const send = screen.getByRole<HTMLButtonElement>("button", { name: labels.send });
    expect(send.disabled).toBe(false);
    fireEvent.click(send);
    await waitFor(() => expect(sent).toHaveLength(1));
    expect(sent[0]!.text).toBe("");
    expect(sent[0]!.attachments!.map(a => [a.type, a.name, a.mimeType])).toEqual([["image", "Screenshot.png", "image/png"]]);
    await waitFor(() => expect(screen.queryByRole("list", { name: labels.attachments })?.closest(".chat-composer-area")).toBeFalsy());
    // The stored message shows the server's image; a click opens it larger.
    const thumb = await screen.findByRole("button", { name: labels.attachOpen.replace("{name}", "Screenshot.png") });
    expect(within(thumb).getByRole("img").getAttribute("src")).toBe("http://daemon.test/thread/stored-0");
    fireEvent.click(thumb);
    const preview = await screen.findByRole("dialog", { name: "Screenshot.png" });
    expect(within(preview).getByRole("img").getAttribute("src")).toBe("http://daemon.test/thread/stored-0");
  });

  it("adds dropped and picked files and refuses what does not fit before attaching", async () => {
    const { data, sent } = chat();
    const editor = await open(data);
    const canvas = screen.getByRole("region", { name: labels.chat });
    const transfer = (files: File[]) => ({ dataTransfer: { files, types: ["Files"], dropEffect: "none" } });
    fireEvent.dragOver(canvas, transfer([]));
    expect(screen.getByText(labels.attachDrop)).toBeTruthy();
    fireEvent.drop(canvas, transfer([new File(["# notes"], "notes.md", { type: "text/markdown" }), big("huge.png", "image/png", 11 * MB)]));
    expect(screen.queryByText(labels.attachDrop)).toBeNull();
    expect((await screen.findByRole("alert")).textContent).toBe(labels.attachImageTooLarge.replace("{name}", "huge.png"));
    const strip = within(screen.getByRole("list", { name: labels.attachments }));
    expect(strip.getByText("notes.md")).toBeTruthy();
    expect(strip.queryByText("huge.png")).toBeNull();
    // The + menu's file picker.
    fireEvent.click(screen.getByRole("button", { name: labels.attachMenu }));
    const item = within(screen.getByRole("menu", { name: labels.attachMenu })).getByRole<HTMLButtonElement>("menuitem");
    expect(item.disabled).toBe(false);
    expect(item.textContent).toContain(labels.attachHint);
    const input = document.querySelector<HTMLInputElement>(".attach-menu input[type=file]")!;
    fireEvent.change(input, { target: { files: [png("picked.png")] } });
    expect(screen.queryByRole("menu")).toBeNull();
    expect(strip.getByRole("img", { name: "picked.png" })).toBeTruthy();
    fireEvent.input(editor, { target: { value: "Read these" } });
    fireEvent.keyDown(editor, { key: "Enter" });
    await waitFor(() => expect(sent).toHaveLength(1));
    expect(sent[0]!.attachments!.map(a => a.name)).toEqual(["notes.md", "picked.png"]);
    expect(await screen.findByText("notes.md")).toBeTruthy();
  });

  it("says why in Korean", async () => {
    localStorage.setItem("appLanguage", "ko");
    const { data } = chat();
    const editor = await open(data, "ko");
    fireEvent.paste(editor, { clipboardData: { files: [new File(["x"], "photo.heic", { type: "image/heic" })], types: ["Files"] } });
    expect((await screen.findByRole("alert")).textContent).toBe(catalogs.ko.attachUnsupported.replace("{name}", "photo.heic"));
    expect(screen.queryByRole("list", { name: catalogs.ko.attachments })).toBeNull();
  });

  it("queues a follow-up with its attachments while a turn runs", async () => {
    const thread: ChatThread = { id: "thread", title: "Review", status: "running", activeRunId: "active", createdAt: at, updatedAt: at,
      messages: [{ id: "start", runId: "active", role: "user", markdown: "Ready", createdAt: at }] };
    const sendFollowUp = vi.fn<NonNullable<DesktopData["sendFollowUp"]>>(async () => {});
    const { data } = chat({ sendFollowUp, listChatThreads: async () => [thread], readChatThread: async () => structuredClone(thread) });
    const editor = await open(data);
    fireEvent.paste(editor, { clipboardData: { files: [png()], types: ["Files"] } });
    fireEvent.keyDown(editor, { key: "Enter", metaKey: true });
    await waitFor(() => expect(sendFollowUp).toHaveBeenCalledTimes(1));
    const [, text, mode, , files] = sendFollowUp.mock.calls[0]!;
    expect([text, mode, files?.map(f => f.name)]).toEqual(["", { type: "queue_after_active" }, ["Screenshot.png"]]);
    await waitFor(() => expect(screen.queryByRole("list", { name: labels.attachments })).toBeNull());
  });

  it("keeps the menu honest where the host cannot attach", async () => {
    const { data } = chat({ attachmentUrl: undefined });
    const editor = await open(data);
    fireEvent.paste(editor, { clipboardData: { files: [png()], types: ["Files"] } });
    expect(screen.queryByRole("list", { name: labels.attachments })).toBeNull();
    fireEvent.click(screen.getByRole("button", { name: labels.attachMenu }));
    const item = within(screen.getByRole("menu", { name: labels.attachMenu })).getByRole<HTMLButtonElement>("menuitem");
    expect([item.disabled, item.textContent?.includes(labels.attachUnavailable)]).toEqual([true, true]);
  });
});

describe("photo and paste intake", () => {
  it("converts an iPhone photo to JPEG, scales a too-large photo down until it fits, and leaves unreadable files alone", async () => {
    const { prepareImages } = await import("../data/imageIntake");
    const heic = new File(["heic"], "IMG_1.HEIC", { type: "image/heic" });
    const huge = new File([new Uint8Array(11 * MB)], "huge.png", { type: "image/png" });
    const small = new File(["x"], "ok.png", { type: "image/png" });
    const sizes: number[] = [];
    const codec = {
      decode: async () => ({ width: 6000, height: 4000 }),
      encode: async (_image: unknown, width: number) => { sizes.push(width); return new Blob([new Uint8Array(width > 2000 ? 11 * MB : 1000)]); },
    };
    const [a, b, c] = await prepareImages([heic, huge, small], codec);
    expect([a!.name, a!.type]).toEqual(["IMG_1.jpg", "image/jpeg"]);
    expect(a!.size).toBe(1000);
    expect(sizes[0]).toBe(3072);
    expect([b!.name, b!.type, b!.size <= 10 * MB]).toEqual(["huge.jpg", "image/jpeg", true]);
    expect(c).toBe(small);
    const broken = { decode: async () => { throw new Error("no decoder"); }, encode: async () => null };
    expect((await prepareImages([heic], broken))[0]).toBe(heic);
  });

  it("keeps a long paste as a file marked as pasted text, and short paste as text", () => {
    const attach = vi.fn();
    render(<Composer onSend={() => {}} onAttach={attach} />);
    const field = screen.getByRole("textbox");
    const paste = (text: string) => fireEvent.paste(field, { clipboardData: { files: [], getData: () => text } });
    paste("short text");
    expect(attach).not.toHaveBeenCalled();
    paste("x".repeat(33 * 1024));
    const [files, pasted] = attach.mock.calls[0]!;
    expect([files[0].name, files[0].type, pasted]).toEqual(["Pasted text.txt", "text/plain", true]);
    expect(admit([], files, true).added[0]).toMatchObject({ type: "file", pasted: true });
    expect(admit([], files).added[0]!.pasted).toBeUndefined();
  });
});
