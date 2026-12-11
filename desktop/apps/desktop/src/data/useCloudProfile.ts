import { useCallback, useEffect, useState } from "react";
import type { AccountIdentity, CloudProfile, DesktopData } from "./contract";

/**
 * The linked account's cloud profile; null while signed out, loading, or
 * offline. `reload` reads the row again after a save, so the card shows the
 * server-confirmed values. A row belongs to the owner that read it: after an
 * identity change it is null until the new owner's read lands.
 */
export function useCloudProfile(
  data: DesktopData,
  identity: AccountIdentity | null,
): { profile: CloudProfile | null; reload: () => void } {
  const [loaded, setLoaded] = useState<{ owner: string; profile: CloudProfile | null } | null>(null);
  const [nonce, setNonce] = useState(0);
  const reload = useCallback(() => setNonce(current => current + 1), []);
  const { userId, organizationId } = identity ?? {};
  const owner = userId && organizationId ? `${userId}:${organizationId}` : null;
  useEffect(() => {
    if (!owner) return;
    let current = true;
    void (async () => {
      try {
        const result = await data.cloudProfile();
        if (current) setLoaded({ owner, profile: result });
      } catch {
        if (current) setLoaded({ owner, profile: null });
      }
    })();
    return () => { current = false; };
  }, [data, owner, nonce]);
  return { profile: owner !== null && loaded?.owner === owner ? loaded.profile : null, reload };
}
