import { act, fireEvent, render, screen, waitFor, within } from "@testing-library/react";
import userEvent from "@testing-library/user-event";
import { useState } from "react";
import type { Key } from "react-aria-components";
import { afterEach, describe, expect, it, vi } from "vitest";
import { Select, SelectItem } from "../components/Select";
import { pickOption, selectOptions, selectTrigger, selectValue } from "./select";

function Roles({ initial = "editor" as Key | null, onChange, ...props }: {
  initial?: Key | null; onChange?: (key: Key | null) => void; label?: string; "aria-label"?: string; placeholder?: string; isDisabled?: boolean;
}) {
  const [role, setRole] = useState<Key | null>(initial);
  return (
    <>
      <Select {...props} selectedKey={role} onSelectionChange={(key) => { setRole(key); onChange?.(key); }}>
        <SelectItem id="" textValue="None">None</SelectItem>
        <SelectItem id="admin" textValue="Admin">Admin</SelectItem>
        <SelectItem id="editor" textValue="Editor">Editor</SelectItem>
        <SelectItem id="owner" textValue="Owner" isDisabled>Owner</SelectItem>
        <SelectItem id="viewer" textValue="Viewer">Viewer</SelectItem>
      </Select>
      <button type="button">Outside</button>
    </>
  );
}

const options = () => within(screen.getByRole("listbox")).getAllByRole("option");
const focused = () => document.activeElement?.textContent;

