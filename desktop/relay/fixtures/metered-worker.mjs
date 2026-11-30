// Test-only instrumentation. The public routes, peer routing, job queue and alarms are production code.
import { Account as RelayAccount, Install as PushInstall } from "../worker.mjs";
export { default } from "../worker.mjs";

export class Install extends PushInstall {
  async fetch(req) {
    await this.env.METER.fetch("http://meter/install" + new URL(req.url).pathname);
    return super.fetch(req);
  }
}

export class Account extends RelayAccount {
  async fetch(req) {
    const path = new URL(req.url).pathname;
    // These probes are reachable only via the test's direct object binding.
    if (path === "/test/cut") {
      for (const ws of this.peers("hosts")) ws.close(1012, "Test link loss");
      return new Response();
    }
    if (path === "/test/jobs") {
      return Response.json([...(await this.ctx.storage.list({ prefix: "job:" })).keys()]);
    }
    const response = await super.fetch(req);
    await this.env.METER.fetch("http://meter/" + (response.status === 101 ? "upgrade" : "http") + path);
    return response;
  }

  async webSocketMessage(ws, raw) {
    const side = ws.deserializeAttachment().isHost ? "mac" : "phone";
    await this.env.METER.fetch(`http://meter/frame/${side}/${JSON.parse(raw).type}`);
    return super.webSocketMessage(ws, raw);
  }

  async webSocketClose(ws, code, reason) {
    await this.env.METER.fetch(`http://meter/closed/${ws.deserializeAttachment().isHost ? "mac" : "phone"}/${code}`);
    return super.webSocketClose(ws, code, reason);
  }

  async alarm() {
    await this.env.METER.fetch("http://meter/alarm");
    return super.alarm();
  }
}
