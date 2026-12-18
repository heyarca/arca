import { EventEmitter } from "node:events";
import { CodexInstallError } from "./codexInstall";
import { afterEach, describe, expect, it, vi } from "vitest";
import { accountHome, createLoginController, findBinary, parseClaudeLogin, parseCodexDeviceAuth, safeDetail, stripAnsi, type ChildLike, type LoginDeps } from "./providerLogin";

// Output captured from the real CLIs on 2026-12-01 (codex-cli 0.172.0, claude 2.1.311), ANSI included.
const CODEX = "\nWelcome to Codex [v\u001b[90m0.172.0\u001b[0m]\n\u001b[90mOpenAI's command-line coding agent\u001b[0m\n\nFollow these steps to sign in with ChatGPT using device code authorization:\n\n"
  + "1. Open this link in your browser and sign in to your account\n   \u001b[94mhttps://auth.openai.com/codex/device\u001b[0m\n\n"
  + "2. Enter this one-time code \u001b[90m(expires in 15 minutes)\u001b[0m\n   \u001b[94mCVTG-PJH02\u001b[0m\n\n\u001b[90mContinue only if you started this login in Codex.\u001b[0m\n";
const CLAUDE_URL = "https://claude.com/cai/oauth/authorize?code=true&client_id=9d1c250a&response_type=code&redirect_uri=https%3A%2F%2Fplatform.claude.com%2Foauth%2Fcode%2Fcallback&state=abc";
const CLAUDE = `Opening browser to sign in…\nIf the browser didn't open, visit: ${CLAUDE_URL}\nPaste code here if prompted > `;

describe("parsing the CLI output", () => {
  it("reads the Codex device URL and one-time code through ANSI colors", () => {
    expect(parseCodexDeviceAuth(CODEX)).toEqual({ url: "https://auth.openai.com/codex/device", code: "CVTG-PJH02" });
  });
  it("waits for the code when only the URL has arrived", () => {
    expect(parseCodexDeviceAuth("1. Open https://auth.openai.com/codex/device\n")).toEqual({ url: "https://auth.openai.com/codex/device" });
    expect(parseCodexDeviceAuth("Welcome to Codex v0.172.0 coding-agent")).toEqual({});
  });
  it("does not mistake the version or other hyphenated words for the code", () => {
    expect(parseCodexDeviceAuth("one-time code (expires in 15 minutes)\n").code).toBeUndefined();
    expect(parseCodexDeviceAuth("Welcome v0.172.0 command-line\none-time code\n  ABCD-12345\n").code).toBe("ABCD-12345");
  });
  it("reads the Claude authorize URL", () => {
    expect(parseClaudeLogin(CLAUDE)).toEqual({ url: CLAUDE_URL });
    expect(parseClaudeLogin("Opening browser to sign in…")).toEqual({});
  });
  it("strips escape codes and masks token-like runs and links in the details", () => {
    expect(stripAnsi("\u001b[94mhi\u001b[0m")).toBe("hi");
    const detail = safeDetail("error\nsk-ant-oat01-AbCdEfGhIjKlMnOpQrStUvWxYz0123456789 see https://x.test/secret?a=b");
    expect(detail).not.toContain("AbCdEf");
    expect(detail).not.toContain("secret");
    expect(detail).toContain("error");
  });
});

describe("finding the CLI on a launchd PATH", () => {
  it("falls back to Homebrew, npm and vendor folders", () => {
    const seen = new Set(["/opt/homebrew/bin/codex", "/Users/u/.local/bin/claude"]);
    const executable = (p: string) => seen.has(p);
    expect(findBinary("codex", { PATH: "/usr/bin:/bin" }, executable, "/Users/u")).toBe("/opt/homebrew/bin/codex");
    expect(findBinary("claude", { PATH: "/usr/bin" }, executable, "/Users/u")).toBe("/Users/u/.local/bin/claude");
    expect(findBinary("grok", { PATH: "/usr/bin" }, executable, "/Users/u")).toBeNull();
  });
});

class FakeChild extends EventEmitter {
  stdout = new EventEmitter() as unknown as ChildLike["stdout"];
  stderr = new EventEmitter() as unknown as ChildLike["stderr"];
  written: string[] = [];
  stdin = { write: (d: string) => { this.written.push(d); }, end: () => {} };
  kill = vi.fn(() => true);
  say(text: string) { (this.stdout as unknown as EventEmitter).emit("data", Buffer.from(text)); }
  exit(code: number) { this.emit("exit", code, null); }
}
function harness(over: Partial<LoginDeps> = {}) {
  const child = new FakeChild();
  const open = vi.fn(async () => {});
  const run = vi.fn(async () => ({ code: 0, stdout: '{"loggedIn":true}' }));
  const spawn = vi.fn(() => child as unknown as ChildLike);
  const controller = createLoginController({ env: { PATH: "/usr/bin" }, resolve: c => `/bin/${c}`, spawn, run, openUrl: open, ...over });
  return { child, open, run, spawn, controller };
}
const flush = () => new Promise(r => setTimeout(r, 0));
afterEach(() => { vi.useRealTimers(); });

