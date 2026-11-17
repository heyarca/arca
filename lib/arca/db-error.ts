/** Drizzle wraps driver errors as "Failed query: <sql>"; the reason (permission,
 *  read-only, missing relation) is on `cause`. Never includes connection info. */
export function dbErrorText(err: unknown): string {
  if (!(err instanceof Error)) return String(err);
  const cause = (err as { cause?: unknown }).cause;
  const reason = cause instanceof Error ? cause.message : cause ? String(cause) : "";
  const head = err.message.split("\n")[0].slice(0, 120);
  return reason ? `${head} — ${reason}` : head;
}
