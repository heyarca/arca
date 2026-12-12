import { act, fireEvent, screen, within } from "@testing-library/react";
import type { BoundFunctions, queries } from "@testing-library/react";

type Scope = BoundFunctions<typeof queries>;
type Name = string | RegExp;

// A Select's trigger is a button named by its shown value and then its label, e.g. "English Language",
// and is the only kind of button that opens a listbox.
const trigger = (label: string) => ({ name: (name: string, element: Element) =>
  element.getAttribute("aria-haspopup") === "listbox" && (name === label || name.endsWith(` ${label}`)) });

/** The trigger of the Select labelled `label` (its `label` or `aria-label`). */
export function selectTrigger(label: string, scope: Scope = screen): HTMLButtonElement {
  return scope.getByRole<HTMLButtonElement>("button", trigger(label));
}

export function findSelectTrigger(label: string, scope: Scope = screen): Promise<HTMLButtonElement> {
  return scope.findByRole<HTMLButtonElement>("button", trigger(label));
}

export function querySelectTrigger(label: string, scope: Scope = screen): HTMLButtonElement | null {
  return scope.queryByRole<HTMLButtonElement>("button", trigger(label));
}

/**
 * The selected key. React Aria keeps a hidden form control in sync with the selection: a native
 * select, or above 300 options a hidden input. Its value is the key, "" when nothing is selected.
 */
export function selectValue(button: HTMLElement): string {
  const root = button.closest(".select")!;
  return (root.querySelector<HTMLSelectElement>("[data-testid='hidden-select-container'] select") ?? root.querySelector<HTMLInputElement>(":scope > input")!).value;
}

// Its first option is React Aria's blank one for "nothing selected".
const hiddenSelect = (button: HTMLElement) =>
  button.closest(".select")!.querySelector<HTMLSelectElement>("[data-testid='hidden-select-container'] select")!;

/** Opens the Select labelled `label` and returns its list. The list renders in a portal, outside `scope`. */
export function openSelect(label: string, scope: Scope = screen) {
  act(() => { fireEvent.click(selectTrigger(label, scope)); });
  return within(screen.getByRole("listbox"));
}

/**
 * The option names of the Select labelled `label`, read from its open list, which is closed again.
 * A disabled Select cannot open, so its names come from the hidden native select's options instead.
 */
export function selectOptions(label: string, scope: Scope = screen): string[] {
  const trigger = selectTrigger(label, scope);
  if (trigger.disabled) return [...hiddenSelect(trigger).options].slice(1).map((option) => option.textContent ?? "");
  const names = openSelect(label, scope).getAllByRole("option").map((option) => option.textContent ?? "");
  act(() => { fireEvent.keyDown(screen.getByRole("listbox"), { key: "Escape" }); });
  return names;
}

/** Opens the Select labelled `label` and picks the option named `option`. */
export function pickOption(label: string, option: Name, scope: Scope = screen) {
  const list = openSelect(label, scope);
  act(() => { fireEvent.click(list.getByRole("option", { name: option })); });
}
