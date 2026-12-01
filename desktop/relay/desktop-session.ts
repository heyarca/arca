import { app } from "electron";
import { createServer } from "node:http";
import { chmod, mkdir, mkdtemp, rm, symlink, rename, readlink } from "node:fs/promises";
import { dirname, join } from "node:path";
import { homedir, tmpdir } from "node:os";
import type { SignInStore } from "../apps/electron/src/signInStore";

type Endpoint = { target: { host: string; port: number }; bearer: string };

export function attachPhoneLink(store: SignInStore, backend: Endpoint): void {
  if (backend.target.host !== "127.0.0.1") return;
  const origin = "http://127.0.0.1:" + backend.target.port;
  const post = (operation: string, body?: string) => fetch(origin + "/phone-link/" + operation, {
    method: "POST", redirect: "error", signal: AbortSignal.timeout(3000),
    headers: { authorization: "Bearer " + backend.bearer, "content-type": "application/json" }, body
  });
  async function refresh(): Promise<void> {
    let body = "null";
    const raw = await store.load();
    if (raw) {
      const value: unknown = JSON.parse(raw);
      if (value && typeof value === "object" && "token" in value && typeof value.token === "string" &&
        "owner" in value && value.owner && typeof value.owner === "object" && "userId" in value.owner &&
        typeof value.owner.userId === "string") body = JSON.stringify({ token: value.token, account: value.owner.userId });
    }
    await post("session", body);
  }
  // A keyring prompt can leave a load pending; do not stack requests behind it.
  let refreshing = false;
  const tick = () => {
    if (refreshing) return;
    refreshing = true;
    void refresh().catch(() => {}).finally(() => { refreshing = false; });
  };
  tick();
  const timer = setInterval(tick, 15000);
  timer.unref();

  // This local command exposes only a generic notification for an existing thread.
  // Keep its Unix path short even on macOS profiles with long userData paths.
  async function testSocket(): Promise<void> {
    const dir = await mkdtemp(join(tmpdir(), "arca-push-"));
    const path = join(dir, "trigger.sock");
    const link = join(homedir(), "Library/Application Support/Arca/PhoneLink/test.sock");
    await mkdir(dirname(link), { recursive: true, mode: 0o700 });
    const server = createServer(async (req, res) => {
      if (req.method !== "POST" || req.url !== "/finished") { res.writeHead(404).end(); return; }
      try { res.writeHead((await post("test-finished")).status).end(); }
      catch { res.writeHead(503).end(); }
    });
    await new Promise<void>((resolve, reject) => { server.once("error", reject); server.listen(path, resolve); });
    await chmod(path, 0o600);
    const replacement = link + "." + process.pid;
    await symlink(path, replacement);
    await rename(replacement, link);
    app.once("will-quit", () => {
      clearInterval(timer);
      server.close();
      void readlink(link).then(target => target === path ? rm(link) : undefined).catch(() => {});
      void rm(dir, { recursive: true, force: true });
    });
  }
  void testSocket().catch(() => {});
}
