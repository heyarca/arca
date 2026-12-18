import { act, fireEvent, render, screen, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { DesktopData } from "../data/contract";
import type { EventsPage, HarnessData, RunEvent, RunListItem, RunSummary } from "../data/harness";
import { Actions } from "../screens/actions/ActionsScreen";
import { OwnerGenerationContext } from "../data/ownerGeneration";
import { LanguageProvider } from "../strings/language";
import { catalogs } from "../strings/catalog";

const labels = catalogs.en;
const needsYouLabel = labels["actionsUi.needsYou"];
const runningLabel = labels["actionsUi.running"];
const doneLabel = labels["actionsUi.done"];
const runListLabel = labels["actionsUi.runList"];
const chooseRunLabel = labels["actionsUi.chooseRun"];
const emptyDoneLabel = labels["actionsUi.emptyDone"];
const at = "2026-11-26T09:00:00Z";
const desktop: Pick<DesktopData, "copyMarkdownCode" | "openMarkdownLink"> = {
  copyMarkdownCode: async () => {},
  openMarkdownLink: async () => {},
};

function summary(state: RunSummary["state"], id: string): RunSummary {
  return { runId: id, projectId: "fixture-project", threadId: null, state, lastEventSequence: 0, createdAt: at, updatedAt: at };
}

function event(runId: string, sequence: number, kind: RunEvent["kind"]): RunEvent {
  return { sequence, runId, at, kind };
}

function harnessFixture(options: {
  runs?: RunListItem[];
  listRuns?: HarnessData["listRuns"];
  createRun?: HarnessData["createRun"];
  subscribe?: HarnessData["subscribe"];
} = {}) {
  const unused = { code: "internal", message: "unused" };
  const data: HarnessData = {
    listRuns: options.listRuns ?? (async () => options.runs ?? []),
    createRun: options.createRun ?? (async () => { throw unused; }),
    getRun: async (id) => {
      const row = (options.runs ?? []).find(({ run }) => run.runId === id);
      return row ? row.run : summary("running", id);
    },
    subscribe: options.subscribe ?? (async (id, _lastEventId, onItem) => {
      const row = (options.runs ?? []).find(({ run }) => run.runId === id);
      onItem({ type: "snapshot", run: row ? row.run : summary("running", id), events: [] });
      return () => {};
    }),
    postMessage: async () => { throw unused; },
    stopRun: async () => { throw unused; },
    respondApproval: async () => { throw unused; },
  };
  return { data };
}

function renderActions(fx: ReturnType<typeof harnessFixture>) {
  return render(<LanguageProvider><Actions harness={fx.data} desktop={desktop} /></LanguageProvider>);
}

function runList() {
  return within(screen.getByRole("list", { name: runListLabel }));
}

function rowTitles() {
  return runList().getAllByRole("button").map((row) => row.querySelector(".swift-caption-label")?.textContent);
}

describe("Swift actions pane", () => {
  it("filters runs into needs-you, running and done, including failed and stopped", async () => {
    const runs: RunListItem[] = [
      { run: summary("awaitingApproval", "run-approval"), title: "Approve the deploy" },
      { run: summary("failed", "run-crash"), title: "Fix the crash" },
      { run: summary("running", "run-live"), title: "Ship the release" },
      { run: summary("succeeded", "run-docs"), title: "Update the docs" },
      { run: summary("stopped", "run-stopped"), title: "Paused migration" },
    ];
    renderActions(harnessFixture({ runs }));
    expect(await screen.findByRole("list", { name: runListLabel })).toBeTruthy();
    expect(rowTitles()).toEqual(["Approve the deploy", "Fix the crash"]);
    fireEvent.click(screen.getByRole("button", { name: runningLabel }));
    expect(rowTitles()).toEqual(["Ship the release"]);
    expect(within(screen.getByRole("button", { name: /Ship the release/ })).getByText(labels["actionsUi.viewProgress"])).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: doneLabel }));
    expect(rowTitles()).toEqual(["Update the docs", "Paused migration"]);
    fireEvent.click(screen.getByRole("button", { name: needsYouLabel }));
    expect(rowTitles()).toEqual(["Approve the deploy", "Fix the crash"]);
  });

  it("selects the running segment and opens the created run after creating", async () => {
    const createRun = vi.fn<HarnessData["createRun"]>(async () => summary("accepted", "run-created"));
    const subscribe: HarnessData["subscribe"] = async (id, _lastEventId, onItem) => {
      onItem({ type: "snapshot", run: summary("running", id),
        events: [event(id, 1, { type: "userMessage", text: "Ship the fix" })] });
      return () => {};
    };
    renderActions(harnessFixture({ runs: [], createRun, subscribe }));
    fireEvent.change(await screen.findByLabelText(labels.project), { target: { value: "fixture-project" } });
    fireEvent.input(screen.getByRole("textbox", { name: labels.talkToArca }), { target: { value: "Ship the fix" } });
    fireEvent.click(screen.getByRole("button", { name: labels.send }));
    const article = await screen.findByRole("article");
    expect(await within(article).findByRole("heading", { name: "Ship the fix" })).toBeTruthy();
    expect(await within(article).findByText(labels.stateRunning)).toBeTruthy();
    expect(rowTitles()).toEqual(["Ship the fix"]);
    expect(screen.getByRole("button", { name: runningLabel }).getAttribute("aria-pressed")).toBe("true");
    expect(createRun).toHaveBeenCalledTimes(1);
    const [projectId, text, key] = createRun.mock.calls[0]!;
    expect(projectId).toBe("fixture-project");
    expect(text).toBe("Ship the fix");
    expect(typeof key).toBe("string");
  });

  it("moves a run from running to done when its detail receives a terminal event", async () => {
    let deliver: ((page: EventsPage) => void) | null = null;
    const subscribe: HarnessData["subscribe"] = (id, _lastEventId, onItem) => {
      deliver = onItem;
      onItem({ type: "snapshot", run: { ...summary("running", id), lastEventSequence: 1 },
        events: [event(id, 1, { type: "userMessage", text: "Ship the release" })] });
      return Promise.resolve(() => {});
    };
    renderActions(harnessFixture({ runs: [{ run: summary("running", "run-live"), title: "Ship the release" }], subscribe }));
    fireEvent.click(screen.getByRole("button", { name: runningLabel }));
    fireEvent.click(await screen.findByRole("button", { name: /Ship the release/ }));
    const article = await screen.findByRole("article");
    await act(async () => {
      deliver?.({ type: "events", events: [event("run-live", 2, { type: "stateChanged", from: "running", to: "succeeded" })] });
    });
    expect(await within(article).findByText(labels.stateSucceeded)).toBeTruthy();
    fireEvent.click(screen.getByRole("button", { name: doneLabel }));
    expect(rowTitles()).toEqual(["Ship the release"]);
    fireEvent.click(screen.getByRole("button", { name: runningLabel }));
    expect(screen.getByText(labels["actionsUi.emptyRunning"])).toBeTruthy();
    expect(screen.queryByRole("button", { name: /Ship the release/ })).toBeNull();
  });

  it("shows no stale content after an owner-keyed remount", async () => {
    const runsRow: RunListItem = { run: summary("running", "run-live"), title: "Ship the release" };
    const listRuns = vi.fn<HarnessData["listRuns"]>()
      .mockResolvedValueOnce([runsRow])
      .mockResolvedValue([]);
    const fx = harnessFixture({ runs: [runsRow], listRuns });
    const view = render(
      <OwnerGenerationContext.Provider value={1}>
        <LanguageProvider><Actions harness={fx.data} desktop={desktop} /></LanguageProvider>
      </OwnerGenerationContext.Provider>,
    );
    fireEvent.click(screen.getByRole("button", { name: runningLabel }));
    fireEvent.click(await screen.findByRole("button", { name: /Ship the release/ }));
    expect(await screen.findByRole("article")).toBeTruthy();

    // App keys the actions subtree by the authoritative owner generation, so the
    // remount starts from a fresh list, selection and segment.
    view.rerender(
      <OwnerGenerationContext.Provider value={2}>
        <LanguageProvider><Actions key={2} harness={fx.data} desktop={desktop} /></LanguageProvider>
      </OwnerGenerationContext.Provider>,
    );
    expect(await screen.findByText(labels.emptyRuns)).toBeTruthy();
    expect(screen.queryByRole("article")).toBeNull();
    expect(screen.queryByRole("button", { name: /Ship the release/ })).toBeNull();
    expect(screen.getByRole("button", { name: needsYouLabel }).getAttribute("aria-pressed")).toBe("true");
    expect(listRuns).toHaveBeenCalledTimes(2);
  });

  it("keeps the detail coherent when a filter moves the selected run out of view", async () => {
    const runs: RunListItem[] = [{ run: summary("running", "run-live"), title: "Ship the release" }];
    renderActions(harnessFixture({ runs }));
    fireEvent.click(screen.getByRole("button", { name: runningLabel }));
    fireEvent.click(await screen.findByRole("button", { name: /Ship the release/ }));
    expect(await screen.findByRole("article")).toBeTruthy();

    // The selected run is not in Done, so the detail shows the empty pane with
    // the segment pill instead of a stale unrelated run.
    fireEvent.click(screen.getByRole("button", { name: doneLabel }));
    expect(await screen.findByText(chooseRunLabel)).toBeTruthy();
    expect(screen.getByText(emptyDoneLabel)).toBeTruthy();
    expect(document.querySelector(".swift-pill")?.textContent).toBe(doneLabel);
    expect(screen.queryByRole("article")).toBeNull();

    // Returning to Running restores the same run's detail, keyed by run id.
    fireEvent.click(screen.getByRole("button", { name: runningLabel }));
    expect(await screen.findByRole("article")).toBeTruthy();
    expect(rowTitles()).toEqual(["Ship the release"]);
  });

  it("hands typed text off to the new run form with the project still required", async () => {
    const createRun = vi.fn<HarnessData["createRun"]>(async () => summary("accepted", "run-created"));
    renderActions(harnessFixture({ runs: [], createRun }));
    const composer = await screen.findByRole("textbox", { name: labels["actionsUi.handoff"] });
    fireEvent.input(composer, { target: { value: "Prepare the launch notes" } });
    fireEvent.click(screen.getByRole("button", { name: labels["actionsUi.handoffSend"] }));
    const field = await screen.findByRole("textbox", { name: labels.talkToArca }) as HTMLTextAreaElement;
    expect(field.value).toBe("Prepare the launch notes");
    fireEvent.click(screen.getByRole("button", { name: labels.send }));
    expect(await screen.findByText(labels.projectRequired)).toBeTruthy();
    expect(createRun).not.toHaveBeenCalled();
  });

  it("opens the detail on the first visible card unless New run is chosen", async () => {
    const runs: RunListItem[] = [
      { run: summary("awaitingApproval", "run-approval"), title: "Approve the deploy" },
      { run: summary("failed", "run-crash"), title: "Fix the crash" },
    ];
    const subscribe: HarnessData["subscribe"] = async (id, _lastEventId, onItem) => {
      onItem({ type: "snapshot", run: { ...summary("awaitingApproval", id), lastEventSequence: 1 },
        events: [event(id, 1, { type: "userMessage", text: "Approve the deploy" })] });
      return () => {};
    };
    renderActions(harnessFixture({ runs, subscribe }));
    const article = await screen.findByRole("article");
    expect(await within(article).findByRole("heading", { name: "Approve the deploy" })).toBeTruthy();
    // The automatic selection is pinned away once the form is chosen.
    fireEvent.click(screen.getByRole("button", { name: labels.newRun }));
    expect(screen.queryByRole("article")).toBeNull();
    expect(screen.getByLabelText(labels.project)).toBeTruthy();
  });
});
