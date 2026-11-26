use std::net::IpAddr;
use std::time::{Duration, SystemTime};

use arca_core::arca::DeviceCredential;
use arca_core::transport::{
    HeaderValue, HttpClient, HttpError, HttpRequest, HttpTransport, Method, StatusCode, Url,
};
use serde::Deserialize;

use super::{error::TranscribeError, multipart};

/// Upload responses are small JSON; keep the transport's general limit far
/// above any real transcript.
const RESPONSE_BODY_LIMIT: usize = 2 * 1024 * 1024;

pub const TRANSCRIBE_PATH: &str = "/api/arca/transcribe";

/// Per-request timeout for one clip upload. A 120 second WAV chunk is about
/// 3.8 MB, roughly 31 s on a 1 Mbps link, and the provider typically needs
/// another 10-30 s to transcribe it; the Swift client allows the same 120 s
/// per chunk. Covers a slow link without hanging the queue.
pub const UPLOAD_TIMEOUT: Duration = Duration::from_secs(120);

/// Attaches the caller's cloud credential to an upload request. Implemented
/// for `DeviceCredential`, whose token never crosses this boundary.
pub trait RequestAuthorizer: Send + Sync {
    fn authorize(&self, request: HttpRequest) -> HttpRequest;
}

impl RequestAuthorizer for DeviceCredential {
    fn authorize(&self, request: HttpRequest) -> HttpRequest {
        DeviceCredential::authorize(self, request)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Engine {
    /// ElevenLabs Scribe v2 through ARCA Cloud (`engine=scribe`), the
    /// app's default cloud engine, as in the Swift client.
    #[default]
    Scribe,
    /// OpenAI whisper-1, the route's fallback model.
    Whisper,
}

impl Engine {
    fn model(self) -> &'static str {
        match self {
            Self::Scribe => "scribe_v2",
            Self::Whisper => "whisper-1",
        }
    }
}

/// Form fields alongside the audio, matching the Swift client's
/// `formFields`: the fields the route reads (`engine`, `keyterms`,
/// `language`, `prompt`) plus the decoding hints it forwards upstream.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct TranscribeOptions {
    pub engine: Engine,
    /// Whisper language hint; `auto` lets the provider detect it. Scribe
    /// auto-detects and ignores this.
    pub language: Option<String>,
    pub prompt: Option<String>,
    pub keyterms: Vec<String>,
}

