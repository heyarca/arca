import { fireEvent, render, screen, waitFor } from "@testing-library/react";
import { describe, expect, it, vi } from "vitest";
import type { BrowserData } from "../data/browser";
import { Browser } from "../screens/Browser";
import { catalogs } from "../strings/catalog";

const labels = catalogs.en;

function fakeData() {
  const openUrl = vi.fn<(url: string) => Promise<void>>(async () => {});
  return { openUrl } satisfies BrowserData;
}

const addressField = () =>
  screen.getByRole("textbox", { name: labels["browserUi.addressPlaceholder"] }) as HTMLInputElement;
const button = (name: string) => screen.getByRole<HTMLButtonElement>("button", { name });

async function openAddress(data: BrowserData, value: string) {
  fireEvent.change(addressField(), { target: { value } });
  fireEvent.click(button(labels["browserUi.go"]));
  if (value.startsWith("https://")) {
    await waitFor(() => expect(data.openUrl).toHaveBeenCalled());
  }
}

describe("Browser launcher", () => {
  it("renders the address bar and the empty recent list", () => {
    const data = fakeData();
    render(<Browser data={data} />);
    expect(addressField()).toBeTruthy();
    expect(button(labels["browserUi.back"]).disabled).toBe(true);
    expect(button(labels["browserUi.forward"]).disabled).toBe(true);
    expect(screen.getByRole("region", { name: labels["browserUi.recent"] })).toBeTruthy();
    expect(screen.getByText(labels["browserUi.recentEmpty"])).toBeTruthy();
    expect(button(labels["browserUi.go"]).disabled).toBe(true);
    expect(data.openUrl).not.toHaveBeenCalled();
  });

  it.each([
    ["http://example.test/notes"],
    ["javascript:alert(1)"],
    ["file:///tmp/notes"],
    ["data:text/plain,notes"],
    ["example.test/notes"],
  ])("refuses %s without calling the command", async (address) => {
    const data = fakeData();
    render(<Browser data={data} />);
    fireEvent.change(addressField(), { target: { value: address } });
    fireEvent.click(button(labels["browserUi.go"]));
    expect(await screen.findByText(labels["browserUi.invalidAddress"])).toBeTruthy();
    expect(data.openUrl).not.toHaveBeenCalled();
  });

  it("opens https addresses in their own window and lists them as recent", async () => {
    const data = fakeData();
    render(<Browser data={data} />);
    await openAddress(data, "https://example.test/notes");
    expect(await screen.findByText("https://example.test/notes")).toBeTruthy();
    expect(screen.queryByRole("status")).toBeNull();
    await openAddress(data, "https://example.test");
    expect(data.openUrl).toHaveBeenCalledWith("https://example.test/");
    const rows = screen.getAllByRole("listitem").map((row) => row.textContent);
    expect(rows).toEqual(["https://example.test/", "https://example.test/notes"]);
  });

  it("shows the opening indicator while the command is pending", async () => {
    let finish!: () => void;
    const data = fakeData();
    data.openUrl.mockImplementationOnce(() => new Promise((resolve) => { finish = resolve; }));
    render(<Browser data={data} />);
    await openAddress(data, "https://example.test/notes");
    expect(screen.getByRole("status").textContent).toBe(labels["browserUi.opening"]);
    await waitFor(() => expect(button(labels["browserUi.go"]).disabled).toBe(true));
    finish();
    expect(await screen.findByText("https://example.test/notes")).toBeTruthy();
    expect(screen.queryByRole("status")).toBeNull();
  });

  it("reports invalid links and window failures from the command", async () => {
    const data = fakeData();
    data.openUrl.mockRejectedValueOnce({ kind: "invalidLink" });
    render(<Browser data={data} />);
    await openAddress(data, "https://example.test/notes");
    expect(await screen.findByText(labels["invalidLink"])).toBeTruthy();
    data.openUrl.mockRejectedValueOnce({ kind: "browserWindow" });
    await openAddress(data, "https://example.test/other");
    expect(await screen.findByText(labels["browserUi.windowError"])).toBeTruthy();
  });

  it("walks back and forward through the launcher trail", async () => {
    const data = fakeData();
    render(<Browser data={data} />);
    await openAddress(data, "https://first.test/");
    await openAddress(data, "https://second.test/");
    expect(data.openUrl).toHaveBeenCalledTimes(2);
    const back = button(labels["browserUi.back"]);
    const forward = button(labels["browserUi.forward"]);
    expect(back.disabled).toBe(false);
    expect(forward.disabled).toBe(true);
    fireEvent.click(back);
    await waitFor(() => expect(data.openUrl).toHaveBeenCalledTimes(3));
    expect(data.openUrl).toHaveBeenLastCalledWith("https://first.test/");
    await waitFor(() => expect(addressField().value).toBe("https://first.test/"));
    expect(back.disabled).toBe(true);
    expect(forward.disabled).toBe(false);
    fireEvent.click(forward);
    await waitFor(() => expect(data.openUrl).toHaveBeenCalledTimes(4));
    expect(data.openUrl).toHaveBeenLastCalledWith("https://second.test/");
    expect(back.disabled).toBe(false);
    expect(forward.disabled).toBe(true);
  });
});
