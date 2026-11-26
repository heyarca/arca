/// <reference types="vitest/jsdom" />

import { cleanup } from "@testing-library/react";
import { afterEach, vi } from "vitest";

// Node also defines localStorage, so Vitest does not install the jsdom one.
if (typeof jsdom !== "undefined") vi.stubGlobal("localStorage", jsdom.window.localStorage);

afterEach(() => {
  cleanup();
  if (typeof jsdom !== "undefined") localStorage.clear();
  vi.useRealTimers();
  vi.restoreAllMocks();
});
