import { fireEvent, render, screen } from "@testing-library/react";
import { afterEach, expect, it } from "vitest";
import { App } from "../App";
import { fixtureData } from "./fixtures";
import { catalogs } from "../strings/catalog";

const key = "arcaSidebarWidth";
afterEach(() => { localStorage.removeItem(key); });

function shell() { return document.querySelector<HTMLElement>(".swift-shell")!; }
function width() { return shell().style.getPropertyValue("--sidebar-width"); }

it("reads separator text from both language catalogs", () => {
  const original = window.innerWidth;
  Object.defineProperty(window, "innerWidth", { configurable: true, value: 1440 });
  localStorage.setItem("appLanguage", "en");
  const view = render(<App data={fixtureData()} />);
  expect(screen.getByRole("separator", { name: catalogs.en.sidebarResizeLabel }).getAttribute("title")).toBe(catalogs.en.sidebarResizeHint);
  view.unmount();
  localStorage.setItem("appLanguage", "ko");
  render(<App data={fixtureData()} />);
  expect(screen.getByRole("separator", { name: catalogs.ko.sidebarResizeLabel }).getAttribute("title")).toBe(catalogs.ko.sidebarResizeHint);
  localStorage.removeItem("appLanguage");
  Object.defineProperty(window, "innerWidth", { configurable: true, value: original });
});

it("drags the sidebar, persists its width, restores it, and supports keyboard and reset", () => {
  const original = window.innerWidth;
  Object.defineProperty(window, "innerWidth", { configurable: true, value: 1440 });
  const view = render(<App data={fixtureData()} />);
  const separator = screen.getByRole("separator", { name: "Resize sidebar" });
  const capture = () => {};
  separator.setPointerCapture = capture;
  separator.releasePointerCapture = capture;
  fireEvent.pointerDown(separator, { pointerId: 7, button: 0, clientX: 272 });
  fireEvent.pointerMove(separator, { pointerId: 7, clientX: 340 });
  expect(width()).toBe("340px");
  fireEvent.pointerUp(separator, { pointerId: 7 });
  expect(localStorage.getItem(key)).toBe("340");
  view.unmount();
  render(<App data={fixtureData()} />);
  const restored = screen.getByRole("separator", { name: "Resize sidebar" });
  expect(width()).toBe("340px");
  expect(restored.getAttribute("aria-valuenow")).toBe("340");
  fireEvent.keyDown(restored, { key: "ArrowLeft" });
  expect(width()).toBe("330px");
  fireEvent.keyDown(restored, { key: "Home" });
  expect(width()).toBe("200px");
  fireEvent.keyDown(restored, { key: "End" });
  expect(width()).toBe("420px");
  fireEvent.keyDown(restored, { key: "Enter" });
  expect(width()).toBe("272px");
  expect(localStorage.getItem(key)).toBeNull();
  fireEvent.keyDown(restored, { key: "ArrowRight" });
  expect(localStorage.getItem(key)).toBe("282");
  fireEvent.doubleClick(restored);
  expect(width()).toBe("272px");
  expect(localStorage.getItem(key)).toBeNull();
  Object.defineProperty(window, "innerWidth", { configurable: true, value: original });
});

it("clamps the stored and dragged width to leave room for content, and collapses at 900px without losing the preference", () => {
  const original = window.innerWidth;
  Object.defineProperty(window, "innerWidth", { configurable: true, value: 1440 });
  try {
    localStorage.setItem(key, "9999");
    render(<App data={fixtureData()} />);
    const separator = screen.getByRole("separator", { name: "Resize sidebar" });
    expect(width()).toBe("420px");
    separator.setPointerCapture = () => {};
    separator.releasePointerCapture = () => {};
    fireEvent.pointerDown(separator, { pointerId: 3, button: 0, clientX: 420 });
    fireEvent.pointerMove(separator, { pointerId: 3, clientX: -500 });
    expect(width()).toBe("200px");
    fireEvent.pointerUp(separator, { pointerId: 3 });
    Object.defineProperty(window, "innerWidth", { configurable: true, value: 900 });
    fireEvent.resize(window);
    expect(shell().dataset.sidebarCollapsed).toBe("true");
    expect(screen.queryByRole("separator", { name: "Resize sidebar" })).toBeNull();
    expect(localStorage.getItem(key)).toBe("200");
    Object.defineProperty(window, "innerWidth", { configurable: true, value: 1200 });
    fireEvent.resize(window);
    expect(width()).toBe("200px");
    const restored = screen.getByRole("separator", { name: "Resize sidebar" });
    expect(restored.getAttribute("aria-valuemax")).toBe("300");
    fireEvent.keyDown(restored, { key: "End" });
    expect(width()).toBe("300px");
    expect(localStorage.getItem(key)).toBe("300");
  } finally {
    Object.defineProperty(window, "innerWidth", { configurable: true, value: original });
  }
});

