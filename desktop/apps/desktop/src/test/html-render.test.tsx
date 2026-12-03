import { fireEvent, render, screen } from "@testing-library/react";
import { expect, it } from "vitest";
import { HtmlRenders } from "../components/HtmlRender";
import { catalogs } from "../strings/catalog";

const labels = catalogs.en;
it("shows each published visual in a sandboxed frame at its height and toggles full screen", () => {
  const rows = [
    { id: "a", type: "dynamic_tool" as const, htmlRender: { id: "t-1-html", title: "Revenue by month", height: 420 } },
    { id: "b", type: "command_execution" as const, detail: "ls" },
  ];
  render(<HtmlRenders rows={rows} src={(id) => `http://127.0.0.1:1/p/v3/chat/threads/t/renders/${id}`} />);
  const frame = screen.getByTitle("Revenue by month");
  expect(frame.getAttribute("sandbox")).toBe("allow-scripts allow-popups");
  expect(frame.getAttribute("src")).toBe("http://127.0.0.1:1/p/v3/chat/threads/t/renders/t-1-html");
  expect(frame.getAttribute("style")).toContain("height: 420px");
  fireEvent.click(screen.getByRole("button", { name: labels.renderFull }));
  expect(frame.closest("figure")?.hasAttribute("data-full")).toBe(true);
  fireEvent.keyDown(frame, { key: "Escape" });
  expect(frame.closest("figure")?.hasAttribute("data-full")).toBe(false);
  expect(document.querySelectorAll("iframe")).toHaveLength(1);
});
