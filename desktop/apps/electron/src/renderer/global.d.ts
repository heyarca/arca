import type { ArcaBridge } from "../bridge";

declare global {
  interface Window {
    arca?: ArcaBridge;
  }
}

export {};
