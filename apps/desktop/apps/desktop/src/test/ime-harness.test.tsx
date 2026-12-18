import { fireEvent, render, screen, within } from "@testing-library/react";
import { expect, it } from "vitest";
import { imeHarnessMarker, ImeHarness } from "../harness/ImeHarness";
import { catalogs } from "../strings/catalog";

it("logs production composer sends in order, without sending on IME commit", () => {
  render(<ImeHarness />);
  const harness = screen.getByTestId(imeHarnessMarker);
  const region = within(harness).getByTestId("arca-e2e-ime-editor");
  const field = within(region).getByRole<HTMLTextAreaElement>("textbox");
  const log = within(harness).getByTestId("arca-e2e-ime-sends");
  const enter = { key: "Enter", keyCode: 13 };

  fireEvent.compositionStart(field);
  fireEvent.compositionEnd(field);
  fireEvent.input(field, { target: { value: "한글 입력" } });
  fireEvent.keyDown(field, enter);
  expect(within(log).queryByRole("listitem")).toBeNull();
  fireEvent.keyUp(field, enter);
  fireEvent.keyDown(field, enter);
  fireEvent.input(field, { target: { value: "Second draft" } });
  fireEvent.click(within(region).getByRole("button", { name: catalogs.en.send }));

  const entries = within(log).getAllByRole("listitem");
  expect(entries.map((entry) => entry.querySelector("pre")?.textContent)).toEqual(["한글 입력", "Second draft"]);
  for (const entry of entries) {
    expect(entry.querySelector("time")?.dateTime).toMatch(/^\d{4}-\d{2}-\d{2}T/);
    expect(entry.querySelector("[data-composing]")?.getAttribute("data-composing")).toBe("false");
  }
  const input = within(harness).getByTestId("arca-e2e-ime-events");
  expect(within(input).getByText("compositionstart").closest("li")?.getAttribute("data-composing")).toBe("true");
  expect(within(input).getByText("compositionend").closest("li")?.getAttribute("data-composing")).toBe("false");
  fireEvent.click(within(harness).getByTestId("arca-e2e-ime-clear"));
  expect(within(log).queryByRole("listitem")).toBeNull();
  expect(within(input).queryByRole("listitem")).toBeNull();
  expect(within(region).getByRole("textbox")).toBe(field);
});

it("logs the observed composition state on explicit Send and can load a synthetic draft", () => {
  render(<ImeHarness />);
  fireEvent.click(screen.getByTestId("arca-e2e-ime-load-draft"));
  const field = screen.getByRole<HTMLTextAreaElement>("textbox");
  expect(field.value).toContain("한글 초안");
  fireEvent.compositionStart(field);
  fireEvent.click(screen.getByRole("button", { name: catalogs.en.send }));
  const entry = screen.getByTestId("arca-e2e-ime-send");
  expect(entry.querySelector("[data-composing]")?.getAttribute("data-composing")).toBe("true");
  expect(entry.querySelector("pre")?.textContent).toContain("한글 초안");
});