it("keeps the saved preference on a click at a constrained viewport and resets to the true default", () => {
  const original = window.innerWidth;
  Object.defineProperty(window, "innerWidth", { configurable: true, value: 1440 });
  localStorage.setItem(key, "420");
  render(<App data={fixtureData()} />);
  Object.defineProperty(window, "innerWidth", { configurable: true, value: 1120 });
  fireEvent.resize(window);
  const separator = screen.getByRole("separator", { name: "Resize sidebar" });
  expect(width()).toBe("220px");
  separator.setPointerCapture = () => {};
  separator.releasePointerCapture = () => {};
  fireEvent.pointerDown(separator, { pointerId: 9, button: 0, clientX: 220 });
  fireEvent.pointerUp(separator, { pointerId: 9 });
  expect(localStorage.getItem(key)).toBe("420");
  Object.defineProperty(window, "innerWidth", { configurable: true, value: 1440 });
  fireEvent.resize(window);
  expect(width()).toBe("420px");
  Object.defineProperty(window, "innerWidth", { configurable: true, value: 1120 });
  fireEvent.resize(window);
  fireEvent.keyDown(separator, { key: "Enter" });
  Object.defineProperty(window, "innerWidth", { configurable: true, value: 1440 });
  fireEvent.resize(window);
  expect(width()).toBe("272px");
  Object.defineProperty(window, "innerWidth", { configurable: true, value: original });
});

it("cleans up capture and selection when crossing the rail breakpoint mid-drag", () => {
  const original = window.innerWidth;
  Object.defineProperty(window, "innerWidth", { configurable: true, value: 1440 });
  render(<App data={fixtureData()} />);
  const separator = screen.getByRole("separator", { name: "Resize sidebar" });
  separator.setPointerCapture = () => {};
  separator.releasePointerCapture = () => {};
  document.body.style.userSelect = "text";
  fireEvent.pointerDown(separator, { pointerId: 12, button: 0, clientX: 272 });
  fireEvent.pointerMove(separator, { pointerId: 12, clientX: 320 });
  Object.defineProperty(window, "innerWidth", { configurable: true, value: 900 });
  fireEvent.resize(window);
  expect(document.body.style.userSelect).toBe("text");
  Object.defineProperty(window, "innerWidth", { configurable: true, value: 1440 });
  fireEvent.resize(window);
  const restored = screen.getByRole("separator", { name: "Resize sidebar" });
  restored.setPointerCapture = () => {};
  restored.releasePointerCapture = () => {};
  fireEvent.pointerDown(restored, { pointerId: 13, button: 0, clientX: 272 });
  fireEvent.pointerMove(restored, { pointerId: 13, clientX: 330 });
  fireEvent.pointerUp(restored, { pointerId: 13 });
  expect(width()).toBe("330px");
  document.body.style.userSelect = "";
  Object.defineProperty(window, "innerWidth", { configurable: true, value: original });
});

it("restores text selection and abandons a canceled or interrupted drag", () => {
  const original = window.innerWidth;
  Object.defineProperty(window, "innerWidth", { configurable: true, value: 1440 });
  render(<App data={fixtureData()} />);
  const separator = screen.getByRole("separator", { name: "Resize sidebar" });
  separator.setPointerCapture = () => {};
  separator.releasePointerCapture = () => {};
  document.body.style.userSelect = "text";
  fireEvent.pointerDown(separator, { pointerId: 4, button: 0, clientX: 272 });
  expect(document.body.style.userSelect).toBe("none");
  fireEvent.pointerMove(separator, { pointerId: 4, clientX: 320 });
  fireEvent.pointerCancel(separator, { pointerId: 4 });
  expect(width()).toBe("272px");
  expect(localStorage.getItem(key)).toBeNull();
  expect(document.body.style.userSelect).toBe("text");
  document.body.style.userSelect = "";
  Object.defineProperty(window, "innerWidth", { configurable: true, value: original });
});
