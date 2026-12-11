import { useCallback, useEffect, useState } from "react";
import type { NotesData, NotesSnapshot } from "./notes";
import { pollWhileVisible } from "./visiblePolling";

const RESCAN_MS = 60_000;

/** A cheap fingerprint so an unchanged vault does not re-render every list. */
function fingerprint(snap: NotesSnapshot): string {
  let sum = 0;
  for (const note of snap.notes) sum += note.mtimeMs;
  return [snap.vault?.id, snap.detected.map((v) => v.id).join(), snap.notes.length, sum, snap.truncated].join("|");
}

/**
 * The notes on this Mac. The first read happens when Memory opens; the vault is scanned again
 * when the window regains focus or becomes visible, and once a minute while it stays in view.
 * `null` while loading or when this build has no local notes.
 */
export function useNotes(api: NotesData | undefined) {
  const [snap, setSnap] = useState<NotesSnapshot | null>(null);
  const apply = useCallback((next: NotesSnapshot) => {
    setSnap((prev) => (prev && fingerprint(prev) === fingerprint(next) ? prev : next));
  }, []);
  useEffect(() => {
    if (!api) { setSnap(null); return; }
    let alive = true;
    let reading = false;
    const read = () => {
      if (reading) return;
      reading = true;
      api.snapshot().then((next) => { if (alive) apply(next); }, () => undefined).finally(() => { reading = false; });
    };
    const stop = pollWhileVisible(read, RESCAN_MS);
    window.addEventListener("focus", read);
    return () => { alive = false; stop(); window.removeEventListener("focus", read); };
  }, [api, apply]);
  const connect = useCallback((vaultId?: string) => api?.connect(vaultId).then(apply, () => undefined), [api, apply]);
  const disconnect = useCallback(() => api?.disconnect().then(apply, () => undefined), [api, apply]);
  const rescan = useCallback(() => { void api?.snapshot().then(apply, () => undefined); }, [api, apply]);
  return { snap, connect, disconnect, rescan };
}
