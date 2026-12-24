export type CloudReason = "otherMac" | "off" | "full" | "signedOut" | "offline";
export type CloudStatus = {
  on: boolean; reason: CloudReason | null; lastSync: number | null; records: number; waiting: number; erasing: boolean;
};
export type CloudRead = { at: string; who: "mac" | "device" | "web"; why: "sync" | "phone" | "export"; count: number };
export type MemoryExport = { kind: "memory"; format: "json" | "md"; text: string };

export interface CloudMemoryData {
  /** Local checkpoint only. Never contacts the server. */
  status(): Promise<CloudStatus>;
  enable(takeover?: boolean): Promise<{ on: true }>;
  disable(everything: boolean): Promise<{ on: false; erasing: boolean; reason: CloudReason | null }>;
  export(format: MemoryExport["format"], signal: AbortSignal): Promise<"saved" | "cancelled">;
  reads(signal: AbortSignal): Promise<{ reads: CloudRead[] }>;
}