describe("Select", () => {
  afterEach(() => vi.useRealTimers());

  it("is named by its label, shows the selected value, and labels its list", async () => {
    render(<Roles label="Role" />);
    const trigger = selectTrigger("Role");
    expect(trigger).toHaveProperty("textContent", "Editor");
    expect(trigger.getAttribute("aria-haspopup")).toBe("listbox");
    fireEvent.click(trigger);
    const list = screen.getByRole("listbox", { name: "Role" });
    expect(within(list).getAllByRole("option").map((o) => o.textContent)).toEqual(["None", "Admin", "Editor", "Owner", "Viewer"]);
    expect(within(list).getByRole("option", { name: "Editor" }).getAttribute("aria-selected")).toBe("true");
  });

  it("lets tests read the options and the selected key", () => {
    render(<Roles label="Role" initial="" />);
    expect(selectOptions("Role")).toEqual(["None", "Admin", "Editor", "Owner", "Viewer"]);
    expect(screen.queryByRole("listbox")).toBeNull();
    expect(selectValue(selectTrigger("Role"))).toBe("");
    pickOption("Role", "Viewer");
    expect(selectValue(selectTrigger("Role"))).toBe("viewer");
  });

  it("is named by aria-label without a visible label", () => {
    render(<Roles aria-label="Member role" />);
    expect(selectTrigger("Member role").textContent).toBe("Editor");
    expect(screen.queryByText("Member role")).toBeNull();
  });

  it("shows the placeholder until something is picked", () => {
    render(<Roles label="Role" placeholder="Pick a role" initial={null} />);
    const value = selectTrigger("Role").querySelector(".select-value")!;
    expect(value.textContent).toBe("Pick a role");
    expect(value.hasAttribute("data-placeholder")).toBe(true);
    pickOption("Role", "Admin");
    expect(value.textContent).toBe("Admin");
    expect(value.hasAttribute("data-placeholder")).toBe(false);
  });

  it("changes the selection with a press, closes, and reports the key", async () => {
    const change = vi.fn();
    render(<Roles label="Role" onChange={change} />);
    pickOption("Role", "Viewer");
    expect(change).toHaveBeenLastCalledWith("viewer");
    expect(selectTrigger("Role").textContent).toBe("Viewer");
    await waitFor(() => expect(screen.queryByRole("listbox")).toBeNull());
  });

  it("keeps an empty-string key as a real choice", () => {
    const change = vi.fn();
    render(<Roles label="Role" onChange={change} initial="" />);
    expect(selectTrigger("Role").textContent).toBe("None");
    pickOption("Role", "Admin");
    pickOption("Role", "None");
    expect(change.mock.calls).toEqual([["admin"], [""]]);
    expect(selectTrigger("Role").textContent).toBe("None");
  });

  it("opens from the keyboard on the selected row, moves, and picks with Enter", async () => {
    const user = userEvent.setup();
    const change = vi.fn();
    render(<Roles label="Role" onChange={change} />);
    const trigger = selectTrigger("Role");
    act(() => trigger.focus());
    await user.keyboard("{ArrowDown}");
    expect(screen.getByRole("listbox")).toBeTruthy();
    expect(focused()).toBe("Editor");
    await user.keyboard("{ArrowDown}");
    expect(focused()).toBe("Viewer");
    await user.keyboard("{Enter}");
    expect(change).toHaveBeenLastCalledWith("viewer");
    await waitFor(() => expect(screen.queryByRole("listbox")).toBeNull());
    await waitFor(() => expect(document.activeElement).toBe(trigger));
  });

  it("skips and ignores a disabled item", async () => {
    const user = userEvent.setup();
    const change = vi.fn();
    render(<Roles label="Role" onChange={change} />);
    fireEvent.click(selectTrigger("Role"));
    const owner = screen.getByRole("option", { name: "Owner" });
    expect(owner.getAttribute("aria-disabled")).toBe("true");
    await user.click(owner);
    expect(change).not.toHaveBeenCalled();
    expect(screen.getByRole("listbox")).toBeTruthy();
    expect(options().find((o) => o.getAttribute("aria-selected") === "true")?.textContent).toBe("Editor");
    act(() => screen.getByRole("option", { name: "Editor" }).focus());
    await user.keyboard("{ArrowDown}");
    expect(focused()).toBe("Viewer");
  });

  it("closes on Escape without letting the Escape reach a dialog's window listener", async () => {
    const user = userEvent.setup();
    const windowEscape = vi.fn();
    const onKey = (event: KeyboardEvent) => { if (event.key === "Escape" && !event.defaultPrevented) windowEscape(); };
    window.addEventListener("keydown", onKey);
    try {
      render(<Roles label="Role" />);
      const trigger = selectTrigger("Role");
      await user.click(trigger);
      expect(screen.getByRole("listbox")).toBeTruthy();
      await user.keyboard("{Escape}");
      await waitFor(() => expect(screen.queryByRole("listbox")).toBeNull());
      expect(windowEscape).not.toHaveBeenCalled();
      await waitFor(() => expect(document.activeElement).toBe(trigger));
      // The next Escape belongs to whatever holds the select.
      await user.keyboard("{Escape}");
      expect(windowEscape).toHaveBeenCalledTimes(1);
    } finally {
      window.removeEventListener("keydown", onKey);
    }
  });

  it("selects by typing on the closed trigger and moves by typing in the open list", async () => {
    const user = userEvent.setup();
    const change = vi.fn();
    render(<Roles label="Role" onChange={change} />);
    const trigger = selectTrigger("Role");
    act(() => trigger.focus());
    await user.keyboard("a");
    expect(change).toHaveBeenLastCalledWith("admin");
    expect(trigger.textContent).toBe("Admin");
    expect(screen.queryByRole("listbox")).toBeNull();
    await user.keyboard("{ArrowDown}");
    await user.keyboard("v");
    expect(focused()).toBe("Viewer");
  });

  it("closes on a press outside and on a second press of its trigger", async () => {
    const user = userEvent.setup();
    render(<Roles label="Role" />);
    const trigger = selectTrigger("Role");
    await user.click(trigger);
    expect(screen.getByRole("listbox")).toBeTruthy();
    const outside = screen.getByRole("button", { name: "Outside" });
    const outsideClick = vi.fn();
    outside.addEventListener("click", outsideClick);
    await user.click(outside);
    await waitFor(() => expect(screen.queryByRole("listbox")).toBeNull());
    expect(outsideClick).toHaveBeenCalledTimes(1);
    await user.click(trigger);
    expect(screen.getByRole("listbox")).toBeTruthy();
    await user.click(trigger);
    await waitFor(() => expect(screen.queryByRole("listbox")).toBeNull());
  });

  it("does not open when disabled", async () => {
    const user = userEvent.setup();
    render(<Roles label="Role" isDisabled />);
    const trigger = selectTrigger("Role");
    expect(trigger).toHaveProperty("disabled", true);
    await user.click(trigger);
    expect(screen.queryByRole("listbox")).toBeNull();
  });
});
