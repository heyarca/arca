import { test } from "node:test";
import assert from "node:assert/strict";
import { findTarget, startApp, stopApp } from "./installed-app.mjs";

const app = "/Applications/Arca.app";
const port = 9333;
const target = { type: "page", url: "file:///Applications/Arca.app/Contents/Resources/app.asar/dist/renderer/index.html", webSocketDebuggerUrl: "ws://127.0.0.1:9333/devtools/page/ABC" };

test("accepts only the installed renderer and local websocket", () => {
  assert.equal(findTarget([target], app, port), target.webSocketDebuggerUrl);
  for (const change of [
    { url: "https://example.com/renderer/index.html" },
    { url: target.url + ".other" },
    { url: "file:///Applications/Other.app/Contents/Resources/app.asar/dist/renderer/index.html" },
    { webSocketDebuggerUrl: "ws://example.com:9333/devtools/page/ABC" },
    { webSocketDebuggerUrl: "ws://127.0.0.1:9334/devtools/page/ABC" },
    { webSocketDebuggerUrl: "ws://127.0.0.1:9333/not-devtools" },
  ]) assert.equal(findTarget([{ ...target, ...change }], app, port), undefined);
});

test("start checks availability before quitting or launching", async () => {
  const calls = [];
  const ops = { assertAvailable: async () => { calls.push("check"); throw Error("occupied"); }, quit: async () => calls.push("quit"), launch: async () => calls.push("launch"), page: async () => calls.push("page") };
  await assert.rejects(startApp(ops, port), /occupied/);
  assert.deepEqual(calls, ["check"]);
});

test("stop validates target before quitting or launching", async () => {
  const calls = [];
  const ops = { page: async () => { calls.push("page"); throw Error("invalid"); }, quit: async () => calls.push("quit"), launch: async () => calls.push("launch") };
  await assert.rejects(stopApp(ops), /invalid/);
  assert.deepEqual(calls, ["page"]);
});

test("successful lifecycle preserves the operation order", async () => {
  const calls = [];
  const ops = { assertAvailable: async () => calls.push("check"), quit: async () => calls.push("quit"), launch: async (args) => calls.push(args.length ? "debug launch" : "normal launch"), page: async () => calls.push("page") };
  await startApp(ops, port);
  assert.deepEqual(calls, ["check", "quit", "check", "debug launch", "page"]);
  calls.length = 0;
  await stopApp(ops);
  assert.deepEqual(calls, ["page", "quit", "check", "normal launch"]);
});

test("a port claimed after quit prevents launch", async () => {
  const calls = [];
  let checks = 0;
  const ops = { assertAvailable: async () => { calls.push("check"); if (++checks === 2) throw Error("occupied"); }, quit: async () => calls.push("quit"), launch: async () => calls.push("launch"), page: async () => calls.push("page") };
  await assert.rejects(startApp(ops, port), /occupied/);
  assert.deepEqual(calls, ["check", "quit", "check"]);
});

test("readiness failure gives recovery guidance without another quit", async () => {
  const calls = [];
  const ops = { assertAvailable: async () => calls.push("check"), quit: async () => calls.push("quit"), launch: async () => calls.push("launch"), page: async () => { throw Error("not ready"); } };
  await assert.rejects(startApp(ops, port), /Quit the selected app manually/);
  assert.deepEqual(calls, ["check", "quit", "check", "launch"]);
});
