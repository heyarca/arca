// The only API surface the renderer sees across the context bridge; everything
// else stays behind the isolation boundary. No Node.js APIs cross it.
export type ArcaAppInfo = { version: string; platform: NodeJS.Platform };

// The renderer calls the Harness v3 API with plain fetch against this base URL;
// the paths after it are exactly the daemon's /v3 routes.
export type HarnessEndpointInfo = { baseUrl: string };

export type ArcaBridge = {
  appInfo(): Promise<ArcaAppInfo>;
  harnessEndpoint(): Promise<HarnessEndpointInfo>;
};
