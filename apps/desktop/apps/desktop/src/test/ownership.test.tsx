import { readFileSync } from "node:fs";
import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { App } from "../App";
import type { MemoryIndex } from "../data/memory";
import { canCalendar, canHandOff } from "../data/meetingHandoff";
import { isOwnersPromise, isPromisedToOwner, openOwnerPromises } from "../data/memory";
import en from "../strings/en.json";
import { startOnAgent } from "./fixtures";
import { ownershipFixture } from "./ownership-fixture";

function setup() {
  const { data, api, notes, index } = ownershipFixture();
  const answer = vi.fn<NonNullable<typeof api.answerOwnership>>(async (_, input) => {
    for (const p of index.promises) {
      if (input.receiptIds.includes("question-" + p.id)) p.unclearWhose = false;
    }
    return true;
  });
  api.answerOwnership = answer;
  render(<App data={data} />);
  return { answer, notes, index };
}

it("Quests groups uncertain promises, hides both directions and opens the recording for one question at a time", async () => {
  startOnAgent();
  const { answer, notes, index } = setup();
  expect(openOwnerPromises(index)).toEqual([]);
  fireEvent.click(screen.getByRole("button", { name: en.questShow }));
  await screen.findByText(notes.title);
  const panel = within(screen.getByRole("region", { name: en.quests }));

  expect(panel.getAllByRole("listitem")).toHaveLength(1);
  expect(panel.queryByText(notes.promises[0]!.what)).toBeNull();
  fireEvent.click(panel.getByText(notes.title));
  const group = within(await screen.findByRole("region", { name: en.ownershipQuestion }));
  expect(group.getAllByRole("group")).toHaveLength(1);
  fireEvent.click(group.getByRole("button", { name: en.ownershipMine }));
  expect(answer).toHaveBeenCalledExactlyOnceWith("sample-meeting", { receiptIds: ["question-task-0"], answer: "mine" });
  await waitFor(() => expect(group.getByRole("group", { name: notes.promises[1]!.what })).toBeTruthy());
});

it.each([["Casey", { answer: "person", personId: "someone" }], ["Robin", { answer: "named", personName: "Robin" }]] as const)(
  "assigns one item to %s", async (name, choice) => {
    const { answer } = setup();
    fireEvent.click((await screen.findAllByText(en.ownershipSomeoneElse))[0]!);
    const input = await screen.findByRole("combobox");
    await waitFor(() => expect(document.querySelector('option[value="Casey"]')).toBeTruthy());
    fireEvent.change(input, { target: { value: name } });
    fireEvent.click(screen.getByText(en.ownershipSave));
    expect(answer).toHaveBeenCalledWith("sample-meeting", { receiptIds: ["question-task-0"], ...choice });
  });

it.each([[en.ownershipNotTodo, "notTodo"], [en.ownershipMine, "mine"]])("answers only the selected row with %s", async (label, choice) => {
  const { answer, notes } = setup();
  const item = { ...notes.promises[0]!, who: "Me" };
  expect(canHandOff(item, null)).toBe(false);
  expect(canCalendar(item, null)).toBe(false);
  fireEvent.click(await screen.findByText(label!));
  expect(answer).toHaveBeenCalledWith("sample-meeting", { receiptIds: ["question-task-0"], answer: choice });
  await waitFor(() => expect(screen.getByRole("group", { name: notes.promises[1]!.what })).toBeTruthy());
});

it("shows the words an item was heard in, only where the recording kept them, and opens the transcript there", async () => {
  setup();
  const group = within(await screen.findByRole("region", { name: en.ownershipQuestion }));
  expect(group.getAllByText(/./, { selector: "q" })).toHaveLength(1);
  fireEvent.click(group.getByText("I can compare the two plans by Friday."));
  expect(screen.getByRole("tab", { name: en.transcript, selected: true })).toBeTruthy();
});

it("keeps what others promised the owner by name, and not what they promised \"me\"", () => {
  const { index } = ownershipFixture();
  const person = (id: string, name: string) => ({ id, kind: "person" as const, name, lastAt: null, role: null, org: null });
  index.entries.push(person("named", "Dana"), person("speaker", "Me"));
  const [first] = index.promises;
  const to = (id: string, beneficiaryId: string, promisorId = "someone") => ({ ...first!, id, beneficiaryId, promisorId, unclearWhose: false });
  index.promises = [to("by-name", "named"), to("by-word", "speaker"), to("guess", "someone", "named")];
  expect(openOwnerPromises(index, new Date(), "Dana Lee").map(p => p.id)).toEqual(["by-name"]);
  expect(isPromisedToOwner(index, index.promises[0]!, "Dana Lee")).toBe(true);
  expect(isOwnersPromise(index, index.promises[2]!, "Dana Lee")).toBe(false);
});

it("waits for saved people before submitting a typed name", async () => {
  const { data, api, index } = ownershipFixture();
  const answer = vi.fn(async () => true);
  api.answerOwnership = answer;
  let receive!: (index: MemoryIndex) => void;
  data.memoryIndex = () => new Promise(resolve => { receive = resolve; });
  render(<App data={data} />);
  fireEvent.click((await screen.findAllByText(en.ownershipSomeoneElse))[0]!);
  const input = screen.getByRole("combobox");
  fireEvent.change(input, { target: { value: "Casey" } });
  fireEvent.submit(input.closest("form")!);
  expect(answer).not.toHaveBeenCalled();
  receive(index);
  await waitFor(() => expect(document.querySelector('option[value="Casey"]')).toBeTruthy());
  fireEvent.submit(input.closest("form")!);
  expect(answer).toHaveBeenCalledWith("sample-meeting", {
    receiptIds: ["question-task-0"], answer: "person", personId: "someone",
  });
});

it("applies the ownership hover style only to enabled actions", () => {
  const style = readFileSync("src/styles/local-meetings.css", "utf8");
  const selectors = [...style.matchAll(/([^{}]*\.ownership-question[^{}]*:hover[^{}]*)\{/g)]
    .map(match => match[1]!.trim());
  expect(selectors).toContain(".ownership-question button:enabled:hover");
  expect(selectors).not.toContain(".ownership-question button:hover");
});
