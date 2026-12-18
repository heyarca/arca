import { render, screen } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { createRef } from "react";
import { expect, it } from "vitest";
import { SearchField } from "../components/SearchField";

it("focuses the native input from its leading label and keeps a trailing button independent", async () => {
  const user = userEvent.setup();
  const ref = createRef<HTMLInputElement>();
  render(<SearchField ref={ref} leading={<span>Find</span>} trailing={<button type="button">Close</button>} />);
  const input = screen.getByRole("searchbox", { name: "Find" });
  expect(ref.current).toBe(input);
  await user.click(screen.getByText("Find"));
  expect(document.activeElement).toBe(input);
  await user.keyboard("draft");
  expect(ref.current?.value).toBe("draft");
  const close = screen.getByRole("button", { name: "Close" });
  await user.click(close);
  expect(document.activeElement).toBe(close);
});
