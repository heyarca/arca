//! Streaming model clients. The Anthropic Messages API is the primary path and
//! the OpenAI Responses API is the fallback, matching the Swift app's ClaudeChat
//! and OpenAIChat. Both requests stream server-sent events; every text delta is
//! forwarded as it arrives and the full reply text is returned when the stream
//! ends. Request bodies carry the shared ARCA system prompt.

use std::time::Duration;

use reqwest::{Client, header};
use serde::Serialize;
use url::Url;

use crate::ChatError;
use crate::key::ApiKey;
use crate::prompt;
use crate::store::ChatRole;

pub const DEFAULT_ANTHROPIC_ENDPOINT: &str = "https://api.anthropic.com/v1/messages";
pub const DEFAULT_OPENAI_ENDPOINT: &str = "https://api.openai.com/v1/responses";
pub const DEFAULT_ANTHROPIC_MODEL: &str = "claude-sonnet-5";
pub const DEFAULT_OPENAI_MODEL: &str = "gpt-4o-mini";
/// 8192 stays comfortably under Anthropic's synchronous-request timeout
/// threshold for non-streaming calls while giving ARCA room to finish a thought.
pub const MAX_OUTPUT_TOKENS: u32 = 8192;
const ANTHROPIC_VERSION: &str = "2023-06-01";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
/// A full streamed reply stays far below this; a dead connection is cut instead
/// of hanging the turn forever.
const STREAM_TIMEOUT: Duration = Duration::from_secs(300);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Provider {
    Anthropic,
    OpenAI,
}

/// One replayed turn: role plus markdown text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    pub role: ChatRole,
    pub text: String,
}

#[derive(Clone)]
pub struct ChatClient {
    http: Client,
    provider: Provider,
    endpoint: Url,
    model: String,
    key: ApiKey,
}

impl std::fmt::Debug for ChatClient {
    // The key is redacted by its own Debug implementation; the endpoint is not secret.
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ChatClient")
            .field("provider", &self.provider)
            .field("endpoint", &self.endpoint)
            .field("model", &self.model)
            .field("key", &self.key)
            .finish_non_exhaustive()
    }
}

#[derive(Serialize)]
struct AnthropicBody<'a> {
    model: &'a str,
    max_tokens: u32,
    stream: bool,
    system: String,
    messages: Vec<AnthropicMessage<'a>>,
}

#[derive(Serialize)]
struct AnthropicMessage<'a> {
    role: &'static str,
    content: Vec<AnthropicContent<'a>>,
}

#[derive(Serialize)]
struct AnthropicContent<'a> {
    r#type: &'static str,
    text: &'a str,
}

#[derive(Serialize)]
struct OpenAiBody<'a> {
    model: &'a str,
    max_output_tokens: u32,
    stream: bool,
    instructions: String,
    input: Vec<OpenAiMessage<'a>>,
}

#[derive(Serialize)]
struct OpenAiMessage<'a> {
    role: &'static str,
    content: Vec<OpenAiContent<'a>>,
}

#[derive(Serialize)]
struct OpenAiContent<'a> {
    r#type: &'static str,
    text: &'a str,
}

enum Step {
    Delta(String),
    Continue,
    Done,
}

impl ChatClient {
    pub fn new(
        provider: Provider,
        endpoint: Url,
        model: String,
        key: ApiKey,
    ) -> Result<Self, ChatError> {
        let http = Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(CONNECT_TIMEOUT)
            .timeout(STREAM_TIMEOUT)
            .build()
            .map_err(|_| ChatError::Transport)?;
        Ok(Self {
            http,
            provider,
            endpoint,
            model,
            key,
        })
    }

    /// Streams one reply for the replayed history, forwarding every text delta
    /// to `on_delta` as it arrives, and returns the full reply text.
    pub async fn stream_reply(
        &self,
        history: &[Turn],
        mut on_delta: impl FnMut(&str),
    ) -> Result<String, ChatError> {
        let system = prompt::system_prompt()?;
        let body = match self.provider {
            Provider::Anthropic => serde_json::to_vec(&self.anthropic_body(history, system))
                .map_err(|_| ChatError::InvalidResponse)?,
            Provider::OpenAI => serde_json::to_vec(&self.openai_body(history, system))
                .map_err(|_| ChatError::InvalidResponse)?,
        };
        let mut request = self
            .http
            .post(self.endpoint.clone())
            .header(header::CONTENT_TYPE, "application/json")
            .body(body);
        // Anthropic's API reads `x-api-key`; the bearer header carries the same
        // key for Messages-shaped proxies (the Swift app's ARCA Cloud path).
        if self.provider == Provider::Anthropic {
            request = request
                .header("x-api-key", self.key.expose())
                .header("anthropic-version", ANTHROPIC_VERSION);
        }
        request = request.header(
            header::AUTHORIZATION,
            format!("Bearer {}", self.key.expose()),
        );
        let mut response = request.send().await.map_err(|_| ChatError::Transport)?;
        let status = response.status();
        if !status.is_success() {
            return Err(ChatError::Api {
                status: status.as_u16(),
            });
        }
        let mut sse = SseBuffer::default();
        let mut reply = String::new();
        loop {
            let Some(chunk) = response.chunk().await.map_err(|_| ChatError::Transport)? else {
                break;
            };
            for data in sse.feed(&chunk) {
                match self.interpret(&data)? {
                    Step::Delta(delta) => {
                        reply.push_str(&delta);
                        on_delta(&delta);
                    }
                    Step::Continue => {}
                    Step::Done => {
                        if reply.is_empty() {
                            return Err(ChatError::InvalidResponse);
                        }
                        return Ok(reply);
                    }
                }
            }
        }
        if reply.is_empty() {
            return Err(ChatError::InvalidResponse);
        }
        Ok(reply)
    }

