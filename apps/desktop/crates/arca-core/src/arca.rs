use async_trait::async_trait;
use serde::{Deserialize, Serialize};
use thiserror::Error;
use url::Url;

use crate::{
    secrets::SecretStoreError,
    transport::{
        HeaderValue, HttpClient, HttpError, HttpRequest, HttpTransport, Method, StatusCode,
    },
};

pub const DEFAULT_ARCA_ORIGIN: &str = "https://arca-the-zone-bio.vercel.app";
pub const ARCA_ORIGIN_ENV: &str = "ARCA_DESKTOP_CLOUD_ORIGIN";
const AUTH_RESPONSE_BODY_LIMIT: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum ArcaEndpoint {
    MintDevice,
    Me,
}

impl ArcaEndpoint {
    fn path(self) -> &'static str {
        match self {
            Self::MintDevice => "/api/arca/device",
            Self::Me => "/api/arca/me",
        }
    }
}

impl std::fmt::Display for ArcaEndpoint {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str(self.path())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Error)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ArcaError {
    #[error("The Arca Cloud origin must be HTTPS or a local loopback HTTP origin.")]
    InvalidOrigin,
    #[error("Browser sign-in requires the canonical Arca Cloud origin or localhost.")]
    UnsupportedBrowserOrigin,
    #[error(
        "This device is linked to a different Arca account. Use a separate local profile for that account."
    )]
    AccountChanged,
    #[error("Cannot sign out while Arca is saving the linked credential.")]
    SignOutWhileSaving,
    #[error("{error}")]
    Http {
        #[from]
        error: HttpError,
    },
    #[error("Arca returned HTTP {status} from {endpoint}.")]
    Server { endpoint: ArcaEndpoint, status: u16 },
    #[error("Arca returned an invalid response from {endpoint}.")]
    InvalidResponse { endpoint: ArcaEndpoint },
    #[error("The stored device credential is invalid.")]
    InvalidCredential,
    #[error("{error}")]
    SecretStore {
        #[from]
        error: SecretStoreError,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct AccountIdentity {
    pub user_id: String,
    pub organization_id: String,
    pub email: String,
    /// The profile display name, seeded from Google at sign-in.
    pub name: Option<String>,
    pub plan: Option<String>,
    pub stats: Option<AccountStats>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct AccountStats {
    pub session_count: u32,
    pub audio_hours: f64,
}

/// This credential and the browser URL that contains it must stay out of WebView IPC.
/// The native shell opens the URL directly.
#[derive(Clone)]
pub struct DeviceCredential {
    token: String,
    proof: HeaderValue,
}

const DEVICE_CREDENTIAL_HEADER: &str = "x-arca-device";

impl DeviceCredential {
    pub fn parse(token: String) -> Result<Self, ArcaError> {
        let mut parts = token.split('.');
        match (parts.next(), parts.next(), parts.next(), parts.next()) {
            (Some("d1"), Some(id), Some(signature), None)
                if [id, signature].into_iter().all(|part| {
                    !part.is_empty()
                        && part
                            .bytes()
                            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
                }) => {}
            _ => return Err(ArcaError::InvalidCredential),
        }
        let mut proof = HeaderValue::from_str(&token).map_err(|_| ArcaError::InvalidCredential)?;
        proof.set_sensitive(true);
        Ok(Self { token, proof })
    }

    /// Attaches the device credential to a request as the proof header without
    /// exposing the token.
    pub fn authorize(&self, request: HttpRequest) -> HttpRequest {
        let mut request = request;
        request
            .headers
            .insert(DEVICE_CREDENTIAL_HEADER, self.proof.clone());
        request
    }

    pub(crate) fn token(&self) -> &str {
        &self.token
    }

    fn device_id(&self) -> &str {
        self.token
            .split('.')
            .nth(1)
            .expect("Validated device token")
    }
}

impl std::fmt::Debug for DeviceCredential {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("DeviceCredential([redacted])")
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum DeviceStatus {
    Unlinked,
    Linked { identity: AccountIdentity },
}

/// Native-only browser handoff. Do not include the exposed URL in logs or IPC.
pub struct BrowserSignInUrl(Url);

impl BrowserSignInUrl {
    pub fn new(url: Url) -> Self {
        Self(url)
    }

    pub fn as_url(&self) -> &Url {
        &self.0
    }
}

impl std::fmt::Debug for BrowserSignInUrl {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("BrowserSignInUrl([redacted])")
    }
}

#[async_trait]
pub trait ArcaServerClient: Send + Sync {
    /// Stable origin used to keep stored device credentials separate across deployments.
    fn credential_scope(&self) -> &str;
    async fn mint_device(&self) -> Result<DeviceCredential, ArcaError>;
    fn check_browser_origin(&self) -> Result<(), ArcaError>;
    fn browser_sign_in_url(
        &self,
        credential: &DeviceCredential,
    ) -> Result<BrowserSignInUrl, ArcaError>;
    async fn device_status(&self, credential: &DeviceCredential)
    -> Result<DeviceStatus, ArcaError>;
}

pub struct ArcaClient {
    origin: Url,
    http: HttpClient,
}

impl ArcaClient {
    pub fn from_env() -> Result<Self, ArcaError> {
        let origin = match std::env::var(ARCA_ORIGIN_ENV) {
            Ok(origin) => origin,
            Err(std::env::VarError::NotPresent) => DEFAULT_ARCA_ORIGIN.to_owned(),
            Err(std::env::VarError::NotUnicode(_)) => return Err(ArcaError::InvalidOrigin),
        };
        Self::new(&origin)
    }

    pub fn new(origin: &str) -> Result<Self, ArcaError> {
        Self::with_transport(origin, crate::transport::ReqwestTransport::new()?)
    }

    pub fn with_transport(
        origin: &str,
        transport: impl HttpTransport + 'static,
    ) -> Result<Self, ArcaError> {
        let origin = parse_origin(origin)?;
        let policy = crate::transport::MethodPolicy::read_only().allow(
            crate::transport::Method::POST,
            endpoint_url(&origin, ArcaEndpoint::MintDevice),
        );
        Ok(Self {
            origin,
            http: HttpClient::new(transport, policy),
        })
    }
}

impl ArcaClient {
    async fn read_json<T: serde::de::DeserializeOwned>(
        &self,
        endpoint: ArcaEndpoint,
        mut request: HttpRequest,
    ) -> Result<T, ArcaError> {
        request.response_body_limit = AUTH_RESPONSE_BODY_LIMIT;
        let response = self.http.send(request).await?;
        if response.status != StatusCode::OK {
            return Err(ArcaError::Server {
                endpoint,
                status: response.status.as_u16(),
            });
        }
        serde_json::from_slice(&response.body).map_err(|_| ArcaError::InvalidResponse { endpoint })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MintedDevice {
    device_id: String,
    token: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MeResponse {
    linked: bool,
    device_id: String,
    user_id: Option<String>,
    organization_id: Option<String>,
    email: Option<String>,
    name: Option<String>,
    plan: Option<String>,
    stats: Option<AccountStats>,
}

#[async_trait]
impl ArcaServerClient for ArcaClient {
    fn credential_scope(&self) -> &str {
        self.origin.as_str()
    }

    async fn mint_device(&self) -> Result<DeviceCredential, ArcaError> {
        let endpoint = ArcaEndpoint::MintDevice;
        let request = HttpRequest::new(Method::POST, endpoint_url(&self.origin, endpoint));
        let minted: MintedDevice = self.read_json(endpoint, request).await?;
        let credential = DeviceCredential::parse(minted.token)
            .map_err(|_| ArcaError::InvalidResponse { endpoint })?;
        if minted.device_id != credential.device_id() {
            return Err(ArcaError::InvalidResponse { endpoint });
        }
        Ok(credential)
    }

    fn check_browser_origin(&self) -> Result<(), ArcaError> {
        // The Google entry route preserves the query when redirecting aliases. Only
        // the known canonical origin and the literal localhost bypass that redirect.
        if self.origin.as_str().trim_end_matches('/') == DEFAULT_ARCA_ORIGIN
            || self.origin.host_str() == Some("localhost")
        {
            Ok(())
        } else {
            Err(ArcaError::UnsupportedBrowserOrigin)
        }
    }

    fn browser_sign_in_url(
        &self,
        credential: &DeviceCredential,
    ) -> Result<BrowserSignInUrl, ArcaError> {
        self.check_browser_origin()?;
        let mut url = self.origin.clone();
        url.set_path("/api/arca/auth/google");
        url.query_pairs_mut()
            .append_pair("flow", "device")
            .append_pair("device", credential.token());
        Ok(BrowserSignInUrl::new(url))
    }

    async fn device_status(
        &self,
        credential: &DeviceCredential,
    ) -> Result<DeviceStatus, ArcaError> {
        let endpoint = ArcaEndpoint::Me;
        let request = credential.authorize(HttpRequest::new(
            Method::GET,
            endpoint_url(&self.origin, endpoint),
        ));
        let me: MeResponse = self.read_json(endpoint, request).await?;
        if me.device_id != credential.device_id() {
            return Err(ArcaError::InvalidResponse { endpoint });
        }
        if !me.linked {
            return Ok(DeviceStatus::Unlinked);
        }
        let required = |field: Option<String>| {
            field
                .filter(|text| !text.trim().is_empty())
                .ok_or(ArcaError::InvalidResponse { endpoint })
        };
        Ok(DeviceStatus::Linked {
            identity: AccountIdentity {
                user_id: required(me.user_id)?,
                organization_id: required(me.organization_id)?,
                email: required(me.email)?,
                name: me.name.filter(|name| !name.trim().is_empty()),
                plan: me.plan,
                stats: me.stats,
            },
        })
    }
}

fn endpoint_url(origin: &Url, endpoint: ArcaEndpoint) -> Url {
    let mut url = origin.clone();
    url.set_path(endpoint.path());
    url
}

/// The validated cloud origin for clients that talk to more Arca Cloud routes
/// than sign-in: HTTPS, or loopback HTTP for a local deployment.
pub fn parse_cloud_origin(input: &str) -> Result<Url, ArcaError> {
    parse_origin(input)
}

fn parse_origin(input: &str) -> Result<Url, ArcaError> {
    let url = Url::parse(input.trim()).map_err(|_| ArcaError::InvalidOrigin)?;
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
        return Err(ArcaError::InvalidOrigin);
    }
    Ok(url)
}
