// HTTP client for the arca-harnessd sidecar (docs/architecture/v3, PR #82). The
// daemon serves the Harness v3 routes on loopback tcp with bearer-token
// authentication and Server-Sent Events for run event streams. Every HTTP error
// is an ErrorBody JSON document ({code, message}); transport failures become the
// same shape with the code "unavailable", so screens consume one error form.

export type ErrorBodyLike = { code: string; message: string };
export type ServiceIdentityLike = { issuer: string; userId: string };

export interface DaemonClientOptions {
  /// Loopback base of the sidecar, e.g. "http://127.0.0.1:4733". In the
  /// Electron renderer this is the shell's loopback proxy, which injects the
  /// caller secret into every request - the proxy is the auth boundary.
  baseUrl: string;
  /// The caller secret of the tcp endpoint. Optional: the Electron renderer
  /// never holds it, so it constructs the client without one and sends no
  /// Authorization header at all; the main-process proxy authenticates every
  /// request. Direct daemon callers (tests, native tools) pass it here.
  bearer?: () => Promise<string>;
  /// The signed-in owner the daemon must serve (issuer + userId of the cloud
  /// identity). While it returns an identity, GET /v3/identity must match
  /// before the first authenticated request; null (unlinked) disables the fence.
  expectedIdentity?: () => Promise<ServiceIdentityLike | null>;
  /// Verify the daemon's HMAC challenge proof before the first bearer leaves
  /// this process. The proof endpoint is part of the tcp contract, so the check
  /// refuses a rogue loopback listener that does not hold the shared secret.
  verifyServer?: boolean;
  fetch?: typeof fetch;
}

/// An HTTP response the daemon answered with a non-2xx status. The SSE stream
/// path needs the status and raw body to decide between fatal and retryable.
export class HttpFailure extends Error {
  readonly status: number;
  readonly body: string;

  constructor(status: number, body: string) {
    super(`the daemon answered HTTP ${status}`);
    this.status = status;
    this.body = body;
  }
}

const statusFallbacks: Record<number, string> = {
  400: "badRequest",
  401: "unauthorized",
  403: "forbidden",
  404: "notFound",
  405: "methodNotAllowed",
  409: "idempotencyConflict",
  410: "approvalExpired",
  413: "payloadTooLarge",
  503: "unavailable",
};

/// The ErrorBody of a non-2xx answer: the daemon's JSON body when it parses,
/// otherwise a stable code derived from the status alone.
export function errorOf(status: number, body: string): ErrorBodyLike {
  try {
    const parsed: unknown = JSON.parse(body);
    if (typeof parsed === "object" && parsed !== null) {
      const fields = parsed as Record<string, unknown>;
      if (typeof fields.code === "string" && typeof fields.message === "string") {
        return { code: fields.code, message: fields.message };
      }
    }
  } catch {
    // The body was not JSON; fall through to the status fallback.
  }
  return { code: statusFallbacks[status] ?? (status >= 500 ? "internal" : "badRequest"), message: "" };
}

/// Parses one Server-Sent Events stream incrementally. Only the fields the
/// daemon sends are interpreted (`event`, `id`, `data`); keep-alive comment
/// lines are ignored.
export interface SseEvent { name: string | null; id: string | null; data: string }

export function createSseParser(onEvent: (event: SseEvent) => void): {
  push(chunk: Uint8Array): void;
  flush(): void;
} {
  const decoder = new TextDecoder();
  let buffer = "";
  let name: string | null = null;
  let id: string | null = null;
  let data: string[] = [];
  const dispatch = () => {
    if (name === null && id === null && data.length === 0) return;
    onEvent({ name, id, data: data.join("\n") });
    name = null;
    id = null;
    data = [];
  };
  const line = (raw: string) => {
    const text = raw.endsWith("\r") ? raw.slice(0, -1) : raw;
    if (text === "") {
      dispatch();
      return;
    }
    if (text.startsWith(":")) return;
    const colon = text.indexOf(":");
    const field = colon === -1 ? text : text.slice(0, colon);
    let value = colon === -1 ? "" : text.slice(colon + 1);
    if (value.startsWith(" ")) value = value.slice(1);
    if (field === "event") name = value;
    else if (field === "data") data.push(value);
    else if (field === "id") id = value;
  };
  return {
    push(chunk: Uint8Array) {
      buffer += decoder.decode(chunk, { stream: true });
      let index = buffer.indexOf("\n");
      while (index !== -1) {
        line(buffer.slice(0, index));
        buffer = buffer.slice(index + 1);
        index = buffer.indexOf("\n");
      }
    },
    flush() {
      if (buffer !== "") {
        line(buffer);
        buffer = "";
      }
      dispatch();
    },
  };
}

