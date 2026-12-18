// "Ask about a screen": the explicitly enabled global shortcut that starts a
// chat draft from the screen in front of the person. The Electron shell owns
// the capture; the renderer only receives a finished PNG for the draft.

export type ScreenAskStatus = {
  enabled: boolean;
  /// The shortcut is live; false means another app holds the key combination.
  registered: boolean;
  permission: "granted" | "required";
  accelerator: string;
};

export type ScreenAskCapture = { name: string; bytes: Uint8Array<ArrayBuffer> };

export type ScreenAskData = {
  status(): Promise<ScreenAskStatus>;
  enable(): Promise<ScreenAskStatus>;
  disable(): Promise<ScreenAskStatus>;
  openPermissionSettings(): Promise<void>;
  /// One capture per call; the listener adds it to a new chat draft.
  onCaptured(listener: (capture: ScreenAskCapture) => void): () => void;
  /// The capture could not run (denied permission or an empty frame).
  onUnavailable(listener: () => void): () => void;
};
