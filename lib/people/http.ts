/**
 * Shared request plumbing for /api/brain/people/* routes: owner resolution,
 * the account user (commitments are user-scoped, the brain is owner-scoped),
 * JSON bodies, and PeopleError → HTTP mapping.
 */

import { ZodError, type ZodType } from "zod";

import { resolveOwner } from "@/lib/brain/owner";
import { hasDatabase } from "@/lib/db/client";
import { PeopleError, peopleDb, type Database } from "./store";

export interface PeopleContext {
  client: Database;
  owner: string;
  /** Set when the owner is an account (`user:<uuid>`). */
  userId: string | null;
}

/** The DB and owner for a request, or the Response to return instead. */
export async function peopleContext(req: Request): Promise<PeopleContext | Response> {
  if (!hasDatabase()) return Response.json({ error: "ARCA Brain has no database configured" }, { status: 503 });
  // Owner first: an unauthenticated request must not be the one that runs
  // the schema bootstrap on a cold runtime.
  const owner = await resolveOwner(req);
  if (!owner) return Response.json({ error: "unauthorized" }, { status: 401 });
  const client = await peopleDb();
  if (!client) return Response.json({ error: "ARCA Brain has no database configured" }, { status: 503 });
  const userId = owner.startsWith("user:") ? owner.slice(5) : null;
  return { client, owner, userId };
}

export function isResponse(v: unknown): v is Response {
  return v instanceof Response;
}

export async function parseBody<T>(req: Request, schema: ZodType<T>): Promise<T | Response> {
  let raw: unknown;
  try {
    raw = await req.json();
  } catch {
    return Response.json({ error: "invalid json" }, { status: 400 });
  }
  const parsed = schema.safeParse(raw);
  if (!parsed.success) {
    return Response.json({ error: "invalid body", issues: parsed.error.issues.slice(0, 5) }, { status: 400 });
  }
  return parsed.data;
}

/** Maps a thrown PeopleError to its status; anything else is a 500 with the
 *  message logged, not returned (it may carry SQL). */
export function errorResponse(err: unknown, where: string): Response {
  if (err instanceof PeopleError) return Response.json({ error: err.message }, { status: err.status });
  if (err instanceof ZodError) return Response.json({ error: "invalid body" }, { status: 400 });
  console.error(`arca.people.${where}_failed`, err instanceof Error ? err.message : err);
  return Response.json({ error: "internal error" }, { status: 500 });
}

export const UUID_RE = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