function joinUrl(base: string, path: string): string {
  return `${base.replace(/\/+$/, "")}${path.startsWith("/") ? path : `/${path}`}`;
}

function constantTimeEquals(left: string, right: string): boolean {
  if (left.length !== right.length) return false;
  let difference = 0;
  for (let index = 0; index < left.length; index += 1) {
    difference |= left.charCodeAt(index) ^ right.charCodeAt(index);
  }
  return difference === 0;
}

async function hmacHex(secret: string, message: string): Promise<string> {
  const key = await crypto.subtle.importKey(
    "raw",
    new TextEncoder().encode(secret),
    { name: "HMAC", hash: "SHA-256" },
    false,
    ["sign"],
  );
  const signature = await crypto.subtle.sign("HMAC", key, new TextEncoder().encode(message));
  return [...new Uint8Array(signature)].map((byte) => byte.toString(16).padStart(2, "0")).join("");
}

export class DaemonClient {
  readonly #options: DaemonClientOptions;
  readonly #fetchImpl: typeof fetch;
  #verified: Promise<void> | null = null;

  constructor(options: DaemonClientOptions) {
    if (options.verifyServer && !options.bearer) {
      throw new Error("verifyServer needs the caller secret; the renderer proxy client must not enable it");
    }
    this.#options = options;
    this.#fetchImpl = options.fetch ?? fetch.bind(globalThis);
  }

  /// One JSON request/response round trip. Rejects with the ErrorBody shape of
  /// the daemon answer, or `{code: "unavailable"}` when the transport failed.
  async json<T>(method: "GET" | "POST" | "PUT" | "DELETE", path: string, body?: unknown, signal?: AbortSignal): Promise<T> {
    await this.#authorize();
    const headers: Record<string, string> = {};
    if (this.#options.bearer) headers.authorization = `Bearer ${await this.#options.bearer()}`;
    if (body !== undefined) headers["content-type"] = "application/json";
    const text = await this.#read(method, path, headers, body === undefined ? undefined : JSON.stringify(body), signal);
    return JSON.parse(text) as T;
  }

  /// A text answer (an HTML page) read as data, never loaded as a document.
  async text(path: string, signal?: AbortSignal): Promise<string> {
    await this.#authorize();
    const headers: Record<string, string> = {};
    if (this.#options.bearer) headers.authorization = `Bearer ${await this.#options.bearer()}`;
    return this.#read("GET", path, headers, undefined, signal);
  }

  async upload<T>(path: string, file: Blob, signal?: AbortSignal, contentType = "audio/wav"): Promise<T> {
    await this.#authorize();
    const response = await this.#send("POST", path, { "content-type": contentType }, file, signal);
    if (!response.ok) throw errorOf(response.status, await response.text());
    return response.json();
  }

  async postStream(path: string, body: unknown): Promise<Response> {
    await this.#authorize();
    const headers: Record<string, string> = { accept: "text/event-stream", "content-type": "application/json" };
    if (this.#options.bearer) headers.authorization = `Bearer ${await this.#options.bearer()}`;
    const response = await this.#send("POST", path, headers, JSON.stringify(body), undefined);
    if (!response.ok) throw errorOf(response.status, await response.text());
    return response;
  }

  /// Opens the SSE response of `GET .../events` after the preflight checks.
  /// Non-2xx answers throw `HttpFailure`; the caller decides the page.
  async openEvents(path: string, lastEventId: number | null, signal: AbortSignal): Promise<Response> {
    await this.#authorize();
    const headers: Record<string, string> = { accept: "text/event-stream" };
    if (this.#options.bearer) headers.authorization = `Bearer ${await this.#options.bearer()}`;
    if (lastEventId !== null) headers["last-event-id"] = String(lastEventId);
    const response = await this.#send("GET", path, headers, undefined, signal);
    if (!response.ok) {
      const body = await response.text().catch(() => "");
      throw new HttpFailure(response.status, body);
    }
    return response;
  }

  async #read(
    method: "GET" | "POST" | "PUT" | "DELETE",
    path: string,
    headers: Record<string, string>,
    body: string | undefined,
    signal: AbortSignal | undefined,
  ): Promise<string> {
    const response = await this.#send(method, path, headers, body, signal);
    const text = await response.text().catch(() => {
      throw { code: "internal", message: "the daemon answer could not be read" };
    });
    if (!response.ok) throw errorOf(response.status, text);
    return text;
  }

  async #send(
    method: "GET" | "POST" | "PUT" | "DELETE",
    path: string,
    headers: Record<string, string>,
    body: BodyInit | undefined,
    signal: AbortSignal | undefined,
  ): Promise<Response> {
    let response: Response;
    try {
      response = await this.#fetchImpl(joinUrl(this.#options.baseUrl, path), {
        method,
        headers,
        body,
        signal,
        redirect: "error",
      });
    } catch (error) {
      if (signal?.aborted || error instanceof Error && error.name === "AbortError") throw error;
      throw { code: "unavailable", message: "" };
    }
    return response;
  }

