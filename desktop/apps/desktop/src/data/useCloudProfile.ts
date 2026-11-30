import { useEffect, useState } from "react";
import type { AccountIdentity, CloudProfile, DesktopData } from "./contract";

/** The linked account's cloud profile; null while signed out, loading, or offline. */
export function useCloudProfile(
  data: DesktopData,
  identity: AccountIdentity | null,
): CloudProfile | null {
  const [profile, setProfile] = useState<CloudProfile | null>(null);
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
  }, [data, userId, organizationId]);
  return profile;
}
