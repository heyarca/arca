import { describe, expect, it, vi } from "vitest";
import { windowShower } from "./launchFocus";

function fakeApp() {
  const listeners = new Map<string, () => void>();
  return {
    active: false,
    isActive() { return this.active; },
    on: (event: string, listener: () => void) => listeners.set(event, listener),
    emit(event: string) {
      if (event === "did-become-active") this.active = true;
      listeners.get(event)?.();
    },
  };
}
const fakeWindow = () => ({ show: vi.fn(), isDestroyed: () => false });

describe("windowShower", () => {
  it("keeps a background launch hidden until Arca becomes active, then shows the window once", () => {
    const app = fakeApp();
    const show = windowShower(app, "darwin");
    const window = fakeWindow();
    show(window);
    expect(window.show).not.toHaveBeenCalled();
    app.emit("did-become-active");
    expect(window.show).toHaveBeenCalledOnce();
    app.emit("did-become-active");
    expect(window.show).toHaveBeenCalledOnce();
  });

  it("shows the window at once when Arca is already the active app", () => {
    const app = fakeApp();
    const show = windowShower(app, "darwin");
    app.emit("did-become-active");
    const window = fakeWindow();
    show(window);
    expect(window.show).toHaveBeenCalledOnce();
  });

  it("does not steal focus if Arca loses activation before the window is ready", () => {
    const app = fakeApp();
    const show = windowShower(app, "darwin");
    app.emit("did-become-active");
    app.active = false;
    const window = fakeWindow();
    show(window);
    expect(window.show).not.toHaveBeenCalled();
    app.emit("did-become-active");
    expect(window.show).toHaveBeenCalledOnce();
  });

  it("holds back only the first window of a hidden start", () => {
    const app = fakeApp();
    const show = windowShower(app, "darwin", true);
    const first = fakeWindow();
    show(first);
    // The Dock icon shows the first window through `activate`; becoming active alone does not.
    app.emit("did-become-active");
    expect(first.show).not.toHaveBeenCalled();
    // The person closed that window and opened Arca again: the new window must appear.
    const second = fakeWindow();
    show(second);
    expect(second.show).toHaveBeenCalledOnce();
  });

  it("does not wait for macOS activity on other platforms", () => {
    const window = fakeWindow();
    windowShower(fakeApp(), "linux")(window);
    expect(window.show).toHaveBeenCalledOnce();
  });
});