  /// The preflight of the first authenticated request: the server proof and the
  /// identity fence. Both run once per client; a failure clears the memo so a
  /// restarted daemon (same secret) is re-verified on the next request.
  #authorize(): Promise<void> {
    if (this.#verified === null) {
      this.#verified = (async () => {
        if (this.#options.verifyServer) await this.#verifyServerProof();
        await this.#checkIdentity();
      })();
      this.#verified.catch(() => {
        this.#verified = null;
      });
    }
    return this.#verified;
  }

  /// The unauthenticated challenge proof of the tcp endpoint: hex HMAC-SHA256
  /// over the "harnessd-server" prefix and the challenge as sent, keyed with
  /// the caller secret. A listener that cannot produce it never sees the
  /// bearer. A client without a bearer must not enable this check - it cannot
  /// key the HMAC, and in the Electron renderer the proxy in the main process
  /// owns the secret instead.
  async #verifyServerProof(): Promise<void> {
    const bearer = this.#options.bearer;
    if (!bearer) throw new Error("verifyServer needs the caller secret");
    const nonce = [...crypto.getRandomValues(new Uint8Array(32))]
      .map((byte) => byte.toString(16).padStart(2, "0"))
      .join("");
    const response = await this.#send("GET", `/v3/identity?challenge=${nonce}`, {}, undefined, undefined);
    if (!response.ok) {
      throw { code: "identityMismatch", message: "the daemon refused the challenge proof" };
    }
    let proof = "";
    try {
      const body: unknown = await response.json();
      if (typeof body === "object" && body !== null && typeof (body as Record<string, unknown>).proof === "string") {
        proof = (body as Record<string, unknown>).proof as string;
      }
    } catch {
      // A non-JSON proof answer fails the comparison below.
    }
    const expected = await hmacHex(await bearer(), `harnessd-server${nonce}`);
    if (!constantTimeEquals(proof, expected)) {
      throw { code: "identityMismatch", message: "the daemon failed the challenge proof" };
    }
  }

  /// The provisioned identity of the daemon must be the signed-in owner's,
  /// exactly like the native socket client verifies before its first call.
  async #checkIdentity(): Promise<void> {
    const expected = await this.#options.expectedIdentity?.() ?? null;
    if (expected === null) return;
    // Without a bearer the proxy adds its own Authorization header upstream;
    // the fence still compares the daemon's answer to the signed-in owner.
    const headers: Record<string, string> = {};
    if (this.#options.bearer) headers.authorization = `Bearer ${await this.#options.bearer()}`;
    const response = await this.#send("GET", "/v3/identity", headers, undefined, undefined);
    const text = await response.text().catch(() => "");
    if (!response.ok) throw errorOf(response.status, text);
    let identity: ServiceIdentityLike | null = null;
    try {
      const parsed: unknown = JSON.parse(text);
      if (typeof parsed === "object" && parsed !== null) {
        const fields = parsed as Record<string, unknown>;
        if (typeof fields.issuer === "string" && typeof fields.userId === "string") {
          identity = { issuer: fields.issuer, userId: fields.userId };
        }
      }
    } catch {
      // Falls through to the mismatch refusal.
    }
    if (identity === null || identity.issuer !== expected.issuer || identity.userId !== expected.userId) {
      throw { code: "identityMismatch", message: "" };
    }
  }
}
