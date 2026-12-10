// The Arca cloud device sign-in flow of the Electron shell. It is the same
// flow the Tauri host drives (arca-core `SignIn` + `ProfileSignIn`): mint a
// device credential, open the browser URL `flow=device`, poll `/api/arca/me`
// until the cloud links the device, and store the credential for restore. The
// browser opens through the Electron main process (`shell.openExternal`); the
// credential and the browser URL never enter the webview content. Publication
// mirrors `ProfileSignIn`: monotone revisions, a relay scope that stays
// unconfigured in this build, and an owner generation that advances whenever
// the fenced owner appears, changes or disappears.

import type {
  AccountIdentity,
  SignInSnapshot,
  SignInState,
} from "../../../desktop/src/data/contract";

/// The command errors the desktop UI consumes. Only the serialize-side union
/// is produced here; the wider deserialize union is a client-side concern.
type CommandError = SignInSnapshot["error"];
type ArcaFailure = Extract<CommandError, { kind: "arca" }>["error"];

const ARCA_FAILURE_KINDS = new Set([
  "invalidOrigin",
  "unsupportedBrowserOrigin",
  "accountChanged",
  "signOutWhileSaving",
  "http",
  "server",
  "invalidResponse",
  "invalidCredential",
  "secretStore",
]);

/// The cloud client of this module throws only ArcaFailure shapes; anything
/// else becomes the transport failure the UI already models.
function thrownArcaFailure(error: unknown): ArcaFailure {
  if (typeof error === "object" && error !== null) {
    const kind = (error as Record<string, unknown>).kind;
    if (typeof kind === "string" && ARCA_FAILURE_KINDS.has(kind)) return error as ArcaFailure;
  }
  return { kind: "http", error: { kind: "requestFailed" } };
}

export { ARCA_DEVICE_ORIGIN as DEFAULT_ARCA_ORIGIN } from "../deviceRequest";
import { ARCA_DEVICE_ORIGIN as DEFAULT_ARCA_ORIGIN } from "../deviceRequest";

/// Matches the Google sign-in state cookie lifetime on the Arca server.
export const SIGN_IN_LIFETIME_MS = 5 * 60 * 1000;
export const POLL_INTERVAL_MS = 2_000;

/// The stored device credential and the owner it was linked for. The record is
/// written by the Electron main process (safeStorage-encrypted, 0600 file);
/// this module only sees the abstract store.
export interface SignInSecrets {
  get(): Promise<string | null>;
  set(record: string): Promise<void>;
  delete(): Promise<void>;
}

export interface ElectronShell {
  openExternal(url: string): Promise<void>;
}

export interface ElectronSignInOptions {
  /// Canonical origin of the Arca deployment (the daemon's issuer scope).
  origin: string;
  shell: ElectronShell;
  secrets: SignInSecrets;
  fetch?: typeof fetch;
  pollIntervalMs?: number;
  lifetimeMs?: number;
  /// The 2s poll loop while waiting; tests drive polls manually instead.
  autoPoll?: boolean;
}

type DeviceStatusResult = { linked: false } | { linked: true; identity: AccountIdentity };

/// `email` is what lets the chat daemon prove this Mac's Gmail is the account's own; records from before it was stored have none.
interface StoredOwner { userId: string; organizationId: string; email?: string }

interface StoredRecord { token: string; owner: StoredOwner }

/// One pending browser attempt: the credential, the owner any link must match,
/// and the lifetime clock (the deadline does not move for manual checks).
interface Attempt {
  token: string;
  deviceId: string;
  boundOwner: StoredOwner | null;
  deadline: number;
  nextPollAt: number;
  polling: boolean;
}

type Phase =
  | { kind: "idle" }
  | { kind: "starting" }
  | { kind: "waiting"; attempt: Attempt }
  | { kind: "saving"; attempt: Attempt; identity: AccountIdentity }
  | { kind: "linked"; identity: AccountIdentity }
  | { kind: "cancelled" }
  | { kind: "expired" };

