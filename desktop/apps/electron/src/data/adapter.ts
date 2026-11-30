// The single import seam between the two desktop hosts. The React UI keeps its
// imports unchanged; the Electron build points them at this module (a vite
// alias over `src/data/contract`, `src/data/harness` and `src/data/recording`)
// and receives the HTTP-backed implementations whenever the renderer actually
// runs inside Electron. Inside Tauri everything falls through to the shared
// Tauri IPC implementations, so the same bundled module runs in both shells.

import { desktopData } from "../../../desktop/src/data/contract";
import { nativeHarnessData } from "../../../desktop/src/data/harness";
import { recordingData } from "../../../desktop/src/data/recording";
import type { DesktopData } from "../../../desktop/src/data/contract";
import type { HarnessData } from "../../../desktop/src/data/harness";
import type { RecordingData } from "../../../desktop/src/data/recording";
import { DaemonClient } from "./daemon";
import { electronDesktopData, electronHarnessData, electronRecordingData } from "./electronData";
import { DEFAULT_ARCA_ORIGIN, createElectronSignIn } from "./electronSignIn";
import type { ElectronSignIn } from "./electronSignIn";

/// What the Electron preload must expose on `window.arca` through
/// contextBridge. `config` is a plain value: the preload reads the daemon base
/// URL and the cloud origin synchronously at load time (from its own launch
/// arguments or a main-process handshake), while the secrets stay behind
/// asynchronous IPC. The harness bearer is the caller secret the main process
/// provisioned for its sidecar (0600 file or Keychain via safeStorage); the
/// sign-in record is the safeStorage-encrypted device credential. The renderer
/// never sees either outside these calls.
export interface ArcaElectronBridge {
  config: { daemonBaseUrl: string; cloudOrigin?: string };
  openExternal(url: string): Promise<void>;
  harnessBearer(): Promise<string>;
  loadSignInRecord(): Promise<string | null>;
  saveSignInRecord(record: string): Promise<void>;
  deleteSignInRecord(): Promise<void>;
}

declare global {
  interface Window {
    arca?: ArcaElectronBridge;
  }
}

export function isElectronRuntime(): boolean {
  return typeof navigator !== "undefined" && /Electron\/\d/.test(navigator.userAgent);
}

function bridgeOf(explicit?: ArcaElectronBridge): ArcaElectronBridge {
  const bridge = explicit ?? (typeof window !== "undefined" ? window.arca : undefined);
  if (bridge === undefined) {
    throw new Error("the Electron preload did not install the window.arca bridge");
  }
  return bridge;
}

export interface ElectronRuntime {
  data: DesktopData;
  harness: HarnessData;
  recording: RecordingData;
  signIn: ElectronSignIn;
  dispose(): void;
}

/// Builds the HTTP-backed stack from a preload bridge: the sign-in device flow
/// against the cloud origin, a DaemonClient fenced to the signed-in identity,
/// and the harness over `http://127.0.0.1:4733/v3/...` (or the configured base).
export function createElectronRuntime(bridge?: ArcaElectronBridge): ElectronRuntime {
  const resolved = bridgeOf(bridge);
  const cloudOrigin = resolved.config.cloudOrigin ?? DEFAULT_ARCA_ORIGIN;
  const signIn = createElectronSignIn({
    origin: cloudOrigin,
    shell: { openExternal: (url) => resolved.openExternal(url) },
    secrets: {
      get: () => resolved.loadSignInRecord(),
      set: (record) => resolved.saveSignInRecord(record),
      delete: () => resolved.deleteSignInRecord(),
    },
  });
  const client = new DaemonClient({
    baseUrl: resolved.config.daemonBaseUrl,
    bearer: () => resolved.harnessBearer(),
    // The daemon's provisioned identity must be the signed-in owner, exactly
    // like the native socket client verifies its peer before the first call.
    expectedIdentity: async () => {
      const snapshot = signIn.snapshot();
      return snapshot.state.status === "linked"
        ? { issuer: cloudOrigin, userId: snapshot.state.identity.userId }
        : null;
    },
    verifyServer: true,
  });
  const runtime: ElectronRuntime = {
    signIn,
    data: electronDesktopData({
      signIn,
      shell: { openExternal: (url) => resolved.openExternal(url) },
      clipboard: { writeText: (text) => navigator.clipboard.writeText(text) },
    }),
    harness: electronHarnessData({ client, ownerGeneration: () => signIn.ownerGeneration() }),
    recording: electronRecordingData,
    dispose: () => signIn.dispose(),
  };
  return runtime;
}

let runtime: ElectronRuntime | null = null;

/// The process-wide stack; built on first use so importing this module in the
/// Tauri shell stays free of Electron work.
export function electronRuntime(): ElectronRuntime {
  if (runtime === null) runtime = createElectronRuntime();
  return runtime;
}

export function createElectronData(bridge?: ArcaElectronBridge): DesktopData {
  return createElectronRuntime(bridge).data;
}

export function selectDesktopData(): DesktopData {
  return isElectronRuntime() ? electronRuntime().data : desktopData;
}

export function selectHarnessData(): HarnessData {
  return isElectronRuntime() ? electronRuntime().harness : nativeHarnessData;
}

export function selectRecordingData(): RecordingData {
  return isElectronRuntime() ? electronRuntime().recording : recordingData;
}
