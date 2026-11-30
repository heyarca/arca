/// <reference types="vitest/jsdom" />

import { cleanup } from "@testing-library/react";
import { afterEach, vi } from "vitest";

// Node also defines localStorage, so Vitest does not install the jsdom one.
if (typeof jsdom !== "undefined") vi.stubGlobal("localStorage", jsdom.window.localStorage);

// jsdom has <dialog> but not its modal methods; open/close are enough for these tests.
if (typeof HTMLDialogElement !== "undefined" && !HTMLDialogElement.prototype.showModal) {
  HTMLDialogElement.prototype.showModal = function showModal(this: HTMLDialogElement) { this.open = true; };
  HTMLDialogElement.prototype.close = function close(this: HTMLDialogElement) { this.open = false; this.dispatchEvent(new Event("close")); };
}

afterEach(() => {
  cleanup();
  if (typeof jsdom !== "undefined") localStorage.clear();
  vi.useRealTimers();
  vi.restoreAllMocks();
});
