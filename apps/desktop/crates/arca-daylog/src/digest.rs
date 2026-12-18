use std::net::IpAddr;
use std::time::Duration;

use serde::{Deserialize, Serialize};
use serde_json::json;

use arca_core::transport::{HeaderValue, HttpClient, HttpRequest, Method, ReqwestTransport, Url};

use crate::error::DayLogError;

/// The direct Messages endpoint, Swift's `ArcaCloud.anthropicDirectURL`.
pub const DEFAULT_ANTHROPIC_ORIGIN: &str = "https://api.anthropic.com";
pub const ANTHROPIC_MESSAGES_PATH: &str = "/v1/messages";
pub const ANTHROPIC_VERSION: &str = "2023-06-01";

/// Swift reads `chatModel` with this default; the digest uses the same model.
pub const DEFAULT_DIGEST_MODEL: &str = "claude-sonnet-5";

/// Swift's `timeoutInterval: 90` on the digest request.
const DIGEST_TIMEOUT: Duration = Duration::from_secs(90);
/// A 2400-token digest with its schema stays far below 2 MiB.
const RESPONSE_BODY_LIMIT: usize = 2 * 1024 * 1024;
/// The Swift prompt embeds at most this many characters of the timeline.
const TIMELINE_PROMPT_CHARS: usize = 12_000;

/// The forced-tool payload Swift's `DayDigest` carries back from the model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct DayDigest {
    pub title_suffix: String,
    pub summary_markdown: String,
    pub unfinished: Vec<String>,
    pub progress: Vec<String>,
}

impl DayDigest {
    /// Swift's `fullMarkdown`: the summary, then progress notes, then the
    /// unfinished/check-needed list, skipping empty sections.
    pub fn full_markdown(&self) -> String {
        let mut sections = vec![self.summary_markdown.trim().to_owned()];
        if !self.progress.is_empty() {
            let items = self
                .progress
                .iter()
                .map(|item| format!("- {item}"))
                .collect::<Vec<String>>()
                .join("\n");
            sections.push(format!("## 진행 메모\n{items}"));
        }
        if !self.unfinished.is_empty() {
            let items = self
                .unfinished
                .iter()
                .map(|item| format!("- {item}"))
                .collect::<Vec<String>>()
                .join("\n");
            sections.push(format!("## 미완료/확인 필요\n{items}"));
        }
        sections
            .into_iter()
            .filter(|section| !section.is_empty())
            .collect::<Vec<String>>()
            .join("\n\n")
    }
}

/// The Korean digest instruction embedded in every request, byte-identical to
/// the Swift prompt.
pub const DIGEST_PROMPT: &str = "너는 ARCA. 아래 타임라인과 화면 스냅샷으로 사용자의 오늘 하루를 정리해라. 섹션: ## 오늘 한 일 (간결한 불릿, 구체적으로), ## 어디까지 했는지 (진행 중이던 작업의 마지막 상태), ## 놓쳤을 수 있는 것 (화면에서 보인 미완료/미답변/에러 등). 사실만, 추측은 '~로 보임'으로 표시.";

fn truncate_chars(text: &str, max_chars: usize) -> &str {
    match text.char_indices().nth(max_chars) {
        Some((boundary, _)) => &text[..boundary],
        None => text,
    }
}

fn request_body(model: &str, timeline_markdown: &str) -> serde_json::Value {
    let prompt = format!(
        "{DIGEST_PROMPT}\n\n{}",
        truncate_chars(timeline_markdown, TIMELINE_PROMPT_CHARS)
    );
    json!({
        "model": model,
        "max_tokens": 2400,
        "tools": [{
            "name": "write_day_digest",
            "description": "Write a factual Korean digest of the user's day.",
            "input_schema": {
                "type": "object",
                "properties": {
                    "titleSuffix": {
                        "type": "string",
                        "description": "A short Korean title suffix, 2-8 words",
                    },
                    "summaryMarkdown": {
                        "type": "string",
                        "description": "Korean markdown with the requested three sections",
                    },
                    "unfinished": {"type": "array", "items": {"type": "string"}},
                    "progress": {"type": "array", "items": {"type": "string"}},
                },
                "required": ["titleSuffix", "summaryMarkdown", "unfinished", "progress"],
            },
        }],
        "tool_choice": {"type": "tool", "name": "write_day_digest"},
        "messages": [{
            "role": "user",
            "content": [{"type": "text", "text": prompt}],
        }],
    })
}

