use serde::de::DeserializeOwned;
use url::Url;

use arca_core::{
    arca::{ARCA_ORIGIN_ENV, DEFAULT_ARCA_ORIGIN},
    transport::{
        HeaderValue, HttpClient, HttpError, HttpRequest, HttpTransport, Method, MethodPolicy,
        ReqwestTransport, StatusCode,
    },
};

use crate::{
    error::VitalsError,
    types::{VitalsToday, VitalsWeek},
};

/// Vitals responses are small day files; a larger body means a wrong or
/// hostile endpoint rather than real data.
const VITALS_BODY_LIMIT: usize = 1024 * 1024;
const USER_AGENT: &str = "Arca Desktop";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum VitalsEndpoint {
    Today,
    Week,
}

impl VitalsEndpoint {
    fn path(self) -> &'static str {
        match self {
            Self::Today => "/api/arca/vitals/today",
            Self::Week => "/api/arca/vitals/week",
        }
    }
}

/// Reads the vitals the iPhone relayed to the Arca cloud. One client per
/// local profile; requests carry that profile's device token as a bearer
/// credential and stay read-only.
#[derive(Clone)]
pub struct VitalsClient {
    origin: Url,
    http: HttpClient,
    authorization: HeaderValue,
}

/// The bearer credential stays out of debug output.
impl std::fmt::Debug for VitalsClient {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("VitalsClient")
            .field("origin", &self.origin)
            .finish_non_exhaustive()
    }
}

impl VitalsClient {
    pub fn new(origin: &str, token: &str) -> Result<Self, VitalsError> {
        let transport = ReqwestTransport::new().map_err(|_| VitalsError::Initialization)?;
        Self::with_transport(origin, token, transport)
    }

    /// Same origin resolution as `arca-core`: `ARCA_DESKTOP_CLOUD_ORIGIN`
    /// when set, otherwise the production Arca origin.
    pub fn from_env(token: &str) -> Result<Self, VitalsError> {
        let origin = match std::env::var(ARCA_ORIGIN_ENV) {
            Ok(origin) => origin,
            Err(std::env::VarError::NotPresent) => DEFAULT_ARCA_ORIGIN.to_owned(),
            Err(std::env::VarError::NotUnicode(_)) => return Err(VitalsError::InvalidOrigin),
        };
        Self::new(&origin, token)
    }

    pub fn with_transport(
        origin: &str,
        token: &str,
        transport: impl HttpTransport + 'static,
    ) -> Result<Self, VitalsError> {
        let origin = parse_origin(origin)?;
        let authorization = authorization_header(token)?;
        Ok(Self {
            origin,
            http: HttpClient::new(transport, MethodPolicy::read_only()),
            authorization,
        })
    }

    /// Today's vitals, or [`VitalsError::HealthUnavailable`] when the relay
    /// has nothing measured for this account yet.
    pub async fn today(&self) -> Result<VitalsToday, VitalsError> {
        let payload: VitalsToday = self.fetch(VitalsEndpoint::Today).await?;
        if payload.is_empty() {
            return Err(VitalsError::HealthUnavailable);
        }
        Ok(payload)
    }

    /// This week's ledger, coach advice and per-day scores, or
    /// [`VitalsError::HealthUnavailable`] when the week is empty.
    pub async fn week(&self) -> Result<VitalsWeek, VitalsError> {
        let payload: VitalsWeek = self.fetch(VitalsEndpoint::Week).await?;
        if payload.is_empty() {
            return Err(VitalsError::HealthUnavailable);
        }
        Ok(payload)
    }

    async fn fetch<T: DeserializeOwned>(&self, endpoint: VitalsEndpoint) -> Result<T, VitalsError> {
        let mut request = HttpRequest::new(Method::GET, endpoint_url(&self.origin, endpoint));
        request
            .headers
            .insert("authorization", self.authorization.clone());
        request
            .headers
            .insert("accept", HeaderValue::from_static("application/json"));
        request
            .headers
            .insert("user-agent", HeaderValue::from_static(USER_AGENT));
        request
            .headers
            .insert("cache-control", HeaderValue::from_static("no-cache"));
        request.response_body_limit = VITALS_BODY_LIMIT;
        let response = self.http.send(request).await.map_err(transport_failure)?;
        match response.status {
            StatusCode::OK => {
                serde_json::from_slice(&response.body).map_err(|_| VitalsError::InvalidResponse)
            }
            StatusCode::NOT_FOUND => Err(VitalsError::HealthUnavailable),
            StatusCode::UNAUTHORIZED => Err(VitalsError::Unauthorized),
            StatusCode::TOO_MANY_REQUESTS => Err(VitalsError::RateLimited {
                retry_after_seconds: retry_after_seconds(&response),
            }),
            status => Err(VitalsError::Http {
                status: status.as_u16(),
            }),
        }
    }
}

