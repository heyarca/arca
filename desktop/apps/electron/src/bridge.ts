// The only API surface the renderer sees across the context bridge; everything
// else stays behind the isolation boundary. No Node.js APIs cross it.
export type ArcaAppInfo = { version: string; platform: NodeJS.Platform };

// The renderer calls the Harness v3 API with plain fetch against this base URL;
// the paths after it are exactly the daemon's /v3 routes. The base URL points
// at the shell's loopback proxy, which injects the caller secret: the bearer
// never crosses this bridge, and null means the proxy is not up yet.
export type HarnessEndpointInfo = { baseUrl: string };

export type ArcaBridge = {
  appInfo(): Promise<ArcaAppInfo>;
  harnessEndpoint(): Promise<HarnessEndpointInfo | null>;
  // Opens a web URL through the OS; the main process refuses non-http(s)
  // schemes, so the renderer cannot launch local handlers.
  openExternal(url: string): Promise<void>;
  // The sign-in device credential, stored by the main process under userData
  // (safeStorage-encrypted, 0600; plaintext 0600 when safeStorage is
  // unavailable). The renderer never sees the storage location or keyring.
  loadSignInRecord(): Promise<string | null>;
  saveSignInRecord(record: string): Promise<void>;
  deleteSignInRecord(): Promise<void>;
};
