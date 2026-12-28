import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { QuestionCard } from "../components/QuestionCard";
import type { PendingQuestion } from "../data/contract";
import { catalogs } from "../strings/catalog";

// Follow-ups of desktop batch review A (#159).
const labels = catalogs.en;

describe("#159 · the question card applies the daemon's empty-answer rule", () => {
  it("sends an empty choice list unless the question says it is required", async () => {
    const onAnswer = vi.fn(async () => {});
    const request: PendingQuestion = { requestId: "r", questions: [
      { id: "pick", header: "Pick", question: "Which?", multiSelect: true, options: [{ label: "A" }] },
      { id: "note", header: "Note", question: "Anything else?", required: false, allowCustomAnswer: false, options: [{ label: "No" }] }] };
    render(<QuestionCard request={request} onAnswer={onAnswer} />);
    const send = screen.getByRole<HTMLButtonElement>("button", { name: labels.questionSend });
    expect(send.disabled).toBe(false);
    fireEvent.click(send);
    await waitFor(() => expect(onAnswer).toHaveBeenCalledWith({ pick: [], note: "" }));
  });

  it("holds a required choice list until something is picked", () => {
    render(<QuestionCard request={{ requestId: "r", questions: [{ id: "pick", header: "Pick", question: "Which?", multiSelect: true, required: true, options: [{ label: "A" }] }] }} onAnswer={async () => {}} />);
    expect(screen.getByRole<HTMLButtonElement>("button", { name: labels.questionSend }).disabled).toBe(true);
  });
});