describe("login state machine", () => {
  it("Codex: starting → waiting with code (browser opened once) → verifying → succeeded", async () => {
    const { child, open, run, spawn, controller } = harness();
    expect(controller.start("codex")).toMatchObject({ phase: "starting", driver: "codex" });
    expect(spawn).toHaveBeenCalledWith("/bin/codex", ["login", "--device-auth"], expect.objectContaining({ NO_COLOR: "1" }));
    child.say(CODEX);
    child.say("more output");
    expect(controller.state()).toMatchObject({ phase: "waiting", code: "CVTG-PJH02", url: "https://auth.openai.com/codex/device" });
    expect(open).toHaveBeenCalledTimes(1);
    child.exit(0);
    expect(controller.state()?.phase).toBe("verifying");
    await flush();
    expect(run).toHaveBeenCalledWith("/bin/codex", ["login", "status"], expect.anything());
    expect(controller.state()?.phase).toBe("succeeded");
  });

  it("downloads a missing Codex before starting the same device sign-in", async () => {
    const installer = vi.fn(async (_signal: AbortSignal, progress: (percent: number) => void) => {
      progress(42);
      return "/managed/bin/codex";
    });
    const { child, controller, spawn } = harness({ resolve: () => null, installCodex: installer });

    expect(controller.start("codex")).toMatchObject({ phase: "downloading", downloadPercent: 42 });
    expect(spawn).not.toHaveBeenCalled();
    await flush();
    expect(spawn).toHaveBeenCalledWith("/managed/bin/codex", ["login", "--device-auth"], expect.anything());
    child.say(CODEX);
    expect(controller.state()).toMatchObject({ phase: "waiting", code: "CVTG-PJH02" });
    controller.cancel();
  });

  it("can retry a download error, and cancel before a late download starts sign-in", async () => {
    let finish: ((file: string) => void) | undefined;
    const installer = vi.fn<NonNullable<LoginDeps["installCodex"]>>()
      .mockRejectedValueOnce(new CodexInstallError("downloadFailed"))
      .mockImplementationOnce(() => new Promise(resolve => { finish = resolve; }));
    const { controller, spawn } = harness({ resolve: () => null, installCodex: installer });

    controller.start("codex");
    await flush();
    expect(controller.state()).toMatchObject({ phase: "failed", reason: "downloadFailed" });
    controller.start("codex");
    controller.cancel();
    expect(installer.mock.calls[1]?.[0].aborted).toBe(true);
    finish?.("/managed/bin/codex");
    await flush();
    expect(spawn).not.toHaveBeenCalled();
    expect(controller.state()).toMatchObject({ phase: "cancelled" });
  });

  it("Claude: the CLI opens the browser itself; Arca shows the link and takes a pasted code", async () => {
    const { child, open, run, spawn, controller } = harness();
    controller.start("claudeAgent");
    expect(spawn).toHaveBeenCalledWith("/bin/claude", ["auth", "login", "--claudeai"], expect.anything());
    child.say(CLAUDE);
    expect(controller.state()).toMatchObject({ phase: "waiting", url: CLAUDE_URL, acceptsCode: true });
    expect(open).not.toHaveBeenCalled();
    expect(controller.submitCode("not a code!!")).toBe(false);
    expect(controller.submitCode("AbC123-xyz_456#state")).toBe(true);
    expect(child.written).toEqual(["AbC123-xyz_456#state\n"]);
    child.exit(0);
    await flush();
    expect(run).toHaveBeenCalledWith("/bin/claude", ["auth", "status", "--json"], expect.anything());
    expect(controller.state()?.phase).toBe("succeeded");
  });

  it("a clean exit whose status says logged out is a failure, not a success", async () => {
    const { child, controller } = harness({ run: vi.fn(async () => ({ code: 0, stdout: '{"loggedIn":false}' })) });
    controller.start("claudeAgent");
    child.exit(0);
    await flush();
    expect(controller.state()).toMatchObject({ phase: "failed", reason: "notSignedIn" });
  });

  it("a non-zero exit fails with a masked detail", () => {
    const { child, controller } = harness();
    controller.start("codex");
    child.say("Error: device code expired sk-ant-oat01-AbCdEfGhIjKlMnOpQrStUvWxYz0123456789");
    child.exit(1);
    const state = controller.state();
    expect(state).toMatchObject({ phase: "failed", reason: "exited" });
    expect(state?.detail).toContain("device code expired");
    expect(state?.detail).not.toContain("AbCdEf");
  });

  it("cancel kills the CLI and ends as cancelled; a late exit changes nothing", () => {
    const { child, controller } = harness();
    controller.start("codex");
    child.say(CODEX);
    controller.cancel();
    expect(child.kill).toHaveBeenCalled();
    expect(controller.state()?.phase).toBe("cancelled");
    child.exit(0);
    expect(controller.state()?.phase).toBe("cancelled");
  });

  it("times out and stops the CLI", () => {
    vi.useFakeTimers();
    const { child, controller } = harness();
    controller.start("codex");
    child.say(CODEX);
    vi.advanceTimersByTime(15 * 60 * 1000 + 1);
    expect(controller.state()?.phase).toBe("timedOut");
    expect(child.kill).toHaveBeenCalled();
  });

  it("reports a missing CLI and an unsupported driver without spawning", () => {
    const missing = harness({ resolve: () => null });
    expect(missing.controller.start("codex")).toMatchObject({ phase: "failed", reason: "notInstalled" });
    expect(missing.spawn).not.toHaveBeenCalled();
    expect(harness().controller.start("grok")).toMatchObject({ phase: "failed", reason: "unsupported" });
  });

  it("a spawn error (ENOENT) is notInstalled", () => {
    const { child, controller } = harness();
    controller.start("codex");
    child.emit("error", Object.assign(new Error("spawn codex ENOENT"), { code: "ENOENT" }));
    expect(controller.state()).toMatchObject({ phase: "failed", reason: "notInstalled" });
  });

  it("starting again replaces a running sign-in and ids tell them apart", () => {
    const { controller, child } = harness();
    const first = controller.start("codex");
    const second = controller.start("claudeAgent");
    expect(second.id).toBeGreaterThan(first.id);
    expect(child.kill).toHaveBeenCalled();
  });

  it("forgets a finished sign-in after a while and refuses a code outside the waiting phase", () => {
    let t = 1_000;
    const { child, controller } = harness({ now: () => t, keepMs: 30_000 });
    controller.start("codex");
    expect(controller.submitCode("ABCDEFGH")).toBe(false);
    child.exit(2);
    expect(controller.state()?.phase).toBe("failed");
    t += 31_000;
    expect(controller.state()).toBeNull();
  });
});

