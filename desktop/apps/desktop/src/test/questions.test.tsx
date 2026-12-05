import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { App } from "../App";
import type { PendingQuestion } from "../data/contract";
import { fixtureData } from "./fixtures";

it("opens the notified thread, reloads its pending question and submits the provider values", async () => {
  const thread = { id: "sample", title: "Release", createdAt: "", updatedAt: "",
    messages: [{ id: "u", role: "user" as const, markdown: "Plan the release", createdAt: "2026-11-26T12:00:00Z" }] };
  const question: PendingQuestion = { requestId: "request", questions: [
    { id: "scope", header: "Scope", question: "Which scope?", options: [{ label: "Everything", value: "all" }] },
    { id: "teams", header: "Reviewers", question: "Who should review?", multiSelect: true,
      options: [{ label: "Engineering" }, { label: "Design" }] },
    { id: "notes", header: "Notes", question: "Any constraints?", options: [] },
  ] };
  let pendingQuestions: PendingQuestion[] = [];
  let open!: (id: string) => void;
  let refresh!: (id: string) => void;
  const answerQuestion = vi.fn(async () => { pendingQuestions = []; });
  render(<App data={fixtureData({
    chatAlerts: { enabled: async () => true, setEnabled: async () => {},
      onOpen: cb => { open = cb; return () => {}; }, onQuestionsChanged: cb => { refresh = cb; return () => {}; } },
    listChatThreads: async () => [thread], readChatThread: async () => ({ ...thread, pendingQuestions }), answerQuestion,
  })} />);
  await act(() => open(thread.id));
  expect(await screen.findByText("Plan the release")).toBeTruthy();
  pendingQuestions = [question];
  await act(() => refresh(thread.id));
  fireEvent.click(await screen.findByLabelText("Everything"));
  fireEvent.click(screen.getByLabelText("Engineering")); fireEvent.click(screen.getByLabelText("Design"));
  const notes = screen.getByRole("group", { name: /Any constraints/ });
  fireEvent.change(within(notes).getByLabelText("Other"), { target: { value: "Friday" } });
  fireEvent.click(screen.getByRole("button", { name: "Send answer" }));
  expect(answerQuestion).toHaveBeenCalledWith("sample", "request", { scope: "all", teams: ["Engineering", "Design"], notes: "Friday" });
  await act(() => refresh(thread.id));
  expect(screen.queryByLabelText("Everything")).toBeNull();
});

it("skips a pending question without answering it", async () => {
  const thread = { id: "sample", title: "Release", createdAt: "", updatedAt: "",
    messages: [{ id: "u", role: "user" as const, markdown: "Plan the release", createdAt: "2026-11-26T12:00:00Z" }] };
  let pendingQuestions: PendingQuestion[] = [{ requestId: "request", questions: [{ id: "scope", header: "Scope", question: "Which scope?", options: [{ label: "Everything" }] }] }];
  let open!: (id: string) => void;
  const answerQuestion = vi.fn(async () => {});
  const dismissQuestion = vi.fn(async () => { pendingQuestions = []; });
  render(<App data={fixtureData({
    chatAlerts: { enabled: async () => true, setEnabled: async () => {}, onOpen: cb => { open = cb; return () => {}; }, onQuestionsChanged: () => () => {} },
    listChatThreads: async () => [thread], readChatThread: async () => ({ ...thread, pendingQuestions }), answerQuestion, dismissQuestion,
  })} />);
  await act(() => open(thread.id));
  fireEvent.click(await screen.findByRole("button", { name: "Skip" }));
  await act(async () => {});
  expect(dismissQuestion).toHaveBeenCalledWith("sample", "request");
  expect(answerQuestion).not.toHaveBeenCalled();
  expect(screen.queryByLabelText("Everything")).toBeNull();
});
