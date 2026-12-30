import { useEffect, useReducer, useState } from "react";
import type { MemoryData, MemoryIndex } from "./memory";
import { pollWhileVisible } from "./visiblePolling";

/** The live index, re-read every few seconds so new chat memory appears without a reload. */
export function useMemoryIndex(memory: MemoryData | null) {
  const [state, setState] = useState<{ index: MemoryIndex | null; failed: boolean }>({ index: null, failed: false });
  const [revision, refresh] = useReducer((value: number) => value + 1, 0);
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
        if (!current) return;
        lastSequence = sequence;
        // Without a sequence every read brings an index. An equal one stays the same object, so what
        // depends on it is not read again.
        setState((prev) => ({ index: sequence === undefined && JSON.stringify(prev.index) === JSON.stringify(index) ? prev.index : index, failed: false }));
      } catch {
        if (current) setState((prev) => ({ index: prev.index, failed: prev.index === null }));
      } finally { reading = false; }
    };
    void read();
    const stop = pollWhileVisible(read, 3000, false);
    return () => { current = false; stop(); };
  }, [memory, revision]);
  return { ...state, refresh };
}

