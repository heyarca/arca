import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { QuestionCard } from "../components/QuestionCard";
import { Connect } from "../screens/Connect";
import { useChat } from "../data/useChat";
import type { DesktopData, PendingQuestion } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

// Follow-ups of desktop batch review A (#159, #166).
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

describe("#166 · Connect offers a retry when both people lookups fail", () => {
  it("shows an error with Try again instead of sample people, and loads on retry", async () => {
    let fail = true;
    const data = fixtureData({
      brainPeople: async () => { if (fail) throw new Error("down"); return [{ id: "p", name: "Real Friend", openPromises: 0 }]; },
      peoplePage: async () => { if (fail) throw new Error("down"); return { people: [] } as unknown as Awaited<ReturnType<DesktopData["peoplePage"]>>; },
    });
    function View() { return <Connect data={data} chat={useChat(data)} />; }
    render(<View />);
    const people = within(await screen.findByRole("region", { name: labels.connectPeople }));
    expect((await people.findByRole("alert")).textContent).toContain(labels.connectPeopleError);
    expect(document.querySelector(`[aria-label="${labels.connectPeople} · ${labels.sampleTag}"]`)).toBeNull();
    fail = false;
    fireEvent.click(people.getByRole("button", { name: labels.tryAgain }));
    expect(await people.findByText("Real Friend")).toBeTruthy();
  });
});
