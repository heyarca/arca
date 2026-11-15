// Public edge for the Mac Studio transcription service. The Studio has no open
// port: this Worker reaches it through a Cloudflare Tunnel (Workers VPC binding).
// Auth is the Studio's own bearer token; this layer only forwards two paths.
export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    const allowed =
      (request.method === "GET" && url.pathname === "/healthz") ||
      (request.method === "POST" && url.pathname === "/v1/transcribe") ||
      (request.method === "GET" && url.pathname === "/v1/stats");
    if (!allowed) return new Response("not found", { status: 404 });
    try {
      return await env.STUDIO.fetch(`http://127.0.0.1:18090${url.pathname}`, {
        method: request.method,
        headers: request.headers,
        body: request.method === "POST" ? request.body : undefined,
      });
    } catch (err) {
      // Tunnel down / Studio asleep: say so plainly so the caller falls back.
      return Response.json({ error: "studio_unreachable" }, { status: 503 });
    }
  },
};