    fn anthropic_body<'a>(&'a self, history: &'a [Turn], system: String) -> AnthropicBody<'a> {
        AnthropicBody {
            model: &self.model,
            max_tokens: MAX_OUTPUT_TOKENS,
            stream: true,
            system,
            messages: history
                .iter()
                .map(|turn| AnthropicMessage {
                    role: turn.role.stored(),
                    content: vec![AnthropicContent {
                        r#type: "text",
                        text: turn.text.as_str(),
                    }],
                })
                .collect(),
        }
    }

    fn openai_body<'a>(&'a self, history: &'a [Turn], instructions: String) -> OpenAiBody<'a> {
        OpenAiBody {
            model: &self.model,
            max_output_tokens: MAX_OUTPUT_TOKENS,
            stream: true,
            instructions,
            input: history
                .iter()
                .map(|turn| {
                    // The Responses API types content by who said it: replaying an
                    // assistant turn as `input_text` is a 400 on the second message.
                    let content_type = match turn.role {
                        ChatRole::User => "input_text",
                        ChatRole::Assistant => "output_text",
                    };
                    OpenAiMessage {
                        role: turn.role.stored(),
                        content: vec![OpenAiContent {
                            r#type: content_type,
                            text: turn.text.as_str(),
                        }],
                    }
                })
                .collect(),
        }
    }

    fn interpret(&self, data: &str) -> Result<Step, ChatError> {
        let Ok(value) = serde_json::from_str::<serde_json::Value>(data) else {
            // Tolerate keep-alive and sentinel data lines that are not JSON objects.
            return Ok(Step::Continue);
        };
        let event_type = value.get("type").and_then(serde_json::Value::as_str);
        match self.provider {
            Provider::Anthropic => match event_type {
                Some("content_block_delta") => {
                    let delta = &value["delta"];
                    if delta.get("type").and_then(serde_json::Value::as_str) == Some("text_delta") {
                        return Ok(delta
                            .get("text")
                            .and_then(serde_json::Value::as_str)
                            .map(|text| Step::Delta(text.to_owned()))
                            .unwrap_or(Step::Continue));
                    }
                    Ok(Step::Continue)
                }
                Some("message_stop") => Ok(Step::Done),
                Some("error") => Err(ChatError::Provider),
                _ => Ok(Step::Continue),
            },
            Provider::OpenAI => match event_type {
                Some("response.output_text.delta") => Ok(value
                    .get("delta")
                    .and_then(serde_json::Value::as_str)
                    .map(|text| Step::Delta(text.to_owned()))
                    .unwrap_or(Step::Continue)),
                Some("response.completed" | "response.incomplete") => Ok(Step::Done),
                Some("response.failed" | "error") => Err(ChatError::Provider),
                _ => Ok(Step::Continue),
            },
        }
    }
}

/// Reassembles server-sent events from body chunks. `feed` returns the `data`
/// payloads of every completed event, in order. Bytes are buffered raw so a
/// multibyte character split across chunks survives.
#[derive(Default)]
struct SseBuffer {
    raw: Vec<u8>,
}

impl SseBuffer {
    fn feed(&mut self, chunk: &[u8]) -> Vec<String> {
        self.raw.extend_from_slice(chunk);
        let mut events = Vec::new();
        while let Some((content_end, total)) = event_boundary(&self.raw) {
            let event: Vec<u8> = self.raw.drain(..total).take(content_end).collect();
            if let Some(data) = data_payload(&event) {
                events.push(data);
            }
        }
        events
    }
}

/// The next complete event as `(content_end, total_len)`: the event content is
/// `raw[..content_end]` and the closing blank line is the last `total_len -
/// content_end` bytes (`\n\n` or `\r\n\r\n`).
fn event_boundary(raw: &[u8]) -> Option<(usize, usize)> {
    // `\n\n` never occurs inside `\r\n\r\n`, so the earlier boundary wins.
    let line_feed = find(raw, b"\n\n").map(|at| (at, at + 2));
    let carriage = find(raw, b"\r\n\r\n").map(|at| (at, at + 4));
    match (line_feed, carriage) {
        (Some((one_end, one_total)), Some((other_end, other_total))) => {
            if one_total <= other_total {
                Some((one_end, one_total))
            } else {
                Some((other_end, other_total))
            }
        }
        (Some(found), None) => Some(found),
        (None, Some(found)) => Some(found),
        (None, None) => None,
    }
}

fn find(haystack: &[u8], needle: &[u8]) -> Option<usize> {
    if needle.len() > haystack.len() {
        return None;
    }
    (0..=haystack.len() - needle.len()).find(|at| &haystack[*at..at + needle.len()] == needle)
}

fn data_payload(event: &[u8]) -> Option<String> {
    let mut data = Vec::new();
    for line in event.split(|byte| *byte == b'\n') {
        let line = if line.ends_with(b"\r") {
            &line[..line.len() - 1]
        } else {
            line
        };
        let Some(rest) = line.strip_prefix(b"data:") else {
            continue;
        };
        let rest = rest.strip_prefix(b" ").unwrap_or(rest);
        if !data.is_empty() {
            data.push(b'\n');
        }
        data.extend_from_slice(rest);
    }
    (!data.is_empty()).then(|| String::from_utf8_lossy(&data).into_owned())
}
