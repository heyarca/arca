// Anthropic Messages API in, OpenAI Chat Completions out.
//
// ARCA's app and server speak the Anthropic Messages shape everywhere; THE
// ZONE's paid model key is now OpenAI. This one module translates, so callers
// (the /api/arca/cloud/messages proxy and the server-side `compatClient`) keep
// their request/response shape and no paid Anthropic call remains.
//
// Not translated: Anthropic server tools (web_search, computer use) are dropped
// — a request that needs computer use is rejected by the caller instead.

import { openAiKey, openAiNotesModel } from "@/lib/config";

type Json = Record<string, unknown>;

export function cloudModel(): string {
  return process.env.OPENAI_CLOUD_MODEL?.trim() || openAiNotesModel();
}

function blocks(content: unknown): Json[] {
  if (typeof content === "string") return [{ type: "text", text: content }];
  return Array.isArray(content) ? (content as Json[]) : [];
}

function text(content: unknown): string {
  return blocks(content)
    .map((b) => (b.type === "text" ? String(b.text ?? "") : ""))
    .join("");
}

/** True when the request needs something OpenAI chat cannot do (computer use). */
export function needsUnsupportedTool(body: Json): boolean {
  return Array.isArray(body.tools) && (body.tools as Json[]).some((t) => String(t.type ?? "").startsWith("computer"));
}

export function toOpenAIRequest(body: Json): Json {
  const messages: Json[] = [];
  if (body.system) messages.push({ role: "system", content: text(body.system) });

  for (const m of (body.messages as Json[] | undefined) ?? []) {
    const parts = blocks(m.content);
    if (m.role === "assistant") {
      const calls = parts
        .filter((b) => b.type === "tool_use")
        .map((b) => ({
          id: String(b.id),
          type: "function",
          function: { name: String(b.name), arguments: JSON.stringify(b.input ?? {}) },
        }));
      const t = text(parts);
      messages.push({ role: "assistant", content: t || null, ...(calls.length ? { tool_calls: calls } : {}) });
      continue;
    }
    // user turn: tool results become role=tool messages (they must directly
    // follow the assistant tool_calls), the rest stays one user message.
    for (const b of parts.filter((p) => p.type === "tool_result")) {
      messages.push({ role: "tool", tool_call_id: String(b.tool_use_id), content: text(b.content) || "ok" });
    }
    const content = parts.flatMap((b): Json[] => {
      if (b.type === "text") return [{ type: "text", text: String(b.text ?? "") }];
      const src = b.source as Json | undefined;
      if (b.type === "image" && src?.type === "base64") {
        return [{ type: "image_url", image_url: { url: `data:${src.media_type};base64,${src.data}` } }];
      }
      return [];
    });
    if (content.length) messages.push({ role: "user", content });
  }

  const tools = ((body.tools as Json[] | undefined) ?? [])
    .filter((t) => t.input_schema)
    .map((t) => ({
      type: "function",
      function: { name: t.name, description: t.description ?? "", parameters: t.input_schema },
    }));

  const out: Json = {
    model: cloudModel(),
    messages,
    max_completion_tokens: body.max_tokens,
  };
  if (tools.length) {
    out.tools = tools;
    const tc = body.tool_choice as Json | undefined;
    if (tc?.type === "tool") out.tool_choice = { type: "function", function: { name: tc.name } };
    else if (tc?.type === "any") out.tool_choice = "required";
    else if (tc?.type === "none") out.tool_choice = "none";
  }
  const fmt = (body.output_config as Json | undefined)?.format as Json | undefined;
  if (fmt?.schema) {
    out.response_format = { type: "json_schema", json_schema: { name: "output", strict: false, schema: fmt.schema } };
  }
  if (body.stream) {
    out.stream = true;
    out.stream_options = { include_usage: true };
  }
  return out;
}

const STOP: Record<string, string> = { stop: "end_turn", tool_calls: "tool_use", length: "max_tokens" };

export function fromOpenAIResponse(res: Json): Json {
  const choice = ((res.choices as Json[]) ?? [])[0] ?? {};
  const msg = (choice.message as Json) ?? {};
  const content: Json[] = [];
  if (msg.content) content.push({ type: "text", text: String(msg.content) });
  for (const c of (msg.tool_calls as Json[] | undefined) ?? []) {
    const fn = c.function as Json;
    let input: unknown = {};
    try {
      input = JSON.parse(String(fn.arguments || "{}"));
    } catch {
      /* leave {} — caller validates the tool input */
    }
    content.push({ type: "tool_use", id: c.id, name: fn.name, input });
  }
  const u = (res.usage as Json) ?? {};
  return {
    id: res.id,
    type: "message",
    role: "assistant",
    model: res.model,
    content,
    stop_reason: STOP[String(choice.finish_reason)] ?? "end_turn",
    usage: { input_tokens: u.prompt_tokens ?? 0, output_tokens: u.completion_tokens ?? 0 },
  };
}

