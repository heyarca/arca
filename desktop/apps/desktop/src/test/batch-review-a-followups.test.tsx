import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import { QuestionCard } from "../components/QuestionCard";
import { Connect } from "../screens/Connect";
import { World } from "../screens/World";
import { useChat } from "../data/useChat";
import type { ChatThread, DesktopData, PendingQuestion } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { fixtureData } from "./fixtures";

// Follow-ups of desktop batch review A (#159, #166).
const labels = catalogs.en;
const now = () => new Date().toISOString();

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

describe("#166 · World counts the sources that loaded and names the rest", () => {
  it("keeps chats and promises XP when recordings fail to load", async () => {
    const failing = { list: async () => { throw new Error("offline"); } } as unknown as NonNullable<DesktopData["localMeetings"]>;
    const thread = (id: string): ChatThread => ({ id, title: id, createdAt: now(), updatedAt: now(), messages: [{ id: `${id}-m`, role: "user", markdown: "hi", createdAt: now() }] });
    const data = fixtureData({ listChatThreads: async () => [thread("a"), thread("b")], localMeetings: failing,
      promiseCounts: async () => ({ open: 0, done: 1, broken: 0, snoozed: 0 }) });
    function View() { return <World data={data} chat={useChat(data)} onTry={() => {}} />; }
    await act(async () => { render(<View />); });
    const earned = await screen.findByRole("region", { name: labels.worldEarned });
    expect([...earned.querySelectorAll(".world-earned-name")].map((n) => n.textContent)).toEqual([labels.worldSourceChats, labels.worldSourcePromises]);
    expect(within(earned).getByRole("status").textContent).toBe(labels.worldSourcesMissing.replace("{sources}", `${labels.worldSourceDays}, ${labels.worldSourceRecordings}`));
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
