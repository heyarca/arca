import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it, vi } from "vitest";
import { PreviewPanel } from "../components/PreviewPanel";
import { fixtureData } from "./fixtures";

it("opens the current preview in the system browser when the user clicks Open in browser", () => {
  const openMarkdownLink = vi.fn(async () => {});
  const current = "http://localhost:3000/docs";
  render(<PreviewPanel initial={current} data={fixtureData({ openMarkdownLink })} onClose={() => {}} />);
  expect(openMarkdownLink).not.toHaveBeenCalled();
  fireEvent.click(screen.getByRole("button", { name: "Open in browser" }));
  expect(openMarkdownLink).toHaveBeenCalledExactlyOnceWith(current);
});

it("opens new URLs in tabs, reuses a tab for the same server, offers running servers and sizes the page", async () => {
  const { act, waitFor } = await import("@testing-library/react");
  const { catalogs } = await import("../strings/catalog");
  const labels = catalogs.en;
  const localServers = vi.fn(async () => ({ servers: [
    { url: "http://localhost:3000/", port: 3000, processName: "node", fromTerminal: true, fromAgent: false },
    { url: "http://127.0.0.1:5173/", port: 5173, processName: "vite", fromTerminal: false, fromAgent: true }] }));
  const data = fixtureData({ localServers });
  const view = (url: string) => <PreviewPanel initial={url} data={data} onClose={() => {}} />;
  const { rerender, container } = render(view("http://localhost:3000/"));
  const offer = await screen.findByRole("button", { name: ":5173 vite" });
  expect(screen.queryByRole("button", { name: ":3000 node" })).toBeNull();
  fireEvent.click(offer);
  expect(screen.getAllByRole("tab").map(tab => tab.textContent)).toEqual(["localhost:3000", "127.0.0.1:5173"]);
  expect(screen.getByRole("tab", { name: "127.0.0.1:5173" }).getAttribute("aria-selected")).toBe("true");
  await act(async () => { rerender(view("http://localhost:3000/")); });
  rerender(view("http://localhost:3000/again"));
  rerender(view("http://localhost:3000/"));
  await waitFor(() => expect(screen.getAllByRole("tab")).toHaveLength(3));
  fireEvent.click(screen.getByRole("radio", { name: labels.previewPhone }));
  const visible = [...container.querySelectorAll<HTMLElement>(".preview-tab-body")].find(el => !el.hidden)!;
  expect(visible.querySelector("webview")?.getAttribute("style")).toContain("width: 390px");
  fireEvent.click(screen.getByRole("button", { name: labels.previewCloseTab.replace("{name}", "127.0.0.1:5173") }));
  expect(screen.getAllByRole("tab")).toHaveLength(2);
});
