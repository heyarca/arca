import { fireEvent, screen } from "@testing-library/react";
import type { BoundFunctions, queries } from "@testing-library/react";

type Scope = BoundFunctions<typeof queries>;

// A Select's trigger is a button named by its shown value and then its label, e.g. "English Language".
const named = (label: string) => (name: string) => name === label || name.endsWith(` ${label}`);

/** The trigger of the Select labelled `label` (its `label` or `aria-label`). */
export function selectTrigger(label: string, scope: Scope = screen): HTMLButtonElement {
  return scope.getByRole<HTMLButtonElement>("button", { name: named(label) });
}

export function findSelectTrigger(label: string, scope: Scope = screen): Promise<HTMLButtonElement> {
  return scope.findByRole<HTMLButtonElement>("button", { name: named(label) });
}

/** Opens the Select labelled `label` and picks the option named `option`. The list renders in a portal, so options are found on the whole screen. */
export function pickOption(label: string, option: string, scope: Scope = screen) {
  fireEvent.click(selectTrigger(label, scope));
  fireEvent.click(screen.getByRole("option", { name: option }));
}
