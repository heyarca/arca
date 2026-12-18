import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { WorkLog } from "../components/WorkLog";
import type { ChatActivity, WorkOutput } from "../data/contract";
import { catalogs } from "../strings/catalog";
import { LanguageProvider } from "../strings/language";

const labels = catalogs.en;
const thread = "a".repeat(64);
const longCommand = "pnpm --filter @arca/desktop exec vitest run --maxWorkers=1 " + "src/test/a-very-long-path.test.tsx ".repeat(20);

function show(rows: ChatActivity[], workOutput?: (thread: string, item: string) => Promise<WorkOutput>, copy = vi.fn(async () => {})) {
  render(<LanguageProvider><WorkLog rows={rows} running={false} threadId={thread} data={{ workOutput, copyMarkdownCode: copy }} /></LanguageProvider>);
  fireEvent.click(screen.getByRole("button", { name: new RegExp(labels.workLog) }));
  return copy;
}

it("opens a command without output and shows the whole command and a no-output state", () => {
  const read = vi.fn();
  show([{ id: "c1", type: "command_execution", status: "completed", detail: longCommand, exitCode: 0, hasOutput: false }], read);
  const row = screen.getByRole("button", { name: /Ran/ });
  expect(row.getAttribute("aria-expanded")).toBe("false");
  expect(screen.queryByText(labels.workNoOutput)).toBeNull();
  fireEvent.click(row);
  expect(row.getAttribute("aria-expanded")).toBe("true");
  const panel = document.getElementById(row.getAttribute("aria-controls")!)!;
  expect(panel.querySelector(".work-command")!.textContent).toBe(longCommand);
  expect(within(panel).getByText(labels.workNoOutput)).toBeTruthy();
  expect(within(panel).getByText(new RegExp("exit 0"))).toBeTruthy();
  expect(read).not.toHaveBeenCalled();
});

it("is a keyboard-reachable button and loads the full output on demand, once per opening", async () => {
  const output = "line\n".repeat(5000);
  const read = vi.fn(async () => ({ output, outputTruncated: false, exitCode: 1, status: "failed" }));
  const copy = show([{ id: "c2", type: "command_execution", status: "failed", detail: "pnpm test", exitCode: 1, hasOutput: true }], read);
  const row = screen.getByRole("button", { name: /Ran/ });
  expect(row.tagName).toBe("BUTTON");
  fireEvent.click(row);
  expect(screen.getByRole("status").textContent).toBe(labels.loading);
  await waitFor(() => expect(document.querySelector(".work-detail .work-output")?.textContent).toBe(output));
  expect(read).toHaveBeenCalledWith(thread, "c2");
  expect(screen.getAllByText(/exit 1/).length).toBeGreaterThan(0);
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: labels.workCopyCommand })); });
  expect(copy).toHaveBeenLastCalledWith("pnpm test");
  await act(async () => { fireEvent.click(screen.getByRole("button", { name: labels.workCopyOutput })); });
  expect(copy).toHaveBeenLastCalledWith(output);
  expect(screen.getAllByText(labels.copied)).toHaveLength(2);
  expect(read).toHaveBeenCalledTimes(1);
});

it("says when the engine cut the output and when the output could not be read", async () => {
  show([
    { id: "cut", type: "command_execution", status: "completed", detail: "cat big.log", hasOutput: true },
    { id: "gone", type: "command_execution", status: "completed", detail: "cat lost.log", hasOutput: true },
  ], async (_thread, item) => item === "cut" ? { output: "head", outputTruncated: true } : Promise.reject(new Error("unavailable")));
  for (const row of screen.getAllByRole("button", { name: /Ran/ })) fireEvent.click(row);
  expect(await screen.findByText(labels.workOutputTruncated)).toBeTruthy();
  expect(await screen.findByRole("alert")).toBeTruthy();
  expect(screen.getByRole("alert").textContent).toBe(labels.workOutputError);
});

it("keeps other rows as they were: a search row with no result stays plain text", () => {
  show([{ id: "s", type: "file_search", status: "completed", detail: "*.ts" }]);
  expect(screen.queryByRole("button", { name: /Searched files/ })).toBeNull();
});

it("lists a to-do's steps in order with their state", () => {
  show([{ id: "t1", type: "todo_list", status: "running", detail: 2, steps: [{ text: "Read the code", status: "completed" }, { text: "Write the fix", status: "running" }] }]);
  fireEvent.click(screen.getByRole("button", { name: new RegExp(labels.workTodo) }));
  const steps = [...document.querySelectorAll(".work-todo li")];
  expect(steps.map(li => [li.textContent, li.getAttribute("data-status")])).toEqual([["Read the code", "completed"], ["Write the fix", "running"]]);
});

it("keeps the open output of a running command current and stops when it finishes", async () => {
  vi.useFakeTimers({ toFake: ["setInterval", "clearInterval"] });
  let calls = 0;
  const read = vi.fn(async () => ({ output: `line ${++calls}`, outputTruncated: false, exitCode: null, status: "running" }));
  const rows: ChatActivity[] = [{ id: "run", type: "command_execution", status: "running", detail: "tail -f log", hasOutput: true }];
  const view = render(<LanguageProvider><WorkLog rows={rows} running threadId={thread} data={{ workOutput: read, copyMarkdownCode: vi.fn(async () => {}) }} /></LanguageProvider>);
  fireEvent.click(screen.getByRole("button", { name: /Ran/ }));
  await act(async () => { await vi.advanceTimersByTimeAsync(0); });
  expect(document.querySelector(".work-detail .work-output")?.textContent).toBe("line 1");
  await act(async () => { await vi.advanceTimersByTimeAsync(2100); });
  expect(document.querySelector(".work-detail .work-output")?.textContent).toBe("line 3");
  view.rerender(<LanguageProvider><WorkLog rows={[{ ...rows[0]!, status: "completed" }]} running={false} threadId={thread} data={{ workOutput: read, copyMarkdownCode: vi.fn(async () => {}) }} /></LanguageProvider>);
  await act(async () => { await vi.advanceTimersByTimeAsync(0); });
  const settled = read.mock.calls.length;
  await act(async () => { await vi.advanceTimersByTimeAsync(3000); });
  expect(read.mock.calls.length).toBe(settled);
});

it("stops a running sub-agent from its row", async () => {
  const child = "c".repeat(64);
  const stopSubagent = vi.fn(async () => {});
  render(<LanguageProvider><WorkLog rows={[{ id: "s1", type: "subagent", status: "running", detail: "Review", childThreadId: child }]} running onOpenThread={() => {}}
    threadId={thread} data={{ copyMarkdownCode: async () => {}, stopSubagent }} /></LanguageProvider>);
  fireEvent.click(screen.getByRole("button", { name: labels.workStopWorker }));
  await waitFor(() => expect(stopSubagent).toHaveBeenCalledWith(thread, child));
});
