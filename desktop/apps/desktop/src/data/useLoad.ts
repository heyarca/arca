import { useCallback, useEffect, useRef, useState } from "react";

/** Loads one value when the page opens; `reload` reads it again. A failed read keeps the last value. */
export function useLoad<T>(read: (() => Promise<T>) | undefined) {
  const [value, setValue] = useState<T>();
  const [failed, setFailed] = useState(false);
  const latest = useRef(read);
  latest.current = read;
  const alive = useRef(true);
  const reload = useCallback(async () => {
    const run = latest.current;
    if (!run) return undefined;
    try {
      const next = await run();
      if (alive.current) { setValue(next); setFailed(false); }
      return next;
    } catch {
      if (alive.current) setFailed(true);
      return undefined;
    }
  }, []);
  useEffect(() => { alive.current = true; void reload(); return () => { alive.current = false; }; }, [reload]);
  return { value, setValue, failed, reload };
}

/** The text of a daemon failure (`{message}`), for the few places that show the engine's own reason. */
export function reasonOf(error: unknown): string | undefined {
  const message = typeof error === "object" && error && "message" in error ? (error as { message: unknown }).message : undefined;
  return typeof message === "string" && message.trim() ? message.trim().slice(0, 240) : undefined;
}
