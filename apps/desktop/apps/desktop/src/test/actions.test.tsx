import { act, cleanup, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { DesktopData } from "../data/contract";
import type {
  ApprovalRespondRequest, ApprovalState, ApprovalSummary, DiffFile, EventsPage, HarnessData,
  RunEvent, RunListItem, RunState, RunSummary,
} from "../data/harness";
import { Actions } from "../screens/actions/ActionsScreen";
import { interpolate } from "../components/runs/labels";
import { OwnerGenerationContext } from "../data/ownerGeneration";
import { LanguageProvider } from "../strings/language";
import { catalogs } from "../strings/catalog";

const labels = catalogs.en;
const segmentNames: Record<"needsYou" | "running" | "done", string> = {
  needsYou: catalogs.en["actionsUi.needsYou"],
  running: catalogs.en["actionsUi.running"],
  done: catalogs.en["actionsUi.done"],
};
const at = "2026-11-26T09:00:00Z";
const runId = "run-fixture";
const title = "Fix the login bug";
const desktop: Pick<DesktopData, "copyMarkdownCode" | "openMarkdownLink"> = {
  copyMarkdownCode: async () => {},
  openMarkdownLink: async () => {},
};

function summary(state: RunState = "running", id = runId): RunSummary {
  return { runId: id, projectId: "fixture-project", threadId: null, state, lastEventSequence: 0, createdAt: at, updatedAt: at };
}

function event(sequence: number, kind: RunEvent["kind"]): RunEvent {
  return { sequence, runId, at, kind };
}

function approvalSummary(state: ApprovalState): ApprovalSummary {
  return {
    approvalId: "approval-fixture",
    runId,
    state,
    action: { type: "gitPush", remote: "origin", branch: "desktop/ui-tasks", commit: "abc1234" },
    expiresAt: "2026-11-26T10:00:00Z",
  };
}

function baseEvents(): RunEvent[] {
  return [
    event(1, { type: "userMessage", text: title }),
    event(2, { type: "stateChanged", from: "queued", to: "running" }),
    event(3, { type: "agentMessage", text: "Starting on it." }),
  ];
}

// The screen opens on Needs you like the Swift pane; tests pick the segment
// that holds the fixture run.
function segmentOf(state: RunState): "needsYou" | "running" | "done" {
  if (["awaitingApproval", "needsReconciliation", "failed"].includes(state)) return "needsYou";
  if (["accepted", "queued", "running"].includes(state)) return "running";
  return "done";
}

function harnessFixture(options: {
  runs?: RunListItem[];
  events?: RunEvent[];
  runState?: RunState;
  listRuns?: HarnessData["listRuns"];
  createRun?: HarnessData["createRun"];
  getRun?: HarnessData["getRun"];
  postMessage?: HarnessData["postMessage"];
  stopRun?: HarnessData["stopRun"];
  respondApproval?: HarnessData["respondApproval"];
  subscribe?: HarnessData["subscribe"];
} = {}) {
  const subscribers = new Map<string, Array<(page: EventsPage) => void>>();
  const runState = options.runState ?? "running";
  const unused = { code: "internal", message: "unused" };
  const defaultSubscribe: HarnessData["subscribe"] = async (id, lastEventId, onItem) => {
    subscribers.set(id, [...(subscribers.get(id) ?? []), onItem]);
    const events = options.events ?? [];
    onItem(lastEventId === null
      ? { type: "snapshot", run: summary(runState, id), events }
      : { type: "events", events: events.filter((item) => item.sequence > (lastEventId ?? 0)) });
    return () => { subscribers.set(id, (subscribers.get(id) ?? []).filter((entry) => entry !== onItem)); };
  };
  const data: HarnessData = {
    listRuns: options.listRuns ?? (async () => options.runs ?? []),
    createRun: options.createRun ?? (async () => { throw unused; }),
    getRun: options.getRun ?? (async () => summary(runState)),
    subscribe: options.subscribe ?? defaultSubscribe,
    postMessage: options.postMessage ?? (async () => { throw unused; }),
    stopRun: options.stopRun ?? (async () => { throw unused; }),
    respondApproval: options.respondApproval ?? (async () => { throw unused; }),
  };
  const segment = options.runs !== undefined && options.runs.length > 0
    ? segmentOf(options.runs[0]!.run.state)
    : null;
  return {
    data,
    segment,
    emit(id: string, page: EventsPage) { for (const onItem of subscribers.get(id) ?? []) onItem(page); },
    subscriberCount(id: string) { return (subscribers.get(id) ?? []).length; },
  };
}

function renderActions(fx: ReturnType<typeof harnessFixture>) {
  return render(<LanguageProvider><Actions harness={fx.data} desktop={desktop} /></LanguageProvider>);
}

async function openRun(fx: ReturnType<typeof harnessFixture>) {
  renderActions(fx);
  if (fx.segment !== null && fx.segment !== "needsYou") {
    fireEvent.click(screen.getByRole("button", { name: segmentNames[fx.segment] }));
  }
  fireEvent.click(await screen.findByRole("button", { name: new RegExp(title) }));
  return await screen.findByRole("article");
}

describe("Actions list", () => {
  it("shows the empty state with the new run form", async () => {
    renderActions(harnessFixture());
    expect(await screen.findByText(labels.emptyRuns)).toBeTruthy();
    expect(screen.getByLabelText(labels.project)).toBeTruthy();
    expect(screen.queryByRole("article")).toBeNull();
  });

  it("lists runs with the state badge and updated time and opens the detail", async () => {
    const fx = harnessFixture({ runs: [{ run: summary("running"), title }], events: baseEvents() });
    renderActions(fx);
    fireEvent.click(screen.getByRole("button", { name: segmentNames.running }));
    const row = await screen.findByRole("button", { name: new RegExp(title) });
    expect(within(row).getByText(labels.stateRunning)).toBeTruthy();
    expect(row.querySelector("time")?.getAttribute("datetime")).toBe(at);
    fireEvent.click(row);
    const article = await screen.findByRole("article");
    expect(within(article).getByRole("heading", { name: title })).toBeTruthy();
  });

  it.each([
    [{ code: "unavailable", message: "down" }, labels.errUnavailable],
    [{ code: "somethingNew", message: "?" }, labels.loadError],
  ])("reports a failed run list with localized text per code", async (error, copy) => {
    const fx = harnessFixture({ listRuns: async () => { throw error; } });
    renderActions(fx);
    expect(await screen.findByText(copy)).toBeTruthy();
  });
});

describe("Run detail", () => {
  it("renders events in sequence order and ignores duplicates", async () => {
    const fx = harnessFixture({ runs: [{ run: summary(), title }], events: baseEvents() });
    const article = await openRun(fx);
    const timeline = within(article).getByRole("list", { name: labels.activity });
    await act(async () => {
      fx.emit(runId, { type: "events", events: [event(4, { type: "agentMessage", text: "Done." }), event(4, { type: "agentMessage", text: "Done." })] });
    });
    const items = within(timeline).getAllByRole("listitem");
    expect(items.map((item) => item.textContent)).toEqual([
      expect.stringContaining(title),
      expect.stringContaining("Queued"),
      expect.stringContaining("Starting on it."),
      expect.stringContaining("Done."),
    ]);
    await act(async () => {
      fx.emit(runId, { type: "events", events: [event(4, { type: "agentMessage", text: "Done." })] });
    });
    expect(within(timeline).getAllByRole("listitem")).toHaveLength(4);
  });

  it("replaces the local events and summary when a current snapshot arrives", async () => {
    const fx = harnessFixture({ runs: [{ run: summary(), title }], events: baseEvents() });
    const article = await openRun(fx);
    await act(async () => {
      fx.emit(runId, { type: "snapshot", run: { ...summary("stopped"), lastEventSequence: 3 }, events: [event(7, { type: "agentMessage", text: "Stopped early." })] });
    });
    const timeline = within(article).getByRole("list", { name: labels.activity });
    expect(within(timeline).getAllByRole("listitem")).toHaveLength(1);
    expect(within(article).getByText(labels.stateStopped)).toBeTruthy();
  });

  it("keeps the first user message as the title", async () => {
    const fx = harnessFixture({
      runs: [{ run: summary(), title }],
      events: [...baseEvents(), event(4, { type: "userMessage", text: "Also add tests" })],
    });
    const article = await openRun(fx);
    expect(within(article).getByRole("heading", { name: title })).toBeTruthy();
  });

  it("ignores a stale response for a run the user already left", async () => {
    let finish!: (value: RunSummary) => void;
    const fx = harnessFixture({
      runs: [{ run: summary(), title }],
      events: baseEvents(),
      getRun: async () => new Promise<RunSummary>((resolve) => { finish = resolve; }),
    });
    const article = await openRun(fx);
    expect(fx.subscriberCount(runId)).toBe(1);
    fireEvent.click(within(article).getByRole("button", { name: labels.back }));
    expect(screen.queryByRole("article")).toBeNull();
    await act(async () => { finish(summary("failed")); });
    await waitFor(() => expect(fx.subscriberCount(runId)).toBe(0));
    expect(screen.getByRole("region", { name: labels.newRun })).toBeTruthy();
  });

  it("retires run data on a fatal denial and never restores it when the retry fails", async () => {
    const getRunDenials: Array<(cause: unknown) => void> = [];
    const subscribeDenials: Array<(cause: unknown) => void> = [];
    let subscribeRound = 0;
    const fx = harnessFixture({
      runs: [{ run: summary(), title }],
      events: baseEvents(),
      getRun: async () => new Promise<RunSummary>((_resolve, reject) => { getRunDenials.push(reject); }),
      subscribe: (id, _lastEventId, onItem) => {
        subscribeRound += 1;
        if (subscribeRound === 1) {
          onItem({ type: "snapshot", run: summary("running", id), events: baseEvents() });
          return Promise.resolve(() => {});
        }
        return new Promise((_resolve, reject) => { subscribeDenials.push(reject); });
      },
    });
    const article = await openRun(fx);
    expect(within(article).getByRole("list", { name: labels.activity })).toBeTruthy();
    await act(async () => { getRunDenials[0]!({ code: "forbidden", message: "denied" }); });
    expect(within(article).getByText(labels.errForbidden)).toBeTruthy();
    expect(within(article).queryByRole("list", { name: labels.activity })).toBeNull();
    expect(within(article).queryByRole("button", { name: labels.stopRun })).toBeNull();
    expect(within(article).queryByRole("button", { name: labels.approve })).toBeNull();
    expect(within(article).queryByRole("textbox", { name: labels.talkToArca })).toBeNull();
    expect(within(article).queryByRole("heading", { name: title })).toBeNull();
    fireEvent.click(within(article).getByRole("button", { name: labels.tryAgain }));
    expect(within(article).getByText(labels.errForbidden)).toBeTruthy();
    expect(within(article).queryByRole("list", { name: labels.activity })).toBeNull();
    expect(screen.queryByText("Starting on it.")).toBeNull();
    await act(async () => {
      subscribeDenials[0]?.({ code: "forbidden", message: "denied" });
      getRunDenials[1]?.({ code: "forbidden", message: "denied" });
    });
    expect(within(article).getByText(labels.errForbidden)).toBeTruthy();
    expect(within(article).queryByRole("list", { name: labels.activity })).toBeNull();
    expect(within(article).queryByRole("button", { name: labels.stopRun })).toBeNull();
    expect(within(article).queryByRole("button", { name: labels.send })).toBeNull();
    expect(within(article).queryByRole("heading", { name: title })).toBeNull();
  });

  it("applies a terminal state change live and ignores an older getRun reply", async () => {
    let finish!: (value: RunSummary) => void;
    let deliver: ((page: EventsPage) => void) | null = null;
    const fx = harnessFixture({
      runs: [{ run: summary("running"), title }],
      getRun: async () => new Promise<RunSummary>((resolve) => { finish = resolve; }),
      subscribe: (id, _lastEventId, onItem) => {
        deliver = onItem;
        onItem({ type: "snapshot", run: { ...summary("running", id), lastEventSequence: 3 }, events: baseEvents() });
        return Promise.resolve(() => {});
      },
    });
    renderActions(fx);
    fireEvent.click(screen.getByRole("button", { name: segmentNames.running }));
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(title) }));
    const article = await screen.findByRole("article");
    expect(within(article).getByText(labels.stateRunning)).toBeTruthy();
    await act(async () => {
      deliver?.({ type: "events", events: [event(4, { type: "stateChanged", from: "running", to: "succeeded" })] });
    });
    expect(within(article).getByText(labels.stateSucceeded)).toBeTruthy();
    expect(within(article).queryByRole("button", { name: labels.stopRun })).toBeNull();
    const field = within(article).getByRole("textbox", { name: labels.talkToArca });
    expect(field.closest("fieldset")?.hasAttribute("disabled")).toBe(true);
    await act(async () => { finish(summary("running")); });
    expect(within(article).getByText(labels.stateSucceeded)).toBeTruthy();
    expect(within(article).queryByRole("button", { name: labels.stopRun })).toBeNull();
  });

  it("drops a getRun reply that arrives after a fatal denial", async () => {
    let finishGetRun!: (value: RunSummary) => void;
    const fx = harnessFixture({
      runs: [{ run: summary(), title }],
      getRun: async () => new Promise<RunSummary>((resolve) => { finishGetRun = resolve; }),
    });
    const article = await openRun(fx);
    expect(within(article).getByRole("list", { name: labels.activity })).toBeTruthy();
    await act(async () => { fx.emit(runId, { type: "error", code: "forbidden" }); });
    expect(within(article).getByText(labels.errForbidden)).toBeTruthy();
    expect(within(article).queryByRole("button", { name: labels.stopRun })).toBeNull();
    await act(async () => { finishGetRun(summary("running")); });
    expect(within(article).getByText(labels.errForbidden)).toBeTruthy();
    expect(within(article).queryByRole("button", { name: labels.stopRun })).toBeNull();
    expect(within(article).queryByRole("button", { name: labels.send })).toBeNull();
    expect(within(article).queryByRole("list", { name: labels.activity })).toBeNull();
  });

  it("retires the actions view when the owner generation changes", async () => {
    // The App keys the actions subtree by the authoritative owner generation; this test
    // re-renders with a new key exactly like that change does.
    const runsRow: RunListItem = { run: summary(), title };
    let finishStop: ((value: RunSummary) => void) | null = null;
    const listRuns = vi.fn<HarnessData["listRuns"]>()
      .mockResolvedValueOnce([runsRow])
      .mockResolvedValue([]);
    const stopRun = vi.fn<HarnessData["stopRun"]>(() => new Promise<RunSummary>((resolve) => { finishStop = resolve; }));
    const fx = harnessFixture({ runs: [runsRow], listRuns, stopRun });
    const view = render(
      <OwnerGenerationContext.Provider value={1}>
        <LanguageProvider><Actions harness={fx.data} desktop={desktop} /></LanguageProvider>
      </OwnerGenerationContext.Provider>,
    );
    fireEvent.click(screen.getByRole("button", { name: segmentNames.running }));
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(title) }));
    const article = await screen.findByRole("article");
    fireEvent.click(within(article).getByRole("button", { name: labels.stopRun }));

    // The authoritative generation moves to 2: the whole subtree is retired and
    // remounts fresh, so the parked stop reply from generation 1 never applies.
    view.rerender(
      <OwnerGenerationContext.Provider value={2}>
        <LanguageProvider><Actions key={2} harness={fx.data} desktop={desktop} /></LanguageProvider>
      </OwnerGenerationContext.Provider>,
    );
    expect(await screen.findByText(labels.emptyRuns)).toBeTruthy();
    finishStop!(summary("stopped"));
    expect(screen.queryByText(labels.stateStopped)).toBeNull();
    expect(screen.queryByRole("article")).toBeNull();
    expect(listRuns).toHaveBeenCalledTimes(2);
  });

  it("drops pages enqueued by a superseded owner generation", async () => {
    let deliver: ((page: EventsPage) => void) | null = null;
    const fx = harnessFixture({
      runs: [{ run: summary("running"), title }],
      subscribe: (id, _lastEventId, onItem) => {
        deliver = onItem;
        onItem({ type: "snapshot", ownerGeneration: 2, run: { ...summary("running", id), lastEventSequence: 3 }, events: baseEvents() });
        return Promise.resolve(() => {});
      },
    });
    render(
      <OwnerGenerationContext.Provider value={2}>
        <LanguageProvider><Actions harness={fx.data} desktop={desktop} /></LanguageProvider>
      </OwnerGenerationContext.Provider>,
    );
    fireEvent.click(screen.getByRole("button", { name: segmentNames.running }));
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(title) }));
    const article = await screen.findByRole("article");

    // A page the daemon enqueued before the owner switch is dropped.
    await act(async () => {
      deliver?.({ type: "snapshot", ownerGeneration: 1, run: { ...summary("stopped"), lastEventSequence: 3 }, events: [] });
    });
    expect(within(article).getByText(labels.stateRunning)).toBeTruthy();

    // The current owner's page applies.
    await act(async () => {
      deliver?.({ type: "events", ownerGeneration: 2, events: [event(4, { type: "stateChanged", from: "running", to: "succeeded" })] });
    });
    expect(within(article).getByText(labels.stateSucceeded)).toBeTruthy();
  });

  it("ignores a snapshot older than the applied sequence", async () => {
    let deliver: ((page: EventsPage) => void) | null = null;
    let staleSnapshot: EventsPage | null = null;
    const fx = harnessFixture({
      runs: [{ run: summary("running"), title }],
      subscribe: (id, _lastEventId, onItem) => {
        deliver = onItem;
        onItem({ type: "snapshot", run: { ...summary("running", id), lastEventSequence: 3 }, events: baseEvents() });
        staleSnapshot = { type: "snapshot", run: { ...summary("running", id), lastEventSequence: 3 }, events: baseEvents() };
        return Promise.resolve(() => {});
      },
    });
    renderActions(fx);
    fireEvent.click(screen.getByRole("button", { name: segmentNames.running }));
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(title) }));
    const article = await screen.findByRole("article");
    await act(async () => {
      deliver?.({ type: "events", events: [event(4, { type: "stateChanged", from: "running", to: "succeeded" })] });
    });
    expect(within(article).getByText(labels.stateSucceeded)).toBeTruthy();
    await act(async () => { deliver?.(staleSnapshot!); });
    expect(within(article).getByText(labels.stateSucceeded)).toBeTruthy();
    expect(within(article).queryByRole("button", { name: labels.stopRun })).toBeNull();
    const field = within(article).getByRole("textbox", { name: labels.talkToArca });
    expect(field.closest("fieldset")?.hasAttribute("disabled")).toBe(true);
    const timeline = within(article).getByRole("list", { name: labels.activity });
    expect(within(timeline).getAllByRole("listitem")).toHaveLength(4);
  });

  it("merges an older first snapshot's history while ignoring its stale summary", async () => {
    let deliver: ((page: EventsPage) => void) | null = null;
    const fx = harnessFixture({
      runs: [{ run: summary("succeeded"), title }],
      getRun: async () => ({ ...summary("succeeded"), lastEventSequence: 4 }),
      subscribe: (_id, _lastEventId, onItem) => {
        deliver = onItem;
        return Promise.resolve(() => {});
      },
    });
    renderActions(fx);
    fireEvent.click(screen.getByRole("button", { name: segmentNames.done }));
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(title) }));
    const article = await screen.findByRole("article");
    expect(within(article).getByText(labels.stateSucceeded)).toBeTruthy();
    await act(async () => {
      deliver?.({ type: "snapshot", run: { ...summary("running"), lastEventSequence: 3 }, events: baseEvents() });
    });
    await act(async () => {
      deliver?.({ type: "events", events: [event(4, { type: "stateChanged", from: "running", to: "succeeded" })] });
    });
    const timeline = within(article).getByRole("list", { name: labels.activity });
    const items = within(timeline).getAllByRole("listitem");
    expect(items.map((item) => item.textContent)).toEqual([
      expect.stringContaining(title),
      expect.stringContaining("Queued"),
      expect.stringContaining("Starting on it."),
      expect.stringContaining("Succeeded"),
    ]);
    expect(within(article).getByRole("heading", { name: title })).toBeTruthy();
    expect(within(article).getByText(labels.stateSucceeded)).toBeTruthy();
    expect(within(article).queryByRole("button", { name: labels.stopRun })).toBeNull();
    const field = within(article).getByRole("textbox", { name: labels.talkToArca });
    expect(field.closest("fieldset")?.hasAttribute("disabled")).toBe(true);
  });

  it("keeps the pending decision until its own reply settles", async () => {
    const completions: Array<(value: ApprovalSummary) => void> = [];
    const respondApproval = vi.fn(async () => new Promise<ApprovalSummary>((resolve) => { completions.push(resolve); }));
    const fx = harnessFixture({
      runs: [{ run: summary("awaitingApproval"), title }],
      events: [...baseEvents(), event(4, { type: "approvalRequested", approval: approvalSummary("pending") })],
      respondApproval,
    });
    const article = await openRun(fx);
    fireEvent.click(await within(article).findByRole("button", { name: labels.approve }));
    expect((within(article).getByRole("button", { name: labels.approve }) as HTMLButtonElement).disabled).toBe(true);
    await act(async () => { fx.emit(runId, { type: "error", code: "forbidden" }); });
    fireEvent.click(within(article).getByRole("button", { name: labels.tryAgain }));
    fireEvent.click(await within(article).findByRole("button", { name: labels.reject }));
    expect((within(article).getByRole("button", { name: labels.approve }) as HTMLButtonElement).disabled).toBe(true);
    expect((within(article).getByRole("button", { name: labels.reject }) as HTMLButtonElement).disabled).toBe(true);
    await act(async () => { completions[0]?.({ ...approvalSummary("pending"), state: "approved" as ApprovalState }); });
    expect(within(article).queryByText(labels.approvalApproved)).toBeNull();
    expect((within(article).getByRole("button", { name: labels.reject }) as HTMLButtonElement).disabled).toBe(true);
    await act(async () => { completions[1]?.({ ...approvalSummary("pending"), state: "rejected" as ApprovalState }); });
    expect(await within(article).findByText(labels.approvalRejected)).toBeTruthy();
    expect((within(article).getByRole("button", { name: labels.approve }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("applies a terminal failed receipt after a sequenced executing outcome", async () => {
    let settleApprove!: (value: ApprovalSummary) => void;
    const respondApproval = vi.fn(async () => new Promise<ApprovalSummary>((resolve) => { settleApprove = resolve; }));
    const fx = harnessFixture({
      runs: [{ run: summary("awaitingApproval"), title }],
      events: [...baseEvents(), event(4, { type: "approvalRequested", approval: approvalSummary("pending") })],
      respondApproval,
    });
    const article = await openRun(fx);
    fireEvent.click(await within(article).findByRole("button", { name: labels.approve }));
    await act(async () => {
      fx.emit(runId, { type: "events", events: [
        event(5, { type: "approvalResolved", approvalId: "approval-fixture", state: "executing" }),
        event(6, { type: "stateChanged", from: "awaitingApproval", to: "stopped" }),
      ] });
    });
    expect(await within(article).findByText(labels.approvalExecuting)).toBeTruthy();
    expect(within(article).getByText(labels.stateStopped)).toBeTruthy();
    await act(async () => { settleApprove({ ...approvalSummary("pending"), state: "failed" as ApprovalState }); });
    expect(await within(article).findByText(labels.stateFailed)).toBeTruthy();
    expect(within(article).queryByText(labels.approvalExecuting)).toBeNull();
    expect((within(article).getByRole("button", { name: labels.approve }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("ignores a stale executing receipt after a sequenced failed outcome", async () => {
    let settleApprove!: (value: ApprovalSummary) => void;
    const respondApproval = vi.fn(async () => new Promise<ApprovalSummary>((resolve) => { settleApprove = resolve; }));
    const fx = harnessFixture({
      runs: [{ run: summary("awaitingApproval"), title }],
      events: [...baseEvents(), event(4, { type: "approvalRequested", approval: approvalSummary("pending") })],
      respondApproval,
    });
    const article = await openRun(fx);
    fireEvent.click(await within(article).findByRole("button", { name: labels.approve }));
    await act(async () => {
      fx.emit(runId, { type: "events", events: [event(5, { type: "approvalResolved", approvalId: "approval-fixture", state: "failed" })] });
    });
    expect(await within(article).findByText(labels.stateFailed)).toBeTruthy();
    await act(async () => { settleApprove({ ...approvalSummary("pending"), state: "executing" as ApprovalState }); });
    expect(within(article).getByText(labels.stateFailed)).toBeTruthy();
    expect(within(article).queryByText(labels.approvalExecuting)).toBeNull();
    expect((within(article).getByRole("button", { name: labels.approve }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("lets a sequenced outcome replace an executing reply override", async () => {
    const respondApproval = vi.fn(async () => ({ ...approvalSummary("pending"), state: "executing" as ApprovalState }));
    const fx = harnessFixture({
      runs: [{ run: summary("awaitingApproval"), title }],
      events: [...baseEvents(), event(4, { type: "approvalRequested", approval: approvalSummary("pending") })],
      respondApproval,
    });
    const article = await openRun(fx);
    fireEvent.click(await within(article).findByRole("button", { name: labels.approve }));
    expect(await within(article).findByText(labels.approvalExecuting)).toBeTruthy();
    await act(async () => {
      fx.emit(runId, { type: "events", events: [event(5, { type: "approvalResolved", approvalId: "approval-fixture", state: "failed" })] });
    });
    expect(await within(article).findByText(labels.stateFailed)).toBeTruthy();
    expect(within(article).queryByText(labels.approvalExecuting)).toBeNull();
    expect((within(article).getByRole("button", { name: labels.approve }) as HTMLButtonElement).disabled).toBe(true);
    expect((within(article).getByRole("button", { name: labels.reject }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("detaches the active stream when a fatal getRun denial retires the view", async () => {
    let deny!: (cause: unknown) => void;
    const fx = harnessFixture({
      runs: [{ run: summary(), title }],
      events: baseEvents(),
      getRun: async () => new Promise<RunSummary>((_resolve, reject) => { deny = reject; }),
    });
    const article = await openRun(fx);
    expect(fx.subscriberCount(runId)).toBe(1);
    await act(async () => { deny({ code: "forbidden", message: "denied" }); });
    expect(within(article).getByText(labels.errForbidden)).toBeTruthy();
    await waitFor(() => expect(fx.subscriberCount(runId)).toBe(0));
  });

  it("ignores a delayed getRun reply older than the applied stream state", async () => {
    let finish!: (value: RunSummary) => void;
    let deliver: ((page: EventsPage) => void) | null = null;
    const fx = harnessFixture({
      runs: [{ run: summary("running"), title }],
      getRun: async () => new Promise<RunSummary>((resolve) => { finish = resolve; }),
      subscribe: (id, _lastEventId, onItem) => {
        deliver = onItem;
        onItem({ type: "snapshot", run: { ...summary("running", id), lastEventSequence: 3 }, events: baseEvents() });
        return Promise.resolve(() => {});
      },
    });
    renderActions(fx);
    fireEvent.click(screen.getByRole("button", { name: segmentNames.running }));
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(title) }));
    const article = await screen.findByRole("article");
    await act(async () => {
      deliver?.({ type: "events", events: [event(4, { type: "stateChanged", from: "running", to: "succeeded" })] });
    });
    expect(within(article).getByText(labels.stateSucceeded)).toBeTruthy();
    await act(async () => { finish({ ...summary("running"), lastEventSequence: 3 }); });
    expect(within(article).getByText(labels.stateSucceeded)).toBeTruthy();
    expect(within(article).queryByRole("button", { name: labels.stopRun })).toBeNull();
    const field = within(article).getByRole("textbox", { name: labels.talkToArca });
    expect(field.closest("fieldset")?.hasAttribute("disabled")).toBe(true);
  });

  it("ignores a delayed postMessage reply older than the applied stream state", async () => {
    let finishSend!: (value: RunSummary) => void;
    let deliver: ((page: EventsPage) => void) | null = null;
    const fx = harnessFixture({
      runs: [{ run: summary("running"), title }],
      events: baseEvents(),
      postMessage: async () => new Promise<RunSummary>((resolve) => { finishSend = resolve; }),
      subscribe: (id, _lastEventId, onItem) => {
        deliver = onItem;
        onItem({ type: "snapshot", run: { ...summary("running", id), lastEventSequence: 3 }, events: baseEvents() });
        return Promise.resolve(() => {});
      },
    });
    renderActions(fx);
    fireEvent.click(screen.getByRole("button", { name: segmentNames.running }));
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(title) }));
    const article = await screen.findByRole("article");
    const field = within(article).getByRole("textbox", { name: labels.talkToArca });
    fireEvent.input(field, { target: { value: "Please also update the docs" } });
    fireEvent.click(within(article).getByRole("button", { name: labels.send }));
    await act(async () => {
      deliver?.({ type: "events", events: [event(4, { type: "stateChanged", from: "running", to: "succeeded" })] });
    });
    expect(within(article).getByText(labels.stateSucceeded)).toBeTruthy();
    await act(async () => { finishSend({ ...summary("running"), lastEventSequence: 3 }); });
    expect(within(article).getByText(labels.stateSucceeded)).toBeTruthy();
    expect(within(article).queryByRole("button", { name: labels.stopRun })).toBeNull();
    expect(field.closest("fieldset")?.hasAttribute("disabled")).toBe(true);
  });
});

describe("Workflow graph", () => {
  it("shows the fixed steps with the latest status and adds conditional steps", async () => {
    const fx = harnessFixture({
      runs: [{ run: summary(), title }],
      events: [
        ...baseEvents(),
        event(4, { type: "workflowStep", step: "intake", status: "succeeded" }),
        event(5, { type: "workflowStep", step: "edit", status: "running" }),
        event(6, { type: "workflowStep", step: "approval", status: "pending" }),
      ],
    });
    const article = await openRun(fx);
    const graph = within(article).getByRole("list", { name: labels.workflow });
    const steps = within(graph).getAllByRole("listitem");
    expect(steps.map((step) => step.getAttribute("data-step"))).toEqual(
      ["intake", "worktree", "edit", "test", "review", "approval"],
    );
    expect(graph.querySelector('li[data-step="pullRequest"]')).toBeNull();
    expect(steps.find((step) => step.getAttribute("data-step") === "intake")?.textContent).toContain(labels.stateSucceeded);
    expect(steps.find((step) => step.getAttribute("data-step") === "edit")?.textContent).toContain(labels.stateRunning);
    expect(steps.find((step) => step.getAttribute("data-step") === "worktree")?.textContent).toContain(labels.stepPending);
  });
});

describe("Untitled runs", () => {
  it("derives the title from the run text and falls back to the generic label only when there is none", async () => {
    const fx = harnessFixture({ runs: [{ run: summary(), title: null }], events: baseEvents() });
    renderActions(fx);
    fireEvent.click(screen.getByRole("button", { name: segmentNames.running }));
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(labels.untitledRun) }));
    const article = await screen.findByRole("article");
    expect(await within(article).findByRole("heading", { name: title })).toBeTruthy();
    await waitFor(() => expect(screen.queryByText(labels.untitledRun)).toBeNull());

    cleanup();
    const empty = harnessFixture({ runs: [{ run: summary(), title: null }], events: [event(1, { type: "stateChanged", from: "queued", to: "running" })] });
    renderActions(empty);
    fireEvent.click(screen.getByRole("button", { name: segmentNames.running }));
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(labels.untitledRun) }));
    expect(await screen.findByRole("heading", { name: labels.untitledRun })).toBeTruthy();
  });
});

describe("Diff viewer", () => {
  it("lists files with counts and colored patch lines", async () => {
    const files: DiffFile[] = [
      { path: "src/app.ts", additions: 3, deletions: 1, patch: "@@ -1,2 +1,4 @@\n context line\n-removed line\n+added one\n+added two\n+added three" },
      { path: "docs/readme.md", additions: 1, deletions: 0, patch: null },
    ];
    const fx = harnessFixture({ runs: [{ run: summary(), title }], events: [...baseEvents(), event(4, { type: "diffAvailable", files })] });
    renderActions(fx);
    fireEvent.click(screen.getByRole("button", { name: segmentNames.running }));
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(title) }));
    const diff = await screen.findByRole("region", { name: labels.changes });
    expect(within(diff).getByText("src/app.ts")).toBeTruthy();
    expect(within(diff).getByText("+3")).toBeTruthy();
    expect(within(diff).getByText("-1")).toBeTruthy();
    expect(within(diff).getByText("+1")).toBeTruthy();
    expect(within(diff).getByText("-0")).toBeTruthy();
    const container = document;
    expect(container.querySelectorAll('.diff-line[data-line="added"]')).toHaveLength(3);
    expect(container.querySelectorAll('.diff-line[data-line="removed"]')).toHaveLength(1);
    expect(container.querySelectorAll('.diff-line[data-line="context"]')).toHaveLength(1);
    expect(container.querySelectorAll(".diff-patch")).toHaveLength(1);
    expect(within(diff).getAllByText(labels.patchUnavailable)).toHaveLength(1);
  });

  it("shows unknown for unreported counts and old to new for renames", async () => {
    const files: DiffFile[] = [
      { path: "src/renamed.ts", oldPath: "src/original.ts", additions: null, deletions: null, patch: null },
      { path: "src/touched.ts", additions: null, deletions: null, patch: null },
    ];
    const fx = harnessFixture({ runs: [{ run: summary(), title }], events: [...baseEvents(), event(4, { type: "diffAvailable", files })] });
    renderActions(fx);
    fireEvent.click(screen.getByRole("button", { name: segmentNames.running }));
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(title) }));
    const diff = await screen.findByRole("region", { name: labels.changes });
    const rename = interpolate(labels.renamePath, { old: "src/original.ts", new: "src/renamed.ts" });
    expect(within(diff).getByText(rename)).toBeTruthy();
    expect(within(diff).getAllByText(labels.countUnknown)).toHaveLength(4);
    expect(within(diff).queryByText("+0")).toBeNull();
    expect(within(diff).queryByText("-0")).toBeNull();
    expect(within(diff).getAllByText(labels.patchUnavailable)).toHaveLength(2);
    expect(document.querySelectorAll(".diff-patch")).toHaveLength(0);
  });

  it.each([
    ["en", catalogs.en.patchUnavailable],
    ["ko", catalogs.ko.patchUnavailable],
  ] as const)("treats an empty or blank patch as missing (%s)", async (language, note) => {
    localStorage.setItem("appLanguage", language);
    const catalog = catalogs[language];
    const files: DiffFile[] = [
      { path: "src/empty.ts", additions: 1, deletions: 1, patch: "" },
      { path: "src/blank.ts", additions: 0, deletions: 0, patch: "   \n  " },
    ];
    const fx = harnessFixture({ runs: [{ run: summary(), title }], events: [...baseEvents(), event(4, { type: "diffAvailable", files })] });
    renderActions(fx);
    fireEvent.click(screen.getByRole("button", { name: catalog["actionsUi.running"] }));
    fireEvent.click(await screen.findByRole("button", { name: new RegExp(title) }));
    const diff = await screen.findByRole("region", { name: catalog.changes });
    expect(within(diff).getAllByText(note)).toHaveLength(2);
    expect(document.querySelectorAll(".diff-patch")).toHaveLength(0);
  });
});

