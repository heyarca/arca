import { createHash } from "node:crypto";
import { composioEntity, isFreeTier } from "@/lib/cloud";

const COMPOSIO = "https://backend.composio.dev/api/v3";
const TOOLKITS = new Set(["gmail", "googlecalendar", "googledrive", "slack", "notion", "github", "linear", "todoist"]);
const TOOLS = new Set([
  "GMAIL_FETCH_EMAILS", "GMAIL_GET_PROFILE", "GMAIL_REPLY_TO_THREAD", "GMAIL_SEND_EMAIL",
  "GOOGLECALENDAR_CREATE_EVENT", "GOOGLECALENDAR_EVENTS_LIST", "GOOGLECALENDAR_LIST_CALENDARS",
  "GOOGLEDRIVE_GET_ABOUT", "GOOGLEDRIVE_LIST_FILES",
  "SLACK_FETCH_TEAM_INFO", "SLACK_FIND_USER_BY_EMAIL_ADDRESS", "SLACK_LIST_CONVERSATIONS", "SLACK_SEARCH_MESSAGES", "SLACK_SEND_MESSAGE",
]);
const EMAIL_ATTACHMENT_TOOLS = new Set(["GMAIL_SEND_EMAIL", "GMAIL_REPLY_TO_THREAD"]);

type Deps = {
  credentials(req: Request): Promise<{ sessionEmail: string | null; deviceEmail: string | null; owner?: string | null; organizationId?: string } | Response>;
  inviteEmail(req: Request): string | null;
  apiKey(): string | undefined;
  meter(email: string): Promise<Response | null>;
  fetch: typeof fetch;
};

const error = (code: string, status: number) => Response.json({ error: code }, { status });
const realEmail = (email: string | null) => email && !isFreeTier(email) ? email : null;
const record = (obj: unknown): obj is Record<string, unknown> => Boolean(obj && typeof obj === "object" && !Array.isArray(obj));
const items = (obj: unknown) => record(obj) && Array.isArray(obj.items) ? obj.items.filter(record) : [];