/** Re-emits an OpenAI chat SSE stream as the Anthropic Messages SSE events. */
export function toAnthropicStream(upstream: ReadableStream<Uint8Array>): ReadableStream<Uint8Array> {
  const enc = new TextEncoder();
  const dec = new TextDecoder();
  let buf = "";
  let started = false;
  let index = -1; // current Anthropic content block
  let open: "text" | "tool" | null = null;
  let toolSlot = -1; // OpenAI tool_calls[].index mapped to the open block
  let stop = "end_turn";
  let usage: Json = {};

  return new ReadableStream({
    async start(controller) {
      const send = (event: string, data: Json) =>
        controller.enqueue(enc.encode(`event: ${event}\ndata: ${JSON.stringify({ type: event, ...data })}\n\n`));
      const close = () => {
        if (open) send("content_block_stop", { index });
        open = null;
      };
      const reader = upstream.getReader();
      try {
        for (;;) {
          const { done, value } = await reader.read();
          if (done) break;
          buf += dec.decode(value, { stream: true });
          const lines = buf.split("\n");
          buf = lines.pop() ?? "";
          for (const line of lines) {
            if (!line.startsWith("data:")) continue;
            const payload = line.slice(5).trim();
            if (!payload || payload === "[DONE]") continue;
            const chunk = JSON.parse(payload) as Json;
            if (!started) {
              started = true;
              send("message_start", {
                message: { id: chunk.id, type: "message", role: "assistant", model: chunk.model, content: [], usage: { input_tokens: 0, output_tokens: 0 } },
              });
            }
            if (chunk.usage) usage = chunk.usage as Json;
            const choice = ((chunk.choices as Json[]) ?? [])[0];
            if (!choice) continue;
            const delta = (choice.delta as Json) ?? {};
            if (delta.content) {
              if (open !== "text") {
                close();
                index++;
                open = "text";
                send("content_block_start", { index, content_block: { type: "text", text: "" } });
              }
              send("content_block_delta", { index, delta: { type: "text_delta", text: delta.content } });
            }
            for (const c of (delta.tool_calls as Json[] | undefined) ?? []) {
              const fn = (c.function as Json) ?? {};
              if (c.id || open !== "tool" || toolSlot !== c.index) {
                close();
                index++;
                open = "tool";
                toolSlot = Number(c.index ?? 0);
                send("content_block_start", { index, content_block: { type: "tool_use", id: c.id, name: fn.name, input: {} } });
              }
              if (fn.arguments) send("content_block_delta", { index, delta: { type: "input_json_delta", partial_json: fn.arguments } });
            }
            if (choice.finish_reason) stop = STOP[String(choice.finish_reason)] ?? "end_turn";
          }
        }
        close();
        send("message_delta", { delta: { stop_reason: stop }, usage: { output_tokens: usage.completion_tokens ?? 0 } });
        send("message_stop", {});
      } catch (err) {
        send("error", { error: { type: "api_error", message: err instanceof Error ? err.message : "stream error" } });
      }
      controller.close();
    },
  });
}

export async function callOpenAI(body: Json, key = openAiKey()): Promise<Response> {
  if (!key) throw new Error("OPENAI_API_KEY is not configured");
  return fetch("https://api.openai.com/v1/chat/completions", {
    method: "POST",
    headers: { authorization: `Bearer ${key}`, "content-type": "application/json" },
    body: JSON.stringify(body),
  });
}

/** Drop-in for the slice of `new Anthropic()` the server uses: messages.create/parse. */
export function compatClient(): { messages: { create: (p: any) => Promise<any>; parse: (p: any) => Promise<any> } } {
  const create = async (params: Json) => {
    const res = await callOpenAI(toOpenAIRequest({ ...params, stream: false }));
    if (!res.ok) throw new Error(`OpenAI ${res.status}: ${(await res.text()).slice(0, 300)}`);
    return fromOpenAIResponse((await res.json()) as Json) as Json & { content: Json[] };
  };
  const parse = async (params: Json) => {
    const msg = await create(params);
    const fmt = (params.output_config as Json | undefined)?.format as { parse?: (s: string) => unknown } | undefined;
    const raw = msg.content.map((b) => (b.type === "text" ? String(b.text) : "")).join("");
    return { ...msg, parsed_output: fmt?.parse && raw ? fmt.parse(raw) : null };
  };
  return { messages: { create, parse } };
}
