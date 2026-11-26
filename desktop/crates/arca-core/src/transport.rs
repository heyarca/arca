use std::sync::Arc;

use async_trait::async_trait;
pub use http::{HeaderMap, HeaderValue, Method, StatusCode};
use serde::{Deserialize, Serialize};
use thiserror::Error;
pub use url::Url;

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
}

pub struct HttpRequest {
    pub method: Method,
    pub url: Url,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl HttpRequest {
    pub fn new(method: Method, url: Url) -> Self {
        Self {
            method,
            url,
            headers: HeaderMap::new(),
            body: Vec::new(),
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
        self.transport.send(request).await
    }
}

pub struct ReqwestTransport {
    client: reqwest::Client,
}

impl ReqwestTransport {
    pub fn new() -> Result<Self, HttpError> {
        let client = reqwest::Client::builder()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .timeout(std::time::Duration::from_secs(15))
            .build()
            .map_err(|_| HttpError::ClientInitialization)?;
        Ok(Self { client })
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
        let response = outgoing
            .send()
            .await
            .map_err(|_| HttpError::RequestFailed)?;
        let status = response.status();
        let headers = response.headers().clone();
        let body = response
            .bytes()
            .await
            .map_err(|_| HttpError::RequestFailed)?
            .to_vec();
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
