import { render, screen, waitFor, within } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { SnapshotInsights } from "../components/SnapshotInsights";
import type { SnapshotData } from "../data/snapshots";
import { catalogs } from "../strings/catalog";
import { pickOption, selectOptions, selectTrigger } from "./select";

const labels = catalogs.en;
const day = (date: string, app: string) => ({ day: date, apps: [{ name: app, seconds: 600 }], projects: [] });

it("shows the newest day's activity and switches to the picked day", async () => {
  const api: SnapshotData = {
    status: async () => ({ mode: "on", permission: "granted", excludes: [], bytes: 1 }),
    days: vi.fn(async () => [day("2026-12-10", "Figma"), day("2026-12-09", "Xcode")]),
    onChange: () => () => {},
    enable: vi.fn(), setMode: vi.fn(), setExcludes: vi.fn(), openPermissionSettings: vi.fn(), deleteAll: vi.fn(),
  };
  render(<SnapshotInsights api={api} projectNames={[]} />);
  const panel = within(await screen.findByRole("region", { name: labels["snapshots.insights"] }));
  expect(await panel.findByText("Figma")).toBeTruthy();
  expect(selectOptions(labels["snapshots.day"])).toEqual(["Dec 10, 2026", "Dec 9, 2026"]);
  pickOption(labels["snapshots.day"], "Dec 9, 2026");
  await waitFor(() => expect(panel.getByText("Xcode")).toBeTruthy());
  expect(selectTrigger(labels["snapshots.day"]).textContent).toBe("Dec 9, 2026");
});
