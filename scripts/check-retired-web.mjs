import assert from "node:assert/strict";
import { spawn } from "node:child_process";
import { once } from "node:events";
import { existsSync, readdirSync } from "node:fs";
import { createServer } from "node:net";
import { setTimeout } from "node:timers/promises";

// UI source removal is part of retirement, not just hiding the old pages.
assert(!existsSync("app/page.tsx"), "Remove the root demo UI source");
assert(!readdirSync("app/arca/app", { recursive: true }).some((name) => /\.(tsx|css)$/.test(name)), "Remove the personal web UI source");

// Local UI only; the optional browser check aborts all API and external requests.
for (const name of [".env", ".env.local", ".env.development", ".env.development.local", ".env.production", ".env.production.local"]) {
  assert(!existsSync(name), `Run without ${name}; this check must stay credential-free.`);
}
const socket = createServer();
socket.listen(0, "127.0.0.1");
await once(socket, "listening");
const { port } = socket.address();
await new Promise((resolve) => socket.close(resolve));
const origin = `http://127.0.0.1:${port}`;
const production = process.argv.includes("--production");
const browserCheck = process.argv.includes("--onboarding-browser");
assert(!(production && browserCheck), "Use dev mode for the synthetic OAuth display flags");
const server = spawn(process.execPath, [
  "node_modules/next/dist/bin/next", production ? "start" : "dev",
  ...(production ? [] : ["--webpack"]), "--hostname", "127.0.0.1", "--port", String(port),
], {
  env: {
    PATH: process.env.PATH, NEXT_TELEMETRY_DISABLED: "1", NODE_ENV: production ? "production" : "development",
    ...(browserCheck ? { GOOGLE_OAUTH_CLIENT_ID: "offline-test", GOOGLE_OAUTH_CLIENT_SECRET: "offline-test" } : {}),
  },
  stdio: ["ignore", "pipe", "pipe"],
});
let output = "";
const collect = (chunk) => { output = (output + chunk).slice(-16000); };
server.stdout.on("data", collect);
server.stderr.on("data", collect);

try {
  for (let i = 0; !output.includes("Ready in"); i++) {
    assert(server.exitCode === null && i < 300, `Local Next server did not become ready:\n${output}`);
    await setTimeout(100);
  }
  const failures = [];
  for (const path of ["/", "/?demo=1", "/arca/app", "/arca/app/", "/arca/app/onboarding", "/arca/app/capture", "/arca/app/a2a", "/arca/app/c/retired-check", "/arca/app/unknown/nested"]) {
    let response = await fetch(`${origin}${path}`, { redirect: "manual", signal: AbortSignal.timeout(60000) });
    if (path.endsWith("/") && path !== "/") {
      assert.equal(response.status, 308, "Next normalizes trailing slashes");
      assert.equal(response.headers.get("location"), path.slice(0, -1));
      response = await fetch(`${origin}${path.slice(0, -1)}`, { redirect: "manual", signal: AbortSignal.timeout(60000) });
    }
    const body = await response.text();
    console.log(`${path}: ${response.status}, ${body.length} bytes`);
    if (response.status !== 410 || body !== "") failures.push(`${path}: expected empty 410, got ${response.status}`);
  }
  assert.deepEqual(failures, [], "Retired UIs must not render or redirect to sign-in");
  if (production) {
    for (const path of ["/download", "/arca/onboarding?next=device", "/arca", "/arcademo", "/sitemap.xml"]) {
      const response = await fetch(`${origin}${path}`, { redirect: "manual", signal: AbortSignal.timeout(60000) });
      assert.equal(response.status, 200, `${path} must remain available`);
      const body = await response.text();
      if (path === "/download") {
        assert(body.includes("/api/arca/download?t=mac-dmg"));
        assert(body.includes("/api/arca/download?t=mac-zip"));
        assert(body.includes("/api/arca/download?t=ios-testflight"));
        assert(!body.includes("Open the web dashboard"));
      }
      if (path === "/arca") assert(!/Web app|open the web app/.test(body), "Do not advertise the retired web app");
      if (path === "/sitemap.xml") assert(!body.includes("<loc>https://arca-the-zone-bio.vercel.app/</loc>"));
      console.log(`${path}: 200 (UI only)`);
    }
  }
  if (browserCheck) {
    const { default: puppeteer } = await import("puppeteer-core");
    const browser = await puppeteer.launch({ executablePath: "/Applications/Google Chrome.app/Contents/MacOS/Google Chrome", headless: true });
    try {
      const page = await browser.newPage();
      await page.setRequestInterception(true);
      const attempts = [];
      page.on("request", (request) => {
        const url = new URL(request.url());
        if (url.origin !== origin || url.pathname.startsWith("/api/")) {
          attempts.push(url);
          void request.abort();
        } else void request.continue();
      });
      // Deliberately no next=device: this is the native Settings URL.
      await page.goto(`${origin}/arca/onboarding`, { waitUntil: "networkidle0" });
      const button = await page.waitForSelector("button.onb-google");
      const googleRequest = page.waitForRequest((request) => new URL(request.url()).pathname === "/api/arca/auth/google");
      await button.click();
      const destination = new URL((await googleRequest).url());
      assert(attempts.some((url) => url.href === destination.href), "Sign-in request must be blocked before reaching any handler");
      assert.equal(destination.searchParams.get("flow"), "device", "Native Settings onboarding must not enter the retired web app");
      console.log("Onboarding Google destination: flow=device (request aborted; no API or external traffic)");
    } finally { await browser.close(); }
  }
  console.log("Retired UI routes: PASS (no API handlers called)");
} catch (error) {
  console.error(output);
  throw error;
} finally {
  server.kill("SIGTERM");
  if (server.exitCode === null) await once(server, "exit");
}
