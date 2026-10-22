export const runtime = "nodejs";
export const dynamic = "force-dynamic";
export const maxDuration = 300;

import { authorizeInvite, composioEntity } from "@/lib/cloud";
import { meterCloud } from "@/lib/cloud-meter";
import { callOpenAI, fromOpenAIResponse, needsUnsupportedTool, toAnthropicStream, toOpenAIRequest } from "@/lib/anthropic-compat";

// A long meeting's structured report runs past 8K output tokens, and a cut-off
// tool call is a summary that fails outright. The meter bounds the spend.
const MAX_TOKENS_CAP = 16384;

// Anthropic Messages endpoint for invited testers, served by OpenAI (see
// lib/anthropic-compat.ts). Body gets a max_tokens cap and a model allowlist.
export async function POST(req: Request): Promise<Response> {
  const auth = authorizeInvite(req);
  if (!auth) return Response.json({ type: "error", error: { type: "authentication_error", message: "invalid or expired ARCA invite code" } }, { status: 401 });
  const key = process.env.OPENAI_API_KEY?.trim();
  if (!key) return Response.json({ type: "error", error: { type: "api_error", message: "ARCA Cloud has no model key configured" } }, { status: 500 });

  const limited = await meterCloud(auth.email, "chat");
  if (limited) return limited;

  let body: Record<string, unknown>;
  try {
    body = (await req.json()) as Record<string, unknown>;
  } catch {
    return Response.json({ type: "error", error: { type: "invalid_request_error", message: "invalid json" } }, { status: 400 });
  }
  const model = String(body.model ?? "");
  if (!model.startsWith("claude-")) {
    return Response.json({ type: "error", error: { type: "invalid_request_error", message: "model not allowed" } }, { status: 400 });
  }
  body.max_tokens = Math.min(Number(body.max_tokens ?? 4096), MAX_TOKENS_CAP);
  // Anthropic wants an opaque id here, not an email — reuse the entity hash.
  body.metadata = { user_id: composioEntity(auth.email) };

  if (needsUnsupportedTool(body)) {
    return Response.json({ type: "error", error: { type: "invalid_request_error", message: "computer use is not available on ARCA Cloud" } }, { status: 400 });
  }

  // The app still speaks Anthropic Messages; the model behind it is OpenAI.
  const upstream = await callOpenAI(toOpenAIRequest(body), key);
  if (!upstream.ok) {
    const detail = (await upstream.text()).slice(0, 300);
    return Response.json({ type: "error", error: { type: "api_error", message: `upstream ${upstream.status}: ${detail}` } }, { status: upstream.status === 429 ? 429 : 502 });
  }
  if (body.stream) {
    return new Response(toAnthropicStream(upstream.body!), {
      headers: { "content-type": "text/event-stream", "cache-control": "no-store" },
    });
  }
  return Response.json(fromOpenAIResponse((await upstream.json()) as Record<string, unknown>), { headers: { "cache-control": "no-store" } });
}
