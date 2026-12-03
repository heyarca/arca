import { act, fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { App } from "../App";
import type { ChatApproval } from "../data/contract";
import { fixtureData } from "./fixtures";

const thread = { id: "sample", title: "Release", createdAt: "", updatedAt: "",
  messages: [{ id: "u", role: "user" as const, markdown: "Clean the build", createdAt: "2026-11-26T12:00:00Z" }] };

async function open(approvals: ChatApproval[], respondApproval = vi.fn(async () => {})) {
  let openThread!: (id: string) => void;
  let current = approvals;
  render(<App data={fixtureData({
    chatAlerts: { enabled: async () => true, setEnabled: async () => {}, onOpen: cb => { openThread = cb; return () => {}; }, onQuestionsChanged: () => () => {} },
    listChatThreads: async () => [thread], readChatThread: async () => ({ ...thread, pendingApprovals: current }), respondApproval,
  })} />);
  await act(() => openThread(thread.id));
  await screen.findByText("Clean the build");
  return { respondApproval, clear: () => { current = []; } };
}

it("shows a waiting tool request as a card and sends the pressed decision, never one of its own", async () => {
  const { respondApproval } = await open([{ requestId: "r1", kind: "command", prompt: "rm -rf build", options: [] }]);
  expect(await screen.findByText("rm -rf build")).toBeTruthy();
  expect(respondApproval).not.toHaveBeenCalled();
  expect(screen.getByRole("button", { name: "Allow for this session" })).toBeTruthy();
  fireEvent.click(screen.getByRole("button", { name: "Allow once" }));
  await act(async () => {});
  expect(respondApproval).toHaveBeenCalledWith("sample", "r1", "accept", undefined);
});

it("answers a sub-agent's request in the thread that raised it and offers only the engine's choices", async () => {
  const child = "c".repeat(64);
  const { respondApproval } = await open([{ requestId: "r2", kind: "file-change", threadId: child, threadTitle: "Reviewer",
    options: [{ decision: "accept", label: "Apply" }, { decision: "decline", label: "Skip" }] }]);
  expect(await screen.findByText("From Reviewer")).toBeTruthy();
  expect(screen.queryByRole("button", { name: "Allow for this session" })).toBeNull();
  fireEvent.click(screen.getByRole("button", { name: "Skip" }));
  await act(async () => {});
  expect(respondApproval).toHaveBeenCalledWith("sample", "r2", "decline", child);
});
