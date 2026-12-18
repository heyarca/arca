import { useEffect, useState } from "react";
import type { MemoryData, MemoryIndex } from "./memory";
import { pollWhileVisible } from "./visiblePolling";

/** The live index, re-read every few seconds so new chat memory appears without a reload. */
export function useMemoryIndex(memory: MemoryData | null) {
  const [state, setState] = useState<{ index: MemoryIndex | null; failed: boolean }>({ index: null, failed: false });
  useEffect(() => {
    if (!memory) return;
    let current = true;
    let reading = false;
    let lastSequence: number | undefined;
    const read = async () => {
      if (reading) return;
      reading = true;
      try {
        const sequence = await memory.memorySequence?.();
        if (!current || (sequence !== undefined && sequence === lastSequence)) return;
        const index = await memory.memoryIndex();
        if (current) { lastSequence = sequence; setState({ index, failed: false }); }
      } catch {
        if (current) setState((prev) => ({ index: prev.index, failed: prev.index === null }));
      } finally { reading = false; }
    };
    const stop = pollWhileVisible(read, 3000);
    return () => { current = false; stop(); };
  }, [memory]);
  return state;
}

