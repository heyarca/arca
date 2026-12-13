import { act, fireEvent, render, screen, waitFor } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { AutoYes, RecordingExclusion } from "../components/settings/AutoYes";
import type { AutoPolicy, AutoScope, AutoYesApi } from "../data/autoYes";
import { catalogs } from "../strings/catalog";
import { settingsSections } from "../screens/Profile";
import { pickOption } from "./select";
import { fixtureData } from "./fixtures";

const en = catalogs.en;
const options: AutoScope[] = [
  { kind: "gmailImport", id: "in", group: "mail", label: "Inbox" },
  { kind: "gmailImport", id: "all", group: "mail", label: "All Mail" },
  { kind: "gmailAnalysis", id: "ai", requires: "in", label: "Inbox via Test AI" },
  { kind: "audioSync", id: "phone", label: "My phone" },
  { kind: "draftSync", id: "phone", label: "My phone" },
];
function fixture(selected: AutoScope[] = []) {
  const state: AutoPolicy = { profile: "profile", revision: 1, paused: false, selected, history: [] };
  return {
    read: vi.fn(async () => state), choices: vi.fn(async () => options),
    update: vi.fn<AutoYesApi["update"]>(async cmd => ({ ...state, paused: cmd.op === "pause", revision: state.revision + 1,
      selected: cmd.op === "enable" ? cmd.choices : cmd.op === "pause" ? state.selected : [] })),
    excluded: vi.fn(async () => false), exclude: vi.fn(async (_id: string, v: boolean) => v),
  } satisfies AutoYesApi;
}
const button = (name: string) => screen.getByRole("button", { name });
const check = (name: RegExp) => screen.getByRole<HTMLInputElement>("checkbox", { name });

it("offers Auto Yes only when the host provides the policy", () => {
  expect(settingsSections(fixtureData())).not.toContain("autoYes");
  const api = fixture();
  expect(settingsSections(fixtureData({ localMeetings: { autoYes: api, list: vi.fn(), detail: vi.fn(), import: vi.fn(), retry: vi.fn(),
    automatic: vi.fn(), setAutomatic: vi.fn() } }))).toContain("autoYes");
});

it("reviews only eligible choices and saves one explicit profile-bound approval", async () => {
  const api = fixture();
  render(<AutoYes api={api} account="owner@example.invalid" />);
  await screen.findByText(en["autoYes.selectAll"]);
  expect(screen.getAllByRole<HTMLInputElement>("checkbox").every(i => !i.checked)).toBe(true);
  expect(check(/Analyze imported/).disabled).toBe(true);
  fireEvent.click(button(en["autoYes.selectAll"]));
  expect(screen.queryByRole("checkbox", { name: /Import new.*All Mail/ })).toBeNull();
  expect(check(/Analyze imported/).checked).toBe(true);
  fireEvent.click(check(/Sync private/));
  fireEvent.click(button("Review choices (3)"));
  expect(screen.getByText("owner@example.invalid")).toBeTruthy();
  expect(screen.queryByText(en["autoYes.draftSync"])).toBeNull();
  expect(api.update).not.toHaveBeenCalled();
  fireEvent.click(button(en["autoYes.back"]));
  pickOption(en["gmailMemory.filter"], "All Mail");
  expect(check(/Import new.*All Mail/).checked).toBe(false);
  expect(screen.queryByRole("checkbox", { name: /Analyze imported/ })).toBeNull();
  fireEvent.click(check(/Import new.*All Mail/));
  fireEvent.click(button("Review choices (2)"));
  fireEvent.click(button("Enable Auto Yes (2)"));
  await screen.findByText(en["autoYes.on"]);
  expect(api.update).toHaveBeenCalledExactlyOnceWith({ op: "enable", profile: "profile", revision: 1, choices: [options[3], options[1]] });
});

it("can pause offline and never resumes a missing destination", async () => {
  const api = fixture([options[3]!]);
  let supply!: (items: AutoScope[]) => void;
  api.choices.mockImplementationOnce(() => new Promise(resolve => { supply = resolve; }));
  render(<AutoYes api={api} account={null} />);
  fireEvent.click(await screen.findByText(en["autoYes.pause"]));
  await screen.findByText(en["autoYes.paused"]);
  expect(api.update).toHaveBeenCalledExactlyOnceWith({ op: "pause" });
  await act(async () => supply([options[4]!]));
  expect(screen.getByText(en["autoYes.missing"])).toBeTruthy();
  expect(check(/Sync private/).checked).toBe(false);
  expect(screen.queryByText(en["autoYes.resume"])).toBeNull();
  fireEvent.click(button(en["autoYes.disable"]));
  await screen.findByText(en["autoYes.off"]);
  expect(api.update).toHaveBeenLastCalledWith({ op: "disable" });
});

it("does not claim an approval when the policy changed during review", async () => {
  const api = fixture(); api.update.mockRejectedValueOnce(new Error("changed"));
  render(<AutoYes api={api} account={null} />);
  await screen.findByText(en["autoYes.selectAll"]);
  fireEvent.click(check(/Sync recording/));
  fireEvent.click(button("Review choices (1)"));
  fireEvent.click(button("Enable Auto Yes (1)"));
  expect((await screen.findByRole("alert")).textContent).toBe(en["autoYes.error"]);
  expect(screen.queryByText(en["autoYes.on"])).toBeNull();
});

it("keeps a recording included if its opt-out write failed, and lets the user retry", async () => {
  const api = fixture(); api.exclude.mockRejectedValueOnce(new Error());
  render(<RecordingExclusion api={api} id="one" />);
  const toggle = check(/Exclude this/);
  await waitFor(() => expect(toggle.disabled).toBe(false));
  fireEvent.click(toggle);
  await screen.findByRole("alert");
  expect(toggle.checked).toBe(false);
  fireEvent.click(toggle);
  await waitFor(() => expect(toggle.checked).toBe(true));
  expect(api.exclude).toHaveBeenLastCalledWith("one", true);
});