const DEVICE_TOKEN_PATTERN = /^d1\.[A-Za-z0-9_-]+\.[A-Za-z0-9_-]+$/;

/// The origin rules of arca-core: HTTPS, or HTTP on a loopback host, with no
/// credentials, exactly the root path, and no query or fragment.
function parseOrigin(input: string): string | null {
  let url: URL;
  try {
    url = new URL(input.trim());
  } catch {
    return null;
  }
  const loopback = isLoopbackHost(url.hostname);
  const valid = (url.protocol === "https:" || (url.protocol === "http:" && loopback)) &&
    url.username === "" && url.password === "" &&
    (url.pathname === "/" || url.pathname === "") &&
    url.search === "" && url.hash === "";
  return valid ? url.origin : null;
}

/// The loopback host rules of arca-core: the literal localhost domain (with or
/// without a trailing dot is not accepted there; keep the same strictness) and
/// literal loopback IPv4 127.0.0.0/8 or IPv6 ::1 addresses.
function isLoopbackHost(hostname: string): boolean {
  const host = hostname.replace(/^\[/, "").replace(/\]$/, "").split("%")[0] ?? "";
  if (host === "localhost") return true;
  if (host === "::1") return true;
  const octets = host.split(".").map((part) => Number(part));
  if (octets.length === 4 && octets.every((octet) => Number.isInteger(octet) && octet >= 0 && octet <= 255)) {
    return octets[0] === 127;
  }
  return false;
}

function canonicalBrowserOrigin(origin: string): boolean {
  return origin === DEFAULT_ARCA_ORIGIN || new URL(origin).hostname === "localhost";
}

function isLinkedState(state: SignInState): state is Extract<SignInState, { status: "linked" }> {
  return state.status === "linked";
}

function identityOf(state: SignInState): AccountIdentity | null {
  return isLinkedState(state) ? state.identity : null;
}

function ownerMatches(owner: StoredOwner, identity: AccountIdentity): boolean {
  return owner.userId === identity.userId && owner.organizationId === identity.organizationId;
}