export function createConnectorHandler(deps: Deps) {
  return async (req: Request, path: string[]) => {
    // Prefer a verified account or linked device. A personal invite is separately
    // authorized for its own existing connector entity, never for an account from the request body.
    const identity = await deps.credentials(req);
    if (identity instanceof Response) return identity;
    const email = realEmail(identity.sessionEmail) ?? realEmail(identity.deviceEmail) ?? realEmail(deps.inviteEmail(req));
    if (!email) return error("connector_sign_in_required", 401);
    // A daemon says whose account it was started for; a device since linked to another account must not act for it.
    const expected = req.headers.get("x-arca-expected-owner");
    if (expected !== null && expected !== (identity.owner ?? null)) return error("connector_owner_mismatch", 403);

    const profile = req.headers.get("x-arca-expected-profile");
    if (profile !== null) {
      if (!identity.owner || !identity.organizationId) return error("connector_profile_mismatch", 403);
      const actual = createHash("sha256").update(JSON.stringify([identity.organizationId, identity.owner])).digest("hex");
      if (profile !== actual) return error("connector_profile_mismatch", 403);
    }
    const result = (body: unknown) => Response.json(body, {
      headers: { "cache-control": "no-store", ...(profile ? { "x-arca-profile": profile } : {}) },
    });
    const op = path.join("/");
    const tool = path.length === 3 && path[0] === "tools" && path[1] === "execute" && TOOLS.has(path[2]) ? path[2] : null;
    const list = req.method === "GET" && path.length === 1 && op === "connected_accounts";
    const configs = req.method === "GET" && path.length === 1 && op === "auth_configs";
    const link = req.method === "POST" && path.length === 2 && op === "connected_accounts/link";
    const upload = req.method === "POST" && path.length === 3 && op === "files/upload/request";
    if (!list && !configs && !link && !upload && !(req.method === "POST" && tool)) return error("connector_operation_unsupported", 404);

    const toolkit = configs ? new URL(req.url).searchParams.get("toolkit_slug") : null;
    if (configs && (!toolkit || !TOOLKITS.has(toolkit))) return error("connector_toolkit_invalid", 400);
    const body: unknown = req.method === "POST" ? await req.json().catch(() => null) : {};
    if (!record(body)) return error("connector_body_invalid", 400);
    if (link && (typeof body.auth_config_id !== "string" || !body.auth_config_id)) return error("connector_config_required", 400);
    if (upload && (body.toolkit_slug !== "gmail" || typeof body.tool_slug !== "string" || !EMAIL_ATTACHMENT_TOOLS.has(body.tool_slug)
      || typeof body.filename !== "string" || typeof body.mimetype !== "string" || typeof body.md5 !== "string")) {
      return error("connector_attachment_invalid", 400);
    }
    if (tool && (!record(body.arguments) || (body.connected_account_id !== undefined && typeof body.connected_account_id !== "string"))) {
      return error("connector_body_invalid", 400);
    }

    const key = deps.apiKey();
    if (!key) return error("connector_unconfigured", 503);
    const limited = await deps.meter(email);
    if (limited) return limited;
    const entity = composioEntity(email);
    const upstream = (operation: string, mode: { query?: URLSearchParams; json?: Record<string, unknown> } = {}) => {
      const url = new URL(`${COMPOSIO}/${operation}`);
      if (mode.query) url.search = mode.query.toString();
      return deps.fetch(url, {
        method: mode.json ? "POST" : "GET",
        headers: { "x-api-key": key, ...(mode.json ? { "content-type": "application/json" } : {}) },
        body: mode.json ? JSON.stringify(mode.json) : undefined,
        redirect: "error",
      });
    };
    const scopedAccounts = () => upstream("connected_accounts", { query: new URLSearchParams({ user_ids: entity }) });

    try {
      if (list || tool) {
        const accounts = await scopedAccounts();
        if (!accounts.ok) return error("connector_upstream_failed", 502);
        const entries = items(await accounts.json()).filter((x) =>
          // Require both the scoped provider query and the owner on the returned account.
          x.user_id === entity && typeof x.id === "string" && typeof x.status === "string"
          && record(x.toolkit) && typeof x.toolkit.slug === "string",
        );
        if (list) {
          return result({ items: entries.map(({ id, status, toolkit }) => ({ id, status, toolkit: { slug: (toolkit as { slug: string }).slug } })) });
        }
        const account = entries.find((x) => x.status === "ACTIVE"
          && (x.toolkit as { slug: string }).slug.toUpperCase() === tool!.split("_")[0]
          && (!body.connected_account_id || x.id === body.connected_account_id));
        if (!account) return error("connector_account_not_found", 404);
        const returned = await upstream(op, { json: { user_id: entity, connected_account_id: account.id, arguments: body.arguments } });
        if (!returned.ok) return error("connector_upstream_failed", 502);
        return result(await returned.json());
      }
      if (configs) {
        const returned = await upstream("auth_configs", { query: new URLSearchParams({ toolkit_slug: toolkit! }) });
        if (!returned.ok) return error("connector_upstream_failed", 502);
        return result({ items: items(await returned.json()).filter((x) => typeof x.id === "string").map(({ id }) => ({ id })) });
      }
      if (link) {
        const returned = await upstream("connected_accounts/link", { json: { user_id: entity, auth_config_id: body.auth_config_id } });
        if (!returned.ok) return error("connector_upstream_failed", 502);
        const json: unknown = await returned.json();
        if (!record(json)) return error("connector_upstream_failed", 502);
        return result({ redirect_url: json.redirect_url ?? json.redirectUrl, connected_account_id: json.connected_account_id ?? json.connectedAccountId });
      }
      const { toolkit_slug, tool_slug, filename, mimetype, md5 } = body;
      const returned = await upstream("files/upload/request", { json: { toolkit_slug, tool_slug, filename, mimetype, md5 } });
      if (!returned.ok) return error("connector_upstream_failed", 502);
      return result(await returned.json());
    } catch {
      return error("connector_upstream_failed", 502);
    }
  };
}
