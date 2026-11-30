import { useEffect, useRef } from "react";
import type { BrainData, PersonChange } from "./brain";

// Live brain subscription for one entity: the callback fires on every
// committed claim/promise/signal so an open dossier or chat card host
// re-renders without a manual reload.
export function usePersonChanges(brain: BrainData, entityId: string | null, onChange: (change: PersonChange) => void): void {
  const handler = useRef(onChange);
  handler.current = onChange;
  useEffect(() => {
    if (entityId === null) return;
    const callback = (change: PersonChange) => handler.current(change);
    const unsubscribe = brain.subscribePerson(entityId, callback);
    return () => {
      unsubscribe();
      brain.unsubscribePerson(entityId, callback);
    };
  }, [brain, entityId]);
}