export class ElectronSignInController {
  readonly #options: Required<Pick<ElectronSignInOptions, "pollIntervalMs" | "lifetimeMs" | "autoPoll">> & ElectronSignInOptions;
  readonly #fetchImpl: typeof fetch;
  #phase: Phase = { kind: "idle" };
  #revision = 0;
  #error: CommandError | null = null;
  #ownerGeneration = 0;
  #fencedOwner: string | null = null;
  #snapshot: SignInSnapshot = {
    revision: 0,
    state: { status: "starting" },
    error: null,
    relayGeneration: 0,
    relayConfigured: false,
    ownerGeneration: 0,
  };
  readonly #listeners = new Set<(snapshot: SignInSnapshot) => void>();
  #pollTimer: ReturnType<typeof setInterval> | null = null;
  #started = false;

  constructor(options: ElectronSignInOptions) {
    const origin = parseOrigin(options.origin);
    if (origin === null) {
      throw { kind: "arca", error: { kind: "invalidOrigin" } } satisfies CommandError;
    }
    this.#options = {
      ...options,
      origin,
      pollIntervalMs: options.pollIntervalMs ?? POLL_INTERVAL_MS,
      lifetimeMs: options.lifetimeMs ?? SIGN_IN_LIFETIME_MS,
      autoPoll: options.autoPoll ?? true,
    };
    this.#fetchImpl = options.fetch ?? fetch.bind(globalThis);
  }

  /// Restore once and, unless disabled, drive the poll loop like the Tauri
  /// shell does. Safe to call again; the loop only acts while waiting.
  begin(): void {
    if (this.#started) return;
    this.#started = true;
    void this.restore().catch(() => undefined);
    globalThis.document?.addEventListener("visibilitychange", this.#schedulePoll);
    this.#schedulePoll();
  }

  #schedulePoll = () => {
    const enabled = this.#started && this.#options.autoPoll && this.#phase.kind === "waiting" && !globalThis.document?.hidden;
    if (enabled && this.#pollTimer === null) {
      this.#pollTimer = setInterval(() => { void this.poll().catch(() => undefined); }, this.#options.pollIntervalMs);
    } else if (!enabled && this.#pollTimer !== null) {
      clearInterval(this.#pollTimer);
      this.#pollTimer = null;
    }
  };

  dispose(): void {
    this.#started = false;
    this.#schedulePoll();
    globalThis.document?.removeEventListener("visibilitychange", this.#schedulePoll);
    this.#listeners.clear();
  }

  snapshot(): SignInSnapshot {
    this.#expireIfDue();
    return this.#snapshot;
  }

  subscribe(listener: (snapshot: SignInSnapshot) => void): () => void {
    this.#listeners.add(listener);
    return () => this.#listeners.delete(listener);
  }

  ownerGeneration(): number {
    return this.#ownerGeneration;
  }

  /// The relay scope never advances in this build: the GitHub relay lives in
  /// the Rust store, so the published scope stays generation 0, unconfigured.
  relayGeneration(): number {
    return this.#snapshot.relayGeneration;
  }

  async start(): Promise<SignInState> {
    this.#expireIfDue();
    if (this.#phase.kind === "waiting" || this.#phase.kind === "starting" ||
        this.#phase.kind === "saving" || this.#phase.kind === "linked") {
      return this.#state();
    }
    const originError = canonicalBrowserOrigin(this.#options.origin)
      ? null
      : ({ kind: "unsupportedBrowserOrigin" } satisfies ArcaFailure);
    if (originError !== null) return this.#failIdle(originError);
    this.#setPhase({ kind: "starting" }, null);
    let boundOwner: StoredOwner | null = null;
    try {
      boundOwner = await this.#readStoredOwner();
    } catch (error) {
      const failure = thrownArcaFailure(error);
      return this.#failIdle(failure, { kind: "arca", error: failure });
    }
    let minted: { token: string; deviceId: string };
    try {
      minted = await this.#mintDevice();
    } catch (error) {
      const failure = thrownArcaFailure(error);
      return this.#failIdle(failure, { kind: "arca", error: failure });
    }
    // `flow=mac` lands on the minimal "connected" page; a server without it
    // treats the flow as the web app, and polling still detects the link.
    const url = `${this.#options.origin}/api/arca/auth/google?flow=mac&device=${encodeURIComponent(minted.token)}`;
    try {
      await this.#options.shell.openExternal(url);
    } catch {
      this.#setPhase({ kind: "cancelled" }, { kind: "openBrowser" });
      throw { kind: "openBrowser" } satisfies CommandError;
    }
    this.#setPhase({
      kind: "waiting",
      attempt: {
        token: minted.token,
        deviceId: minted.deviceId,
        boundOwner,
        deadline: Date.now() + this.#options.lifetimeMs,
        nextPollAt: Date.now(),
        polling: false,
      },
    }, null);
    return this.#state();
  }

  /// The manual check: polls now regardless of the interval, never extends the
  /// deadline. Rejections carry the same command error the snapshot carries.
  async checkAgain(): Promise<SignInState> {
    this.#expireIfDue();
    return this.#pollOnce(true);
  }

  /// One automatic poll step; the interval calls it and ignores failures.
  async poll(): Promise<SignInState> {
    this.#expireIfDue();
    return this.#pollOnce(false);
  }

  cancel(): SignInState {
    if (this.#phase.kind === "starting" || this.#phase.kind === "waiting") {
      this.#setPhase({ kind: "cancelled" }, null);
    }
    return this.#state();
  }

  async signOut(): Promise<SignInState> {
    if (this.#phase.kind === "saving") {
      const error = { kind: "arca", error: { kind: "signOutWhileSaving" } } satisfies CommandError;
      this.#publish(error);
      throw error;
    }
    this.#setPhase({ kind: "idle" }, null);
    try {
      await this.#options.secrets.delete();
    } catch {
      const error = {
        kind: "signOut",
        error: { kind: "secretStore", error: { kind: "unavailable" } },
      } satisfies CommandError;
      this.#publish(error);
      throw error;
    }
    this.#publish(null);
    return this.#state();
  }

  /// Revalidates the stored credential against `/api/arca/me`, including when
  /// this runtime was already linked. A different owner must use a different
  /// local profile; restore never silently rebinds the record.
  async restore(): Promise<SignInState> {
    let raw: string | null;
    try {
      raw = await this.#options.secrets.get();
    } catch (error) {
      const failure = thrownArcaFailure(error);
      return this.#failIdle(failure, { kind: "arca", error: failure });
    }
    if (raw === null) {
      this.#setPhase({ kind: "idle" }, null);
      this.#publish(null);
      return this.#state();
    }
    let record: StoredRecord;
    try {
      record = parseRecord(raw);
    } catch {
      return this.#failIdle({ kind: "invalidCredential" }, { kind: "arca", error: { kind: "invalidCredential" } });
    }
    let status: DeviceStatusResult;
    try {
      status = await this.#deviceStatus(record.token);
    } catch (error) {
      const failure = thrownArcaFailure(error);
      return this.#failIdle(failure, { kind: "arca", error: failure });
    }
    if (!status.linked) {
      this.#setPhase({ kind: "idle" }, null);
      this.#publish(null);
      return this.#state();
    }
    if (!ownerMatches(record.owner, status.identity)) {
      return this.#failIdle({ kind: "accountChanged" }, { kind: "arca", error: { kind: "accountChanged" } });
    }
    this.#setPhase({ kind: "linked", identity: status.identity }, null);
    this.#publish(null);
    return this.#state();
  }

  #state(): SignInState {
    switch (this.#phase.kind) {
      case "idle": return { status: "idle" };
      case "starting": return { status: "starting" };
      case "waiting": return { status: "waiting" };
      case "saving": return { status: "saving" };
      case "linked": return { status: "linked", identity: this.#phase.identity };
      case "cancelled": return { status: "cancelled" };
      case "expired": return { status: "expired" };
    }
  }

  #setPhase(phase: Phase, error: CommandError | null): void {
    this.#phase = phase;
    this.#publish(error);
  }

  /// Fails the active attempt: the phase falls back to idle, the error is
  /// published, and the command rejects with the same error.
  #failIdle(error: ArcaFailure, published?: CommandError): never {
    this.#setPhase({ kind: "idle" }, published ?? { kind: "arca", error });
    throw published ?? { kind: "arca", error };
  }

  #expireIfDue(): void {
    if (this.#phase.kind === "waiting" && Date.now() >= this.#phase.attempt.deadline) {
      this.#setPhase({ kind: "expired" }, null);
    }
  }

  async #pollOnce(manual: boolean): Promise<SignInState> {
    this.#expireIfDue();
    if (this.#phase.kind !== "waiting") return this.#state();
    const attempt = this.#phase.attempt;
    if (attempt.polling || (!manual && Date.now() < attempt.nextPollAt)) return { status: "waiting" };
    attempt.polling = true;
    attempt.nextPollAt = Date.now() + this.#options.pollIntervalMs;
    let status: DeviceStatusResult;
    try {
      status = await this.#deviceStatus(attempt.token);
    } catch (error) {
      const failure = thrownArcaFailure(error);
      attempt.polling = false;
      this.#publish({ kind: "arca", error: failure });
      throw { kind: "arca", error: failure } satisfies CommandError;
    }
    if (!status.linked) {
      attempt.polling = false;
      return { status: "waiting" };
    }
    if (attempt.boundOwner !== null && !ownerMatches(attempt.boundOwner, status.identity)) {
      this.#setPhase({ kind: "idle" }, { kind: "arca", error: { kind: "accountChanged" } });
      throw { kind: "arca", error: { kind: "accountChanged" } } satisfies CommandError;
    }
    this.#phase = { kind: "saving", attempt, identity: status.identity };
    this.#publish(null);
    const record: StoredRecord = {
      token: attempt.token,
      owner: { userId: status.identity.userId, organizationId: status.identity.organizationId, email: status.identity.email },
    };
    try {
      await this.#options.secrets.set(JSON.stringify(record));
    } catch {
      attempt.polling = false;
      this.#phase = { kind: "waiting", attempt };
      const error = { kind: "secretStore", error: { kind: "unavailable" } } satisfies ArcaFailure;
      this.#publish({ kind: "arca", error });
      throw { kind: "arca", error } satisfies CommandError;
    }
    this.#setPhase({ kind: "linked", identity: status.identity }, null);
    return this.#state();
  }

  /// Publishes the current phase with ProfileSignIn's rules: the error sticks
  /// while the state is unchanged, revisions increase on every change, and the
  /// owner generation advances exactly when the fenced owner changes.
  #publish(explicit: CommandError | null): void {
    this.#schedulePoll();
    const identity = identityOf(this.#state());
    const fencedOwner = identity === null ? null : JSON.stringify([this.#options.origin, identity.userId]);
    if (fencedOwner !== this.#fencedOwner) {
      this.#fencedOwner = fencedOwner;
      this.#ownerGeneration += 1;
    }
    const state = this.#state();
    const error = explicit ?? (statesEqual(state, this.#snapshot.state) ? this.#error : null);
    const candidate: SignInSnapshot = {
      revision: this.#revision,
      state,
      error,
      relayGeneration: 0,
      relayConfigured: false,
      ownerGeneration: this.#ownerGeneration,
    };
    if (snapshotsEqual(candidate, this.#snapshot)) return;
    this.#revision += 1;
    this.#snapshot = { ...candidate, revision: this.#revision };
    for (const listener of this.#listeners) listener(this.#snapshot);
  }

  async #readStoredOwner(): Promise<StoredOwner | null> {
    const raw = await this.#options.secrets.get();
    if (raw === null) return null;
    return parseRecord(raw).owner;
  }

  async #mintDevice(): Promise<{ token: string; deviceId: string }> {
    let response: Response;
    try {
      response = await this.#fetchImpl(`${this.#options.origin}/api/arca/device`, { method: "POST" });
    } catch {
      throw { kind: "http", error: { kind: "requestFailed" } } satisfies ArcaFailure;
    }
    if (response.status !== 200) {
      throw { kind: "server", endpoint: "mintDevice", status: response.status } satisfies ArcaFailure;
    }
    let body: unknown;
    try {
      body = await response.json();
    } catch {
      throw { kind: "invalidResponse", endpoint: "mintDevice" } satisfies ArcaFailure;
    }
    if (typeof body !== "object" || body === null) {
      throw { kind: "invalidResponse", endpoint: "mintDevice" } satisfies ArcaFailure;
    }
    const fields = body as Record<string, unknown>;
    const token = fields.token;
    const deviceId = fields.deviceId;
    if (typeof token !== "string" || DEVICE_TOKEN_PATTERN.test(token) === false ||
        typeof deviceId !== "string" || deviceId !== token.split(".")[1]) {
      throw { kind: "invalidResponse", endpoint: "mintDevice" } satisfies ArcaFailure;
    }
    return { token, deviceId };
  }

  async #deviceStatus(token: string): Promise<DeviceStatusResult> {
    let response: Response;
    try {
      response = await this.#fetchImpl(`${this.#options.origin}/api/arca/me`, {
        headers: { "x-arca-device": token },
      });
    } catch {
      throw { kind: "http", error: { kind: "requestFailed" } } satisfies ArcaFailure;
    }
    if (response.status !== 200) {
      throw { kind: "server", endpoint: "me", status: response.status } satisfies ArcaFailure;
    }
    let body: unknown;
    try {
      body = await response.json();
    } catch {
      throw { kind: "invalidResponse", endpoint: "me" } satisfies ArcaFailure;
    }
    if (typeof body !== "object" || body === null) {
      throw { kind: "invalidResponse", endpoint: "me" } satisfies ArcaFailure;
    }
    const fields = body as Record<string, unknown>;
    if (fields.linked !== true) return { linked: false };
    if (typeof fields.deviceId !== "string" || fields.deviceId !== token.split(".")[1]) {
      throw { kind: "invalidResponse", endpoint: "me" } satisfies ArcaFailure;
    }
    const identity = identityFromBody(fields);
    if (identity === null) throw { kind: "invalidResponse", endpoint: "me" } satisfies ArcaFailure;
    return { linked: true, identity };
  }
}

function identityFromBody(fields: Record<string, unknown>): AccountIdentity | null {
  const required = (value: unknown): string | null =>
    typeof value === "string" && value.trim() !== "" ? value : null;
  const userId = required(fields.userId);
  const organizationId = required(fields.organizationId);
  const email = required(fields.email);
  if (userId === null || organizationId === null || email === null) return null;
  const name = typeof fields.name === "string" && fields.name.trim() !== "" ? fields.name : null;
  const plan = typeof fields.plan === "string" ? fields.plan : null;
  let stats: AccountIdentity["stats"] = null;
  if (typeof fields.stats === "object" && fields.stats !== null) {
    const raw = fields.stats as Record<string, unknown>;
    stats = {
      sessionCount: typeof raw.sessionCount === "number" ? raw.sessionCount : 0,
      audioHours: typeof raw.audioHours === "number" ? raw.audioHours : null,
    };
  }
  return { userId, organizationId, email, name, plan, stats };
}

function parseRecord(raw: string): StoredRecord {
  const parsed: unknown = JSON.parse(raw);
  if (typeof parsed !== "object" || parsed === null) throw new Error("not a record");
  const fields = parsed as Record<string, unknown>;
  const token = fields.token;
  const owner = fields.owner;
  if (typeof token !== "string" || DEVICE_TOKEN_PATTERN.test(token) === false ||
      typeof owner !== "object" || owner === null) {
    throw new Error("not a record");
  }
  const ownerFields = owner as Record<string, unknown>;
  if (typeof ownerFields.userId !== "string" || typeof ownerFields.organizationId !== "string") {
    throw new Error("not a record");
  }
  return { token, owner: { userId: ownerFields.userId, organizationId: ownerFields.organizationId, ...(typeof ownerFields.email === "string" && ownerFields.email ? { email: ownerFields.email } : {}) } };
}

function statesEqual(left: SignInState, right: SignInState): boolean {
  return JSON.stringify(left) === JSON.stringify(right);
}

function snapshotsEqual(left: SignInSnapshot, right: SignInSnapshot): boolean {
  return left.error === right.error && left.relayGeneration === right.relayGeneration &&
    left.relayConfigured === right.relayConfigured && left.ownerGeneration === right.ownerGeneration &&
    statesEqual(left.state, right.state);
}

export function createElectronSignIn(options: ElectronSignInOptions): ElectronSignInController {
  const controller = new ElectronSignInController(options);
  controller.begin();
  return controller;
}

/// The view of the controller the data layer and the preload consume.
export interface ElectronSignIn {
  snapshot(): SignInSnapshot;
  subscribe(listener: (snapshot: SignInSnapshot) => void): () => void;
  start(): Promise<SignInState>;
  checkAgain(): Promise<SignInState>;
  cancel(): SignInState;
  signOut(): Promise<SignInState>;
  ownerGeneration(): number;
  relayGeneration(): number;
}