describe("Approval card", () => {
  function openWithApproval(respondApproval: HarnessData["respondApproval"]) {
    const fx = harnessFixture({
      runs: [{ run: summary("awaitingApproval"), title }],
      events: [...baseEvents(), event(4, { type: "approvalRequested", approval: approvalSummary("pending") })],
      respondApproval,
    });
    return openRun(fx);
  }

  it("approves with a stable idempotency key across retries and disables the buttons", async () => {
    const keys: string[] = [];
    const respondApproval = vi.fn(async (_approvalId: string, request: ApprovalRespondRequest) => {
      keys.push(request.idempotencyKey);
      if (keys.length === 1) throw { code: "unavailable", message: "first attempt fails" };
      return { ...approvalSummary("pending"), state: "approved" as ApprovalState };
    });
    const article = await openWithApproval(respondApproval);
    const approve = await within(article).findByRole("button", { name: labels.approve });
    fireEvent.click(approve);
    expect(await within(article).findByText(labels.errUnavailable)).toBeTruthy();
    fireEvent.click(within(article).getByRole("button", { name: labels.approve }));
    expect(await within(article).findByText(labels.approvalApproved)).toBeTruthy();
    expect(respondApproval).toHaveBeenCalledTimes(2);
    expect(respondApproval.mock.calls.map(([id]) => id)).toEqual(["approval-fixture", "approval-fixture"]);
    expect(keys[0]).toBeTruthy();
    expect(keys).toEqual([keys[0], keys[0]]);
    expect((within(article).getByRole("button", { name: labels.approve }) as HTMLButtonElement).disabled).toBe(true);
    expect((within(article).getByRole("button", { name: labels.reject }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("rejects once and shows the rejected state", async () => {
    const respondApproval = vi.fn(async (_approvalId: string, request: ApprovalRespondRequest) => {
      expect(request.decision).toBe("reject");
      return { ...approvalSummary("pending"), state: "rejected" as ApprovalState };
    });
    const article = await openWithApproval(respondApproval);
    fireEvent.click(await within(article).findByRole("button", { name: labels.reject }));
    expect(await within(article).findByText(labels.approvalRejected)).toBeTruthy();
    expect(respondApproval).toHaveBeenCalledTimes(1);
    expect((within(article).getByRole("button", { name: labels.approve }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("shows the expired state without buttons after an expiry event", async () => {
    const fx = harnessFixture({
      runs: [{ run: summary("awaitingApproval"), title }],
      events: [
        ...baseEvents(),
        event(4, { type: "approvalRequested", approval: approvalSummary("pending") }),
        event(5, { type: "approvalResolved", approvalId: "approval-fixture", state: "expired" }),
      ],
    });
    const article = await openRun(fx);
    expect(await within(article).findByText(labels.approvalExpired)).toBeTruthy();
    expect((within(article).getByRole("button", { name: labels.approve }) as HTMLButtonElement).disabled).toBe(true);
    expect((within(article).getByRole("button", { name: labels.reject }) as HTMLButtonElement).disabled).toBe(true);
  });

  it("reports an approval failure with localized text per code", async () => {
    const respondApproval = vi.fn(async () => { throw { code: "approvalExpired", message: "gone" }; });
    const article = await openWithApproval(respondApproval);
    fireEvent.click(await within(article).findByRole("button", { name: labels.approve }));
    expect(await within(article).findByText(labels.errApprovalExpired)).toBeTruthy();
    expect((within(article).getByRole("button", { name: labels.reject }) as HTMLButtonElement).disabled).toBe(false);
  });
});

describe("Stop and follow-up messages", () => {
  it("stops a run through stopRun and hides the button once terminal", async () => {
    const stopRun = vi.fn<HarnessData["stopRun"]>(async () => ({ ...summary("stopped"), lastEventSequence: 4 }));
    const fx = harnessFixture({ runs: [{ run: summary(), title }], events: baseEvents(), stopRun });
    const article = await openRun(fx);
    fireEvent.click(within(article).getByRole("button", { name: labels.stopRun }));
    expect(await within(article).findByText(labels.stateStopped)).toBeTruthy();
    expect(within(article).queryByRole("button", { name: labels.stopRun })).toBeNull();
    expect(stopRun).toHaveBeenCalledTimes(1);
  });

  it("has no stop button and a locked composer for a terminal run", async () => {
    const terminalEvents = [
      event(1, { type: "userMessage", text: title }),
      event(2, { type: "stateChanged", from: "queued", to: "running" }),
      event(3, { type: "stateChanged", from: "running", to: "succeeded" }),
    ];
    const fx = harnessFixture({ runs: [{ run: summary("succeeded"), title }], events: terminalEvents, runState: "succeeded" });
    const article = await openRun(fx);
    expect(within(article).queryByRole("button", { name: labels.stopRun })).toBeNull();
    const field = within(article).getByRole("textbox", { name: labels.talkToArca }) as HTMLTextAreaElement;
    expect(field.closest("fieldset")?.hasAttribute("disabled")).toBe(true);
  });

  it("sends a follow-up message through postMessage", async () => {
    const postMessage = vi.fn<HarnessData["postMessage"]>(async () => ({ ...summary("running"), lastEventSequence: 4 }));
    const fx = harnessFixture({ runs: [{ run: summary(), title }], events: baseEvents(), postMessage });
    const article = await openRun(fx);
    const field = within(article).getByRole("textbox", { name: labels.talkToArca });
    fireEvent.input(field, { target: { value: "Please also update the docs" } });
    fireEvent.click(within(article).getByRole("button", { name: labels.send }));
    await waitFor(() => expect(postMessage).toHaveBeenCalledTimes(1));
    const [id, request] = postMessage.mock.calls[0]!;
    expect(id).toBe(runId);
    expect(request.text).toBe("Please also update the docs");
    expect(typeof request.idempotencyKey).toBe("string");
  });
});

describe("New run form", () => {
  it("requires a project before creating a run", async () => {
    const createRun = vi.fn(async () => summary("accepted", "run-new"));
    const fx = harnessFixture({ runs: [], createRun });
    renderActions(fx);
    const field = await screen.findByRole("textbox", { name: labels.talkToArca });
    fireEvent.input(field, { target: { value: "Ship the fix" } });
    fireEvent.click(screen.getByRole("button", { name: labels.send }));
    expect(await screen.findByText(labels.projectRequired)).toBeTruthy();
    expect(createRun).not.toHaveBeenCalled();
  });

  it("renders one finished card: no repeated title, a labeled project field and the full composer", async () => {
    renderActions(harnessFixture({ runs: [] }));
    const form = await screen.findByRole("region", { name: labels.newRun });
    // The list's New run button already names the pane; the card adds no second title.
    expect(within(form).queryByRole("heading")).toBeNull();
    expect(screen.queryAllByRole("heading", { name: labels.newRun })).toHaveLength(0);
    expect(within(form).getByRole("textbox", { name: labels.project })).toBeTruthy();
    // The same two-row composer as Chat: writing row over the toolbar with Send.
    const composer = within(form).getByRole("textbox", { name: labels.talkToArca }).closest(".composer");
    expect(composer?.querySelector(".composer-writing-row + .composer-tools")).toBeTruthy();
    expect(within(form).getByRole("button", { name: labels.send })).toBeTruthy();
  });

  it("creates a run and opens its detail", async () => {
    const createRun = vi.fn<HarnessData["createRun"]>(async () => summary("accepted", "run-new"));
    const fx = harnessFixture({ runs: [], createRun });
    renderActions(fx);
    fireEvent.change(await screen.findByLabelText(labels.project), { target: { value: "fixture-project" } });
    const field = screen.getByRole("textbox", { name: labels.talkToArca });
    fireEvent.input(field, { target: { value: "Ship the fix" } });
    fireEvent.click(screen.getByRole("button", { name: labels.send }));
    expect(await screen.findByRole("article")).toBeTruthy();
    expect(createRun).toHaveBeenCalledTimes(1);
    const [projectId, text, key] = createRun.mock.calls[0]!;
    expect(projectId).toBe("fixture-project");
    expect(text).toBe("Ship the fix");
    expect(typeof key).toBe("string");
    expect(screen.getByRole("button", { name: new RegExp("Ship the fix") })).toBeTruthy();
  });
});