impl TranscribeOptions {
    fn multipart_fields(&self, audio_seconds: f64) -> Vec<(&'static str, String)> {
        let seconds = format!("{audio_seconds:.1}");
        match self.engine {
            Engine::Scribe => {
                let mut fields = vec![
                    ("model", self.engine.model().to_owned()),
                    ("engine", "scribe".to_owned()),
                    ("audioSeconds", seconds),
                ];
                fields.extend(self.keyterms.iter().map(|term| ("keyterms", term.clone())));
                fields
            }
            Engine::Whisper => {
                let language = self
                    .language
                    .clone()
                    .filter(|hint| !hint.trim().is_empty())
                    .unwrap_or_else(|| "auto".to_owned());
                let mut fields = vec![
                    ("model", self.engine.model().to_owned()),
                    ("response_format", "verbose_json".to_owned()),
                    ("temperature", "0".to_owned()),
                    ("language", language),
                    ("audioSeconds", seconds),
                ];
                if let Some(prompt) = self.prompt.as_ref().filter(|text| !text.trim().is_empty()) {
                    fields.push(("prompt", prompt.clone()));
                }
                fields
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct TranscriptSegment {
    pub text: String,
    pub start: f64,
    pub end: f64,
    /// Speaker label exactly as the server returns it (`speaker` for the
    /// Scribe engine, absent for whisper).
    pub speaker: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TranscriptResult {
    pub text: String,
    pub language: Option<String>,
    pub segments: Vec<TranscriptSegment>,
}

/// POSTs prepared WAV clips to the one allowed URL. It stores only the
/// endpoint and the transport; credentials ride per request through
/// [`RequestAuthorizer`], so no token is ever held or logged here.
#[derive(Clone)]
pub struct TranscribeClient {
    http: HttpClient,
    endpoint: Url,
}

/// Debug output shows the endpoint only; credentials are per request.
impl std::fmt::Debug for TranscribeClient {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TranscribeClient")
            .field("endpoint", &self.endpoint)
            .finish_non_exhaustive()
    }
}

impl TranscribeClient {
    /// The production client: an upload transport with the per-clip
    /// [`UPLOAD_TIMEOUT`].
    pub fn new(origin: &str) -> Result<Self, TranscribeError> {
        let transport = arca_core::transport::ReqwestTransport::with_timeout(UPLOAD_TIMEOUT)
            .map_err(TranscribeError::Http)?;
        Self::with_transport(origin, transport)
    }

    pub fn with_transport(
        origin: &str,
        transport: impl HttpTransport + 'static,
    ) -> Result<Self, TranscribeError> {
        let endpoint = endpoint_url(origin)?;
        let http = HttpClient::new(
            transport,
            arca_core::transport::MethodPolicy::read_only().allow(Method::POST, endpoint.clone()),
        );
        Ok(Self { http, endpoint })
    }

    /// Uploads one prepared clip and decodes the route's response. The
    /// consent gate lives in the policy layer; callers must have cleared
    /// `TranscriptionPolicy::require_consent` before using this.
    pub async fn transcribe(
        &self,
        authorizer: &dyn RequestAuthorizer,
        options: &TranscribeOptions,
        filename: &str,
        wav: &[u8],
        audio_seconds: f64,
    ) -> Result<TranscriptResult, TranscribeError> {
        let form = multipart::build(&options.multipart_fields(audio_seconds), filename, wav);
        let mut request = HttpRequest::new(Method::POST, self.endpoint.clone());
        let content_type = HeaderValue::from_str(&form.content_type)
            .map_err(|_| TranscribeError::InvalidResponse)?;
        request.headers.insert("content-type", content_type);
        request.body = form.bytes;
        request.response_body_limit = RESPONSE_BODY_LIMIT;
        let request = authorizer.authorize(request);
        let response = self.http.send(request).await.map_err(map_transport_error)?;
        match response.status {
            StatusCode::OK => decode(&response.body),
            StatusCode::UNAUTHORIZED => Err(TranscribeError::Unauthorized),
            StatusCode::TOO_MANY_REQUESTS => Err(TranscribeError::RateLimited {
                retry_after: super::error::retry_after(&response.headers, SystemTime::now()),
            }),
            StatusCode::PAYLOAD_TOO_LARGE => Err(TranscribeError::TooLarge),
            status => Err(TranscribeError::Server {
                status: status.as_u16(),
            }),
        }
    }
}

/// A timed-out upload is transient: the chunk stays pending and a later
/// run retries it.
fn map_transport_error(error: HttpError) -> TranscribeError {
    match error {
        HttpError::Timeout => TranscribeError::TimedOut,
        error => TranscribeError::Http(error),
    }
}

/// Same origin rules as the sign-in client: HTTPS, or loopback HTTP for
/// local mock servers.
fn endpoint_url(origin: &str) -> Result<Url, TranscribeError> {
    let url = Url::parse(origin.trim()).map_err(|_| TranscribeError::InvalidOrigin)?;
    let loopback = url.host_str() == Some("localhost")
        || url
            .host_str()
            .and_then(|host| host.parse::<IpAddr>().ok())
            .is_some_and(|ip| ip.is_loopback());
    if url.host_str().is_none()
        || !(url.scheme() == "https" || (url.scheme() == "http" && loopback))
        || !url.username().is_empty()
        || url.password().is_some()
        || !(url.path() == "/" || url.path().is_empty())
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(TranscribeError::InvalidOrigin);
    }
    let mut endpoint = url;
    endpoint.set_path(TRANSCRIBE_PATH);
    Ok(endpoint)
}

#[derive(Deserialize)]
struct WireResponse {
    text: String,
    #[serde(default)]
    language: Option<String>,
    #[serde(default)]
    segments: Vec<WireSegment>,
}

#[derive(Deserialize)]
struct WireSegment {
    text: String,
    #[serde(default)]
    start: f64,
    end: Option<f64>,
    speaker: Option<String>,
}

fn decode(body: &[u8]) -> Result<TranscriptResult, TranscribeError> {
    let wire: WireResponse =
        serde_json::from_slice(body).map_err(|_| TranscribeError::InvalidResponse)?;
    let segments = wire
        .segments
        .into_iter()
        .map(|segment| {
            let start = segment.start;
            TranscriptSegment {
                text: segment.text,
                start,
                end: segment.end.unwrap_or(start),
                speaker: segment.speaker,
            }
        })
        .collect();
    Ok(TranscriptResult {
        text: wire.text,
        language: wire.language,
        segments,
    })
}
