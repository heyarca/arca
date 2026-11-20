// The Studio has no open port. The Worker reaches loopback through the VPC binding.
const MAX_REQUEST_BYTES = 25 * 1024 * 1024 + 64 * 1024;

async function matchesBearer(header, secret) {
  if (!header || !/^Bearer /i.test(header)) return false;
  const encoder = new TextEncoder();
  const [provided, expected] = await Promise.all([
    crypto.subtle.digest("SHA-256", encoder.encode(header.slice(7))),
    crypto.subtle.digest("SHA-256", encoder.encode(secret)),
  ]);
  // Cloudflare Workers exposes timingSafeEqual; the test stub supplies Node's equivalent.
  return crypto.subtle.timingSafeEqual(provided, expected);
}

const worker = {
  async fetch(request, env) {
    const { pathname } = new URL(request.url);
    const health = request.method === "GET" && pathname === "/healthz";
    const upload = request.method === "POST" && pathname === "/v1/transcribe";
    const stats = request.method === "GET" && pathname === "/v1/stats";
    if (!health && !upload && !stats) return new Response("not found", { status: 404 });
    if (!health) {
      if (!env.ARCA_STT_TOKEN) return Response.json({ error: "studio_not_configured" }, { status: 503 });
      if (!await matchesBearer(request.headers.get("authorization"), env.ARCA_STT_TOKEN)) {
        return Response.json({ error: "unauthorized" }, { status: 401 });
      }
    }

    const tooLarge = () => Response.json({ error: "request_too_large" }, { status: 413 });
    let limitExceeded = false;
    let body;
    const headers = new Headers(request.headers);
    if (upload) {
      const length = headers.get("content-length");
      if (length !== null && !/^\d+$/.test(length)) {
        return Response.json({ error: "invalid_content_length" }, { status: 400 });
      }
      if (length !== null && Number(length) > MAX_REQUEST_BYTES) return tooLarge();
      if (!request.body || !/^multipart\/form-data(?:;|$)/i.test(headers.get("content-type") ?? "")) {
        return Response.json({ error: "multipart_audio_required" }, { status: 400 });
      }
      // A transformed body is streamed with no assumed length. Enforce the limit
      // independently of any caller-supplied Content-Length.
      headers.delete("content-length");
      let received = 0;
      body = request.body.pipeThrough(new TransformStream({
        transform(chunk, controller) {
          received += chunk.byteLength;
          if (received > MAX_REQUEST_BYTES) {
            limitExceeded = true;
            controller.error(new Error("request_too_large"));
          } else {
            controller.enqueue(chunk);
          }
        },
      }));
    }

    try {
      const response = await env.STUDIO.fetch(`http://127.0.0.1:18090${pathname}`, {
        method: request.method,
        headers,
        body,
        signal: request.signal,
      });
      return limitExceeded ? tooLarge() : response;
    } catch {
      // Tunnel down / Studio asleep: say so plainly so the caller falls back.
      return limitExceeded ? tooLarge() : Response.json({ error: "studio_unreachable" }, { status: 503 });
    }
  },
};

export default worker;
