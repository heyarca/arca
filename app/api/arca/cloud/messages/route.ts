export const runtime = "nodejs";
export const dynamic = "force-dynamic";
export const maxDuration = 300;

import { deviceIdFromRequest } from "@/lib/arca/device";
import { authorizeInvite, composioEntity } from "@/lib/cloud";
import { reserveCloudUsage } from "@/lib/cloud-meter";
import { callOpenAI, fromOpenAIResponse, needsUnsupportedTool, toAnthropicStream, toOpenAIRequest } from "@/lib/anthropic-compat";
import { isChatRouter, isChatTurn } from "@/lib/arca/monthly-limits-logic";
import { CHAT_TURN_MODEL_PREFIX, checkChatCap } from "@/lib/arca/monthly-limits";
import { finishUsageAttempt } from "@/lib/arca/usage";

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

  let body: Record<string, unknown>;
  try {
    const json: unknown = await req.json();
    if (!json || typeof json !== "object" || Array.isArray(json)) throw new Error("expected an object");
    body = json as Record<string, unknown>;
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

  const chatTurn = isChatTurn(body);
  const admission = await reserveCloudUsage(auth.email, "chat", {
    model: chatTurn ? `${CHAT_TURN_MODEL_PREFIX}${model}` : undefined,
    checkMonthly: chatTurn || isChatRouter(body)
      ? (tx, owner, now) => checkChatCap(tx, owner, now, chatTurn && body.stream === true, deviceIdFromRequest(req) ?? undefined)
      : undefined,
  });
  if ("response" in admission) return admission.response;

  // A turn counts when the provider accepts it, even if a streaming client
  // disconnects. Known upstream failures release only the monthly turn.
  const { attempt } = admission;
  try {
    const upstream = await callOpenAI(toOpenAIRequest(body), key);
    if (!upstream.ok) {
      await finishUsageAttempt(attempt, { ok: false, error: `HTTP ${upstream.status}` });
      const detail = (await upstream.text()).slice(0, 300);
      return Response.json({ type: "error", error: { type: "api_error", message: `upstream ${upstream.status}: ${detail}` } }, { status: upstream.status === 429 ? 429 : 502 });
    }
    await finishUsageAttempt(attempt, { ok: true });
    if (body.stream) {
      return new Response(toAnthropicStream(upstream.body!), {
        headers: { "content-type": "text/event-stream", "cache-control": "no-store" },
      });
    }
    return Response.json(fromOpenAIResponse((await upstream.json()) as Record<string, unknown>), { headers: { "cache-control": "no-store" } });
  } catch {
    await finishUsageAttempt(attempt, { ok: false, error: "upstream request failed" });
    return Response.json({ type: "error", error: { type: "api_error", message: "ARCA Cloud could not reach its model provider." } }, { status: 502 });
  }
}
