import { containsRelaySecret, validateEvent } from "./events.ts";
import { longPoll } from "./longpoll.ts";
import { MaxRelayError, RUNNER_SCOPE_HEADER, runnerRequest } from "./runner-scope.ts";
import type { MaxOwner, createMaxStore } from "./store.ts";

type MaxRoutesDeps = {
  owner(request: Request): Promise<MaxOwner | null | Response>;
  store(): ReturnType<typeof createMaxStore>;
};

const jsonError = (error: string, status: number) => Response.json({ error }, { status, headers: { "cache-control": "no-store" } });
const json = (value: unknown, status = 200, scope?: string) => Response.json(value, {
  status, headers: { "cache-control": "no-store", ...(scope ? { [RUNNER_SCOPE_HEADER]: scope } : {}) },
});

export function createMaxRoutes(deps: MaxRoutesDeps) {
  const verified = (handler: (request: Request, who: MaxOwner) => Promise<Response>) => async (request: Request) => {
    const who = await deps.owner(request);
    if (who instanceof Response) return who;
    if (!who) return jsonError("unauthorized", 401);
    try {
      return await handler(request, who);
    } catch (err) {
      if (err instanceof MaxRelayError) return jsonError(err.code, err.status);
      // Drizzle errors may contain query parameters (including private event text).
      console.error("arca.max.store_failed");
      return jsonError("unavailable", 503);
    }
  };

  return {
    postEvent: verified(async (request, who) => {
      const runner = runnerRequest(request);
      const valid = validateEvent(await request.json().catch(() => null));
      if (!valid.ok) return jsonError(valid.error, 400);
      const store = deps.store();
      if (runner) {
        const { event, scope } = await store.appendRunnerEvent(who, runner, valid.value);
        return json({ event }, 201, scope);
      }
      const event = await store.appendEvent(who, valid.value);
      return event ? json({ event }, 201) : jsonError("unauthorized", 401);
    }),

    getEvents: verified(async (request, who) => {
      const runner = runnerRequest(request);
      const query = new URL(request.url).searchParams;
      const after = Number(query.get("after") ?? 0);
      if (!Number.isSafeInteger(after) || after < 0) return jsonError("after", 400);
      const wait = Math.min(25, Math.max(0, Number(query.get("wait") ?? 0) || 0));
      const waitOpts = { waitMs: wait * 1000, stepMs: 300 };
      const store = deps.store();
      if (runner) {
        if (runner.scope === null) {
          const discovery = await store.discoverRunner(who, runner);
          return json({ events: [], after: discovery.after }, 200, discovery.scope);
        }
        // Each iteration rechecks claim + proof. A change escapes the wait as 412/403.
        const events = await longPoll(async () => (await store.runnerEventsAfter(who, runner, after)).events, waitOpts);
        return json({ events }, 200, runner.scope);
      }
      const events = await longPoll(() => store.eventsAfter(who, after), waitOpts);
      return json({ events });
    }),

    heartbeat: verified(async (request, who) => {
      const runner = runnerRequest(request);
      if (!runner) return jsonError("runner_proof_required", 403);
      const body: unknown = await request.json().catch(() => null);
      if (!body || typeof body !== "object" || Array.isArray(body)) return jsonError("shape", 400);
      const raw = (body as { caps?: unknown }).caps;
      const caps = Array.isArray(raw) ? raw.filter((c): c is string => typeof c === "string").slice(0, 20) : [];
      if (containsRelaySecret(caps)) return jsonError("secret", 400);
      const scope = await deps.store().heartbeat(who, runner, caps);
      return new Response(null, { status: 204, headers: { "cache-control": "no-store", [RUNNER_SCOPE_HEADER]: scope } });
    }),

    getRunners: verified(async (request, who) => {
      if (runnerRequest(request)) return jsonError("runner_operation_unsupported", 400);
      return json({ runners: await deps.store().runnersFor(who) });
    }),
  };
}
