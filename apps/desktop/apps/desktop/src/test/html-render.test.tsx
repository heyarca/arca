import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it } from "vitest";
import { HtmlRenders } from "../components/HtmlRender";
import { catalogs } from "../strings/catalog";

const labels = catalogs.en;
it("shows each published visual from its HTML in a sandboxed srcdoc frame (no address), at its height, and toggles full screen", async () => {
  const rows = [
    { id: "a", type: "dynamic_tool" as const, htmlRender: { id: "t-1-html", title: "Revenue by month", height: 420 } },
    { id: "b", type: "command_execution" as const, detail: "ls" },
  ];
  const asked: string[] = [];
  render(<HtmlRenders rows={rows} load={async (id) => { asked.push(id); return "<h1>Revenue</h1>"; }} />);
  const frame = await screen.findByTitle("Revenue by month");
  expect(asked).toEqual(["t-1-html"]);
  expect(frame.getAttribute("sandbox")).toBe("allow-scripts allow-popups");
  expect(frame.getAttribute("srcdoc")).toBe("<h1>Revenue</h1>");
  expect(frame.hasAttribute("src")).toBe(false);
  expect(frame.getAttribute("style")).toContain("height: 420px");
  fireEvent.click(screen.getByRole("button", { name: labels.renderFull }));
  expect(frame.closest("figure")?.hasAttribute("data-full")).toBe(true);
  fireEvent.keyDown(frame, { key: "Escape" });
  expect(frame.closest("figure")?.hasAttribute("data-full")).toBe(false);
  expect(document.querySelectorAll("iframe")).toHaveLength(1);
});

it("shows nothing for a visual whose page can't be read", async () => {
  const rows = [{ id: "a", type: "dynamic_tool" as const, htmlRender: { id: "gone", title: "Gone", height: 100 } }];
  render(<HtmlRenders rows={rows} load={async () => { throw new Error("unknown visual"); }} />);
  await new Promise(r => setTimeout(r, 0));
  expect(screen.queryByTitle("Gone")).toBeNull();
});