describe("a second account and signing out", () => {
  it("signs in against the account's own folder and never touches the main account's", async () => {
    const { child, spawn, run, controller } = harness();
    controller.start("claudeAgent", "/Users/u/.claude-arca/work");
    expect(spawn).toHaveBeenCalledWith("/bin/claude", ["auth", "login", "--claudeai"], expect.objectContaining({ CLAUDE_CONFIG_DIR: "/Users/u/.claude-arca/work" }));
    child.exit(0);
    await flush();
    expect(run).toHaveBeenCalledWith("/bin/claude", ["auth", "status", "--json"], expect.objectContaining({ CLAUDE_CONFIG_DIR: "/Users/u/.claude-arca/work" }));
    controller.start("codex");
    expect(spawn).toHaveBeenLastCalledWith("/bin/codex", expect.anything(), expect.not.objectContaining({ CODEX_HOME: expect.anything() }));
  });

  it("runs the CLI's own sign-out, with the account folder when there is one, and reports the exit", async () => {
    const run = vi.fn(async () => ({ code: 0, stdout: "" }));
    const { controller } = harness({ run });
    expect(await controller.signOut("codex")).toBe(true);
    expect(run).toHaveBeenCalledWith("/bin/codex", ["logout"], expect.not.objectContaining({ CODEX_HOME: expect.anything() }));
    expect(await controller.signOut("claudeAgent", "/Users/u/.claude-arca/work")).toBe(true);
    expect(run).toHaveBeenLastCalledWith("/bin/claude", ["auth", "logout"], expect.objectContaining({ CLAUDE_CONFIG_DIR: "/Users/u/.claude-arca/work" }));
    run.mockResolvedValueOnce({ code: 1, stdout: "" });
    expect(await controller.signOut("codex")).toBe(false);
    expect(await controller.signOut("grok")).toBe(false);
    expect(await harness({ resolve: () => null }).controller.signOut("codex")).toBe(false);
  });

  it("does not sign out while that provider is mid sign-in", async () => {
    const { controller, run } = harness();
    controller.start("codex");
    expect(await controller.signOut("codex")).toBe(false);
    expect(run).not.toHaveBeenCalled();
    controller.cancel();
  });

  it("accepts only folders inside the home folder", () => {
    expect(accountHome("~/.claude-arca/work", "/Users/u")).toBe("/Users/u/.claude-arca/work");
    expect(accountHome("/Users/u/Work Accounts/a", "/Users/u")).toBe("/Users/u/Work Accounts/a");
    for (const bad of ["/etc", "/Users/u", "~/", "~/../x", "/Users/u/../v", "/Users/uu/x", "~/a;b", "~/$HOME", 5, undefined]) expect(accountHome(bad, "/Users/u")).toBeNull();
  });
});
