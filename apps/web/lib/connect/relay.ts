/**
 * Client for the ARCA Connect relay's account routes (docs/ARCA-PEOPLE.md §3).
 * `GET /owners/mine` lists the relay owners bound to the account a proof
 * names; it is the only relay call the ARCA server makes.
 */

import { normalizeArcaOwner, normalizeHandle } from "../people/logic";

export const DEFAULT_RELAY_URL = "https://arca-connect.arca-labs.workers.dev";
export const RELAY_TIMEOUT_MS = 8000;

export interface RelayOwner {
  ownerId: string;
  handle: string;
}

export interface RelayOptions {
  baseUrl?: string;
  fetchImpl?: typeof fetch;
  timeoutMs?: number;
}

export function relayBaseUrl(): string {
  return (process.env.ARCA_CONNECT_RELAY_URL?.trim() || DEFAULT_RELAY_URL).replace(/\/+$/, "");
}

/** Keeps the entries whose owner id and handle are valid; drops the rest. */
export function validOwners(body: unknown): RelayOwner[] | null {
  const owners = (body as { owners?: unknown } | null)?.owners;
  if (!Array.isArray(owners)) return null;
  const out = new Map<string, RelayOwner>();
  for (const entry of owners) {
    const e = (entry ?? {}) as Record<string, unknown>;
    const ownerId = normalizeArcaOwner(typeof e.ownerId === "string" ? e.ownerId : null);
    const handle = normalizeHandle(typeof e.handle === "string" ? e.handle : null);
    // One row per owner: a repeated id would make the upsert touch a row twice.
    if (ownerId && handle && !out.has(ownerId)) out.set(ownerId, { ownerId, handle });
  }
  return [...out.values()];
}

/** The relay owners bound to the proof's account, or null when the relay
 *  cannot be reached, answers anything but 200, or answers malformed JSON. */
export async function fetchMyOwners(proof: string, options: RelayOptions = {}): Promise<RelayOwner[] | null> {
  const { baseUrl = relayBaseUrl(), fetchImpl = fetch, timeoutMs = RELAY_TIMEOUT_MS } = options;
  try {
    const res = await fetchImpl(`${baseUrl}/owners/mine`, {
      method: "GET",
      headers: { "x-arca-proof": proof, accept: "application/json" },
      signal: AbortSignal.timeout(timeoutMs),
      cache: "no-store",
    });
    if (res.status !== 200) {
      console.error("arca.connect.relay_status", res.status);
      return null;
    }
    return validOwners(await res.json());
  } catch (err) {
    console.error("arca.connect.relay_failed", err instanceof Error ? err.name : "unknown");
    return null;
  }
}
