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

// jsdom has no CSS.escape; React Aria finds a list's rows with it. Escaping every non-word character
// as a code point is valid CSS for any key, including ones with a newline.
if (typeof CSS === "undefined" || !CSS.escape) vi.stubGlobal("CSS", { escape: (value: string) => value.replace(/[^\w-]/g, (c) => `\\${c.codePointAt(0)!.toString(16)} `) });

// jsdom has no layout, so a Range has no rects. The note editor reads them to keep the caret in view.
if (typeof Range !== "undefined" && !Range.prototype.getClientRects) {
  Range.prototype.getClientRects = () => [] as unknown as DOMRectList;
  Range.prototype.getBoundingClientRect = () => new DOMRect();
}

afterEach(() => {
  cleanup();
  if (typeof jsdom !== "undefined") localStorage.clear();
  vi.useRealTimers();
  vi.restoreAllMocks();
});
