import { useCallback, useEffect, useState } from "react";
import type { AccountIdentity, CloudProfile, DesktopData } from "./contract";

/**
 * The linked account's cloud profile; null while signed out, loading, or
 * offline. `reload` reads the row again after a save, so the card shows the
 * server-confirmed values; a later identity change discards any response of
 * the previous account.
 */
export function useCloudProfile(
  data: DesktopData,
  identity: AccountIdentity | null,
): { profile: CloudProfile | null; reload: () => void } {
  const [profile, setProfile] = useState<CloudProfile | null>(null);
  const [nonce, setNonce] = useState(0);
  const reload = useCallback(() => setNonce(current => current + 1), []);
  const { userId, organizationId } = identity ?? {};
  useEffect(() => {
    if (!userId || !organizationId) {
      setProfile(null);
      return;
    }
    let current = true;
    void (async () => {
      try {
        const result = await data.cloudProfile();
        if (current) setProfile(result);
      } catch {
        if (current) setProfile(null);
      }
    })();
    return () => { current = false; };
  }, [data, userId, organizationId, nonce]);
  return { profile, reload };
}
