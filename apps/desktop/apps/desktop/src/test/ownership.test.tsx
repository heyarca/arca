import { fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { App } from "../App";
import { canCalendar, canHandOff } from "../data/meetingHandoff";
import { openOwnerPromises } from "../data/memory";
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

it("Quests groups uncertain promises, hides both directions and opens the recording for All mine", async () => {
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
  expect(group.getAllByRole("group")).toHaveLength(2);
  fireEvent.click(group.getByRole("button", { name: en.ownershipAllMine }));
  expect(answer).toHaveBeenCalledExactlyOnceWith("sample-meeting", { receiptIds: ["question-task-0", "question-task-1"], answer: "mine" });
  await waitFor(() => expect(screen.queryByText(en.ownershipQuestion)).toBeNull());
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
  fireEvent.click((await screen.findAllByText(label!))[1]!);
  expect(answer).toHaveBeenCalledWith("sample-meeting", { receiptIds: ["question-task-1"], answer: choice });
  await waitFor(() => expect(screen.queryByText(en.ownershipAllMine)).toBeNull());
});
