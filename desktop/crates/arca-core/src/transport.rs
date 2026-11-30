use std::sync::Arc;

use async_trait::async_trait;
pub use http::{HeaderMap, HeaderName, HeaderValue, Method, StatusCode};
use serde::{Deserialize, Serialize};
use thiserror::Error;
pub use url::Url;

/// Maximum response size for general requests; smaller APIs should set a lower limit.
pub const DEFAULT_RESPONSE_BODY_LIMIT: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Error)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum HttpError {
    #[error("The {method} method is not allowed at this endpoint.")]
    MethodNotAllowed { method: String },
    #[error("Could not initialize the HTTP client.")]
    ClientInitialization,
    #[error("The HTTP request failed.")]
    RequestFailed,
    #[error("The HTTP request timed out.")]
    Timeout,
    #[error("The HTTP response exceeded the allowed body size.")]
    ResponseTooLarge,
}

pub struct HttpRequest {
    pub method: Method,
    pub url: Url,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
    pub response_body_limit: usize,
}

/// Header values and body bytes stay out of debug output: headers can carry
/// credentials and bodies can carry recordings.
impl std::fmt::Debug for HttpRequest {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("HttpRequest")
            .field("method", &self.method)
            .field("url", &self.url)
            .field("header_count", &self.headers.len())
            .field("body_len", &self.body.len())
            .field("response_body_limit", &self.response_body_limit)
            .finish()
    }
}

impl HttpRequest {
    pub fn new(method: Method, url: Url) -> Self {
        Self {
            method,
            url,
            headers: HeaderMap::new(),
            body: Vec::new(),
            response_body_limit: DEFAULT_RESPONSE_BODY_LIMIT,
        }
    }
}

pub struct HttpResponse {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

/// Allows GET and HEAD by default. Every exception matches a method and a full URL.
#[derive(Debug, Clone, Default)]
pub struct MethodPolicy {
    exceptions: Vec<(Method, Url)>,
}

impl MethodPolicy {
    pub fn read_only() -> Self {
        Self::default()
    }

    pub fn allow(mut self, method: Method, endpoint: Url) -> Self {
        self.exceptions.push((method, endpoint));
        self
    }

    pub fn check(&self, request: &HttpRequest) -> Result<(), HttpError> {
        if matches!(request.method, Method::GET | Method::HEAD)
            || self
                .exceptions
                .iter()
                .any(|(method, endpoint)| method == request.method && endpoint == &request.url)
        {
            Ok(())
        } else {
            Err(HttpError::MethodNotAllowed {
                method: request.method.to_string(),
            })
        }
    }
}

/// Implementations send exactly the requested method and URL without following redirects.
/// Use `HttpClient` to apply the endpoint policy before dispatch.
#[async_trait]
pub trait HttpTransport: Send + Sync {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError>;
}

#[derive(Clone)]
pub struct HttpClient {
    policy: MethodPolicy,
    transport: Arc<dyn HttpTransport>,
}

impl HttpClient {
    pub fn new(transport: impl HttpTransport + 'static, policy: MethodPolicy) -> Self {
        Self {
            policy,
            transport: Arc::new(transport),
        }
    }

    pub async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        self.policy.check(&request)?;
        let limit = request.response_body_limit;
        let response = self.transport.send(request).await?;
        if response.body.len() > limit {
            return Err(HttpError::ResponseTooLarge);
        }
        Ok(response)
    }
}

pub struct ReqwestTransport {
    client: reqwest::Client,
}

impl ReqwestTransport {
    pub fn new() -> Result<Self, HttpError> {
        Self::with_timeout(std::time::Duration::from_secs(15))
    }

    pub fn with_timeout(timeout: std::time::Duration) -> Result<Self, HttpError> {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(timeout)
            .build()
            .map_err(|_| HttpError::ClientInitialization)?;
        Ok(Self { client })
    }
}

fn transport_failure(error: reqwest::Error) -> HttpError {
    if error.is_timeout() {
        HttpError::Timeout
    } else {
        HttpError::RequestFailed
    }
}

#[async_trait]
impl HttpTransport for ReqwestTransport {
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        let mut outgoing = self
            .client
            .request(request.method, request.url)
            .headers(request.headers);
        if !request.body.is_empty() {
            outgoing = outgoing.body(request.body);
        }
        let mut response = outgoing.send().await.map_err(transport_failure)?;
        let status = response.status();
        let headers = response.headers().clone();
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(transport_failure)? {
            if chunk.len() > request.response_body_limit - body.len() {
                return Err(HttpError::ResponseTooLarge);
            }
            body.extend_from_slice(&chunk);
        }
        Ok(HttpResponse {
            status,
            headers,
            body,
        })
    }
}

pub struct InProcessTransport<F> {
    handler: F,
}

impl<F> InProcessTransport<F>
where
    F: Fn(HttpRequest) -> Result<HttpResponse, HttpError> + Send + Sync,
{
    pub fn new(handler: F) -> Self {
        Self { handler }
    }
}

#[async_trait]
impl<F> HttpTransport for InProcessTransport<F>
where
    F: Fn(HttpRequest) -> Result<HttpResponse, HttpError> + Send + Sync,
{
    async fn send(&self, request: HttpRequest) -> Result<HttpResponse, HttpError> {
        (self.handler)(request)
    }
}
