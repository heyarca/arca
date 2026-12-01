import { useEffect, useState } from "react";

/** Reads an optional source once: undefined while loading, null when it is missing or fails. */
export function useSource<T>(read: (() => Promise<T>) | undefined, label: string): T | null | undefined {
  const [value, setValue] = useState<T | null | undefined>(read ? undefined : null);
  useEffect(() => {
    let current = true;
    if (!read) { setValue(null); return; }
    void Promise.resolve().then(read).then(
      (next) => { if (current) setValue(next); },
      (error: unknown) => { console.warn(`Arca: ${label} could not be read`, error); if (current) setValue(null); },
    );
    return () => { current = false; };
  }, [read, label]);
  return value;
}
