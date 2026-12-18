// The Settings-side data over the private chat daemon (see crates/arca-harnessd desktop_chat
// admin.rs and ops.rs). Every call is one fixed route; nothing here names an engine RPC.

import type { AdminData } from "../../../desktop/src/data/admin";
import type { DaemonClient } from "./daemon";

const enc = encodeURIComponent;

export function electronAdmin(client: DaemonClient): AdminData {
  const get = <T>(path: string, signal?: AbortSignal) => client.json<T>("GET", path, undefined, signal);
  const post = <T>(path: string, body: unknown = {}) => client.json<T>("POST", path, body);
  return {
    settings: () => get("/v3/chat/settings"),
    updateSettings: patch => post("/v3/chat/settings", patch),
    diagnostics: () => get("/v3/chat/diagnostics"),
    storage: () => get("/v3/chat/storage"),
    runCleanup: () => post("/v3/chat/storage/cleanup"),
    usage: (since, until, zone) => get("/v3/chat/usage?" + new URLSearchParams({ since, until, zone })),
    refreshPrices: async () => { await post("/v3/chat/usage/prices"); },
    keybindings: () => get("/v3/chat/keybindings"),
    setKeybinding: (command, key) => post("/v3/chat/keybindings", { command, key }),
    instance: id => get(`/v3/chat/providers/${enc(id)}/instance`),
    updateInstance: (id, patch) => post(`/v3/chat/providers/${enc(id)}/instance`, patch),
    addAccount: (driver, displayName) => post("/v3/chat/providers", { driver, displayName }),
    projectSettings: id => get(`/v3/chat/projects/${enc(id)}/settings`),
    updateProjectSettings: (id, patch) => post(`/v3/chat/projects/${enc(id)}/settings`, patch),
    secrets: () => get("/v3/chat/secrets"),
    addSecretProvider: (name, account) => post("/v3/chat/secrets", { name, account }),
    removeSecretProvider: id => post(`/v3/chat/secrets/${enc(id)}/remove`),
    checkSecret: (provider, reference) => post("/v3/chat/secrets/check", { provider, reference }),
    scanSessions: () => get("/v3/chat/agent-sessions"),
    importSessions: path => post("/v3/chat/agent-sessions", { path }),
    searchAcp: async query => (await get<{ agents: Awaited<ReturnType<AdminData["searchAcp"]>> }>("/v3/chat/acp?" + new URLSearchParams({ q: query }))).agents,
    addAcp: agentId => post("/v3/chat/acp", { agentId }),
  };
}
