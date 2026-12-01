export type SnapshotStatus = {
  mode: "off" | "paused" | "on";
  permission: "granted" | "required";
  excludes: string[];
  bytes: number;
};

export type SnapshotDay = {
  day: string;
  apps: { name: string; seconds: number }[];
  projects: { name: string; seconds: number }[];
};

export type SnapshotData = {
  status(): Promise<SnapshotStatus | null>;
  enable(): Promise<SnapshotStatus>;
  setMode(mode: "off" | "on" | "paused"): Promise<SnapshotStatus>;
  setExcludes(excludes: string[]): Promise<SnapshotStatus>;
  openPermissionSettings(): Promise<void>;
  deleteAll(): Promise<SnapshotStatus>;
  days(projectNames: string[]): Promise<SnapshotDay[]>;
  onChange(listener: () => void): () => void;
};