fn transport_failure(error: HttpError) -> VitalsError {
    match error {
        HttpError::Timeout => VitalsError::Timeout,
        HttpError::RequestFailed => VitalsError::Network,
        HttpError::ResponseTooLarge => VitalsError::ResponseTooLarge,
        // Both are unreachable after construction: the client builds once and
        // only ever issues policy-permitted GETs.
        HttpError::ClientInitialization | HttpError::MethodNotAllowed { .. } => {
            VitalsError::Initialization
        }
    }
}

/// Reads the seconds form of `Retry-After`; the HTTP-date form stays `None`.
fn retry_after_seconds(response: &arca_core::transport::HttpResponse) -> Option<u32> {
    response
        .headers
        .get("retry-after")?
        .to_str()
        .ok()?
        .trim()
        .parse()
        .ok()
}

fn authorization_header(token: &str) -> Result<HeaderValue, VitalsError> {
    let token = token.trim();
    if token.is_empty() {
        return Err(VitalsError::InvalidCredential);
    }
    let mut value = HeaderValue::from_str(&format!("Bearer {token}"))
        .map_err(|_| VitalsError::InvalidCredential)?;
    value.set_sensitive(true);
    Ok(value)
}

fn endpoint_url(origin: &Url, endpoint: VitalsEndpoint) -> Url {
    let mut url = origin.clone();
    url.set_path(endpoint.path());
    url
}

/// Same rules as `arca-core`'s cloud origin: HTTPS, or HTTP on loopback for
/// tests, with no credentials, query, or fragment. The vitals API must never
/// hand the device token to a non-Arca origin.
fn parse_origin(input: &str) -> Result<Url, VitalsError> {
    let url = Url::parse(input.trim()).map_err(|_| VitalsError::InvalidOrigin)?;
    let loopback = match url.host() {
        Some(url::Host::Domain("localhost")) => true,
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        _ => false,
    };
    if url.host().is_none()
        || !(url.scheme() == "https" || (url.scheme() == "http" && loopback))
        || !url.username().is_empty()
        || url.password().is_some()
        || url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return Err(VitalsError::InvalidOrigin);
    }
    Ok(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_https_and_loopback_http_origins() {
        assert!(parse_origin("https://arca-the-zone-bio.vercel.app").is_ok());
        assert!(parse_origin(" http://127.0.0.1:8080/ ").is_ok());
        assert!(parse_origin("http://localhost").is_ok());
        assert!(parse_origin("http://[::1]:9000").is_ok());
    }

    #[test]
    fn rejects_non_https_and_non_loopback_origins() {
        for origin in [
            "http://arca-the-zone-bio.vercel.app",
            "ftp://arca.test",
            "https://arca.test/api",
            "https://arca.test?relay=1",
            "https://user:secret@arca.test",
            "https://arca.test/#fragment",
            "not a url",
        ] {
            assert_eq!(
                parse_origin(origin),
                Err(VitalsError::InvalidOrigin),
                "{origin}"
            );
        }
    }

    #[test]
    fn an_empty_token_is_rejected_before_any_request() {
        assert_eq!(
            authorization_header("   "),
            Err(VitalsError::InvalidCredential)
        );
        let header = authorization_header("d1.unit-test.synthetic-signature").unwrap();
        assert!(header.is_sensitive());
        assert_eq!(
            header,
            HeaderValue::from_static("Bearer d1.unit-test.synthetic-signature")
        );
    }

    #[test]
    fn endpoints_keep_the_documented_paths() {
        let origin = parse_origin("https://arca-the-zone-bio.vercel.app").unwrap();
        assert_eq!(
            endpoint_url(&origin, VitalsEndpoint::Today).as_str(),
            "https://arca-the-zone-bio.vercel.app/api/arca/vitals/today"
        );
        assert_eq!(
            endpoint_url(&origin, VitalsEndpoint::Week).as_str(),
            "https://arca-the-zone-bio.vercel.app/api/arca/vitals/week"
        );
    }
}
