import type { CloudMemoryData, MemoryExport } from "../../../desktop/src/data/cloudMemory";
import type { DaemonClient } from "./daemon";

const base = "/v3/memory/cloud";
export function electronCloudMemory(client: DaemonClient, save?: (file: MemoryExport) => Promise<"saved" | "cancelled">): CloudMemoryData {
  return {
    status: () => client.json("GET", base),
    enable: (takeover = false) => client.json("PUT", base, { takeover }),
    disable: everything => client.json("DELETE", base, { everything }),
    reads: signal => client.json("GET", base + "/reads", undefined, signal),
    export: async (format, signal) => {
      if (!save) throw new Error("Missing native save dialog");
      const text = await client.text(base + "/export?format=" + format, signal);
      signal.throwIfAborted();
      return save({ kind: "memory", format, text });
    },
  };
}
