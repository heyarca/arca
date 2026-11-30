import { useEffect, useRef, useState } from "react";
import type { MemoryViewData } from "../screens/local/Memory";
import type { DesktopData, MemoryGraph } from "./contract";

/** Maps the stored graph to the Memory screen's view data; an empty body is no body. */
function toViewData(graph: MemoryGraph): MemoryViewData {
  return {
    nodes: graph.nodes.map((node) => ({
      id: node.id,
      label: node.label,
      kind: node.kind,
      createdAt: node.createdAt,
      source: node.source,
      text: node.text.trim() === "" ? undefined : node.text,
    })),
    edges: graph.edges.map((edge) => ({
      id: edge.id,
      a: edge.nodeA,
      b: edge.nodeB,
      strength: edge.strength ?? 0.5,
      isInsight: edge.isInsight,
      insightText: edge.insightText,
    })),
  };
}

/** The device-local memory graph; null keeps the screen's store-unavailable state. */
export function useMemory(data: DesktopData): { memory: MemoryViewData | null } {
  const [memory, setMemory] = useState<MemoryViewData | null>(null);
  const reads = useRef(0);
  useEffect(() => {
    let current = true;
    const read = ++reads.current;
    void (async () => {
      try {
        const graph = await data.memoryGraph();
        if (current && read === reads.current) setMemory(toViewData(graph));
      } catch {
        if (current && read === reads.current) setMemory(null);
      }
    })();
    return () => { current = false; };
  }, [data]);
  return { memory };
}