/// Parses a Messages response containing the forced `write_day_digest` tool
/// call, porting `DayDigestGenerator.parseDigest`. Anything else in the body
/// counts as an unparseable response.
pub(crate) fn parse_digest(body: &[u8]) -> Result<DayDigest, DayLogError> {
    let value: serde_json::Value =
        serde_json::from_slice(body).map_err(|_| DayLogError::InvalidResponse)?;
    let content = value
        .get("content")
        .and_then(|content| content.as_array())
        .ok_or(DayLogError::InvalidResponse)?;
    let tool_use = content
        .iter()
        .find(|block| block.get("type").and_then(|kind| kind.as_str()) == Some("tool_use"))
        .ok_or(DayLogError::InvalidResponse)?;
    let input = tool_use.get("input").ok_or(DayLogError::InvalidResponse)?;
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Wire {
        title_suffix: String,
        summary_markdown: String,
        unfinished: Vec<String>,
        progress: Vec<String>,
    }
    let wire: Wire =
        serde_json::from_value(input.clone()).map_err(|_| DayLogError::InvalidResponse)?;
    Ok(DayDigest {
        title_suffix: wire.title_suffix,
        summary_markdown: wire.summary_markdown,
        unfinished: wire.unfinished,
        progress: wire.progress,
    })
}

/// Calls the Anthropic Messages API with the day's timeline markdown and
/// returns the forced-tool digest, porting `DayDigestGenerator` from
/// `apps/arca/Packages/ArcaVoiceKit/Sources/Intelligence/DayDigestGenerator.swift`.
/// The API key rides on each request and is never stored here.
#[derive(Clone)]
pub struct DayDigestGenerator {
    http: HttpClient,
    endpoint: Url,
}

impl std::fmt::Debug for DayDigestGenerator {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DayDigestGenerator")
            .field("endpoint", &self.endpoint)
            .finish_non_exhaustive()
    }
}

impl DayDigestGenerator {
    pub fn new(origin: &str) -> Result<Self, DayLogError> {
        let transport = ReqwestTransport::with_timeout(DIGEST_TIMEOUT)?;
        Self::with_transport(origin, transport)
    }

    pub fn with_transport(
        origin: &str,
        transport: impl arca_core::transport::HttpTransport + 'static,
    ) -> Result<Self, DayLogError> {
        let mut endpoint = Url::parse(origin.trim()).map_err(|_| DayLogError::InvalidOrigin)?;
        if !valid_origin(&endpoint) {
            return Err(DayLogError::InvalidOrigin);
        }
        endpoint.set_path(ANTHROPIC_MESSAGES_PATH);
        let http = HttpClient::new(
            transport,
            arca_core::transport::MethodPolicy::read_only().allow(Method::POST, endpoint.clone()),
        );
        Ok(Self { http, endpoint })
    }

    /// One digest call. Timeline markdown larger than
    /// [`TIMELINE_PROMPT_CHARS`] characters is truncated, like the Swift prompt.
    pub async fn generate(
        &self,
        api_key: &str,
        model: &str,
        timeline_markdown: &str,
    ) -> Result<DayDigest, DayLogError> {
        let mut request = HttpRequest::new(Method::POST, self.endpoint.clone());
        request
            .headers
            .insert("content-type", HeaderValue::from_static("application/json"));
        request.headers.insert(
            "anthropic-version",
            HeaderValue::from_static(ANTHROPIC_VERSION),
        );
        let mut key = HeaderValue::from_str(api_key).map_err(|_| DayLogError::InvalidApiKey)?;
        key.set_sensitive(true);
        request.headers.insert("x-api-key", key);
        request.body = serde_json::to_vec(&request_body(model, timeline_markdown))?;
        request.response_body_limit = RESPONSE_BODY_LIMIT;
        let response = self.http.send(request).await?;
        if response.status.is_success() {
            return parse_digest(&response.body);
        }
        let status = response.status.as_u16();
        let message: String = String::from_utf8_lossy(&response.body)
            .chars()
            .take(300)
            .collect();
        Err(DayLogError::Api { status, message })
    }
}

/// HTTPS, or loopback HTTP for local mock servers, with no credentials in the
/// URL and no path, query, or fragment — the same origin rules as the other
/// desktop service clients.
fn valid_origin(url: &Url) -> bool {
    let loopback = url.host_str() == Some("localhost")
        || url
            .host_str()
            .and_then(|host| host.parse::<IpAddr>().ok())
            .is_some_and(|ip| ip.is_loopback());
    url.host_str().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && (url.scheme() == "https" || (url.scheme() == "http" && loopback))
        && (url.path() == "/" || url.path().is_empty())
        && url.query().is_none()
        && url.fragment().is_none()
}
