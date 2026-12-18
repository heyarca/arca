import { useEffect, useState } from "react";
import type { DesktopData, WorldDepartment } from "./contract";
import { pollWhileVisible } from "./visiblePolling";

export const WORLD_POLL_MS = 3000;

/**
 * World's departments from the daemon: undefined while loading, null when this host cannot say. Read
 * every 3 s while the window is visible and the scene is on screen (`paused` false); an unchanged
 * answer leaves the floor alone and a failed read keeps what is on it.
 */
export function useWorldAgents(data: DesktopData, paused: boolean): WorldDepartment[] | null | undefined {
  const [value, setValue] = useState<WorldDepartment[] | null | undefined>(data.worldAgents ? undefined : null);
  useEffect(() => {
    const read = data.worldAgents;
    if (!read) { setValue(null); return; }
    if (paused) return;
    let current = true;
    const refresh = () => void Promise.resolve().then(read).then(
      (next) => { if (current) setValue((was) => JSON.stringify(was) === JSON.stringify(next) ? was : next); },
      () => { if (current) setValue((was) => was === undefined ? null : was); },
    );
    const stop = pollWhileVisible(refresh, WORLD_POLL_MS);
    return () => { current = false; stop(); };
  }, [data, paused]);
  return value;
}
