//! The HTTP client: one origin for the cloud routes, one for the Connect relay.

use serde::Deserialize;
use url::Url;

use arca_core::arca::{
    DeviceCredential, ARCA_ORIGIN_ENV, DEFAULT_ARCA_ORIGIN, parse_cloud_origin,
};
use arca_core::transport::{
    HttpClient, HttpRequest, HttpResponse, Method, MethodPolicy, ReqwestTransport,
};

use crate::types::{
    ConnectOwnerCard, PeoplePage, Profile, ProfileEndpoint, ProfileError,
};

/// Where the ARCA Connect relay lives; the Swift client's constant.
pub const CONNECT_RELAY_URL: &str = "https://arca-connect.arca-labs.workers.dev";

const DEVICE_HEADER: &str = "x-arca-device";
const PROOF_HEADER: &str = "x-arca-proof";
const RESPONSE_BODY_LIMIT: usize = 2 * 1024 * 1024;

/// Cloud profile reads and writes, authenticated with the device token.
#[derive(Clone)]
pub struct ProfileClient {
    origin: Url,
    relay: Url,
    http: HttpClient,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ProfileReply {
    #[serde(default)]
    profile: Option<Profile>,
}

#[derive(Deserialize)]
struct ProofReply {
    proof: String,
}

#[derive(Deserialize)]
struct OwnersReply {
    owners: Vec<ConnectOwnerCard>,
}

#[derive(Deserialize)]
struct PeopleReply {
    #[serde(default)]
    people: Vec<crate::types::Person>,
    #[serde(default)]
    next_offset: Option<u32>,
}

impl ProfileClient {
    /// The client for the configured deployment: the sign-in cloud origin and
    /// the public Connect relay.
    pub fn from_env() -> Result<Self, ProfileError> {
        let origin = match std::env::var(ARCA_ORIGIN_ENV) {
            Ok(origin) => origin,
            Err(std::env::VarError::NotPresent) => DEFAULT_ARCA_ORIGIN.to_owned(),
            Err(std::env::VarError::NotUnicode(_)) => return Err(ProfileError::InvalidOrigin),
        };
        Self::new(&origin, CONNECT_RELAY_URL)
    }

    pub fn new(origin: &str, relay: &str) -> Result<Self, ProfileError> {
        let transport = ReqwestTransport::new()?;
        Ok(Self::with_transport(
            parse_cloud_origin(origin).map_err(|_| ProfileError::InvalidOrigin)?,
            Url::parse(relay.trim()).map_err(|_| ProfileError::InvalidOrigin)?,
            transport,
        ))
    }

    /// A test client: explicit URLs and an injected transport.
    pub fn with_transport(
        origin: Url,
        relay: Url,
        transport: impl arca_core::transport::HttpTransport + 'static,
    ) -> Self {
        let policy = MethodPolicy::read_only()
            .allow(Method::PUT, Self::url(&origin, "api/arca/profile"))
            .allow(Method::POST, Self::url(&origin, "api/brain/connect/proof"));
        Self {
            origin,
            relay,
            http: HttpClient::new(transport, policy),
        }
    }

    /// The saved profile. A user with no profile yet is an empty `Profile`.
    pub async fn get_profile(
        &self,
        credential: &DeviceCredential,
    ) -> Result<Profile, ProfileError> {
        let endpoint = ProfileEndpoint::Profile;
        let request = credential.authorize(HttpRequest::new(
            Method::GET,
            Self::url(&self.origin, "api/arca/profile"),
        ));
        let reply: ProfileReply = self.read_json(endpoint, request).await?;
        Ok(reply.profile.unwrap_or_default())
    }

    /// Confirms (or corrects) the profile. The cloud's PUT replaces the row
    /// wholesale, so the reply is the whole saved profile.
    pub async fn save_profile(
        &self,
        credential: &DeviceCredential,
        profile: &Profile,
    ) -> Result<Profile, ProfileError> {
        let endpoint = ProfileEndpoint::Profile;
        let mut request = credential.authorize(HttpRequest::new(
            Method::PUT,
            Self::url(&self.origin, "api/arca/profile"),
        ));
        // Empty required fields go out as null, like the Swift client sends them.
        let trimmed = |text: &str| {
            let trimmed = text.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_owned())
            }
        };
        request.headers.insert(
            arca_core::transport::HeaderName::from_static("content-type"),
            arca_core::transport::HeaderValue::from_static("application/json"),
        );
        request.body = serde_json::to_vec(&serde_json::json!({
            "displayName": trimmed(&profile.display_name),
            "headline": trimmed(&profile.headline),
            "company": trimmed(&profile.company),
            "companyUrl": profile.company_url,
            "avatarUrl": trimmed(&profile.avatar_url),
            "sources": profile.sources,
        }))
        .map_err(|_| ProfileError::InvalidResponse { endpoint })?;
        let reply: ProfileReply = self.read_json(endpoint, request).await?;
        Ok(reply.profile.unwrap_or_default())
    }

    /// The ARCA Connect cards this account owns. The cloud signs a short-lived
    /// proof of the account; the relay accepts it for the card list.
    pub async fn connect_cards(
        &self,
        credential: &DeviceCredential,
    ) -> Result<Vec<ConnectOwnerCard>, ProfileError> {
        let proof = self.proof(credential).await?;
        let endpoint = ProfileEndpoint::ConnectCards;
        let mut request = HttpRequest::new(Method::GET, Self::url(&self.relay, "owners/mine"));
        request.headers.insert(
            PROOF_HEADER,
            arca_core::transport::HeaderValue::from_str(&proof)
                .map_err(|_| ProfileError::InvalidResponse {
                    endpoint: ProfileEndpoint::ConnectProof,
                })?,
        );
        let reply: OwnersReply = self.read_json(endpoint, request).await?;
        Ok(reply.owners)
    }

    /// One page of the people this account has met, most recently met first.
    /// `offset` continues a previous page; `query` filters in the cloud.
    pub async fn people_page(
        &self,
        credential: &DeviceCredential,
        query: Option<&str>,
        offset: u32,
    ) -> Result<PeoplePage, ProfileError> {
        let endpoint = ProfileEndpoint::People;
        let mut url = Self::url(&self.origin, "api/brain/people");
        {
            let mut pairs = url.query_pairs_mut();
            if let Some(query) = query.map(str::trim).filter(|query| !query.is_empty()) {
                pairs.append_pair("q", query);
            }
            if offset > 0 {
                pairs.append_pair("offset", &offset.to_string());
            }
        }
        let request = credential.authorize(HttpRequest::new(Method::GET, url));
        let reply: PeopleReply = self.read_json(endpoint, request).await?;
        Ok(PeoplePage {
            people: reply.people,
            next_offset: reply.next_offset,
        })
    }

    async fn proof(&self, credential: &DeviceCredential) -> Result<String, ProfileError> {
        let endpoint = ProfileEndpoint::ConnectProof;
        let request = credential.authorize(HttpRequest::new(
            Method::POST,
            Self::url(&self.origin, "api/brain/connect/proof"),
        ));
        let response = self.http.send(request).await?;
        if response.status.as_u16() == 403 {
            // Synthetic device-user owners get 403 sign_in_required; that is the
            // one answer that means "this install has no card-owning account".
            return Err(ProfileError::SignInRequired);
        }
        let reply: ProofReply = self.decode(endpoint, response).await?;
        Ok(reply.proof)
    }

    async fn read_json<T: serde::de::DeserializeOwned>(
        &self,
        endpoint: ProfileEndpoint,
        request: HttpRequest,
    ) -> Result<T, ProfileError> {
        let response = self.send(endpoint, request).await?;
        self.decode(endpoint, response).await
    }

    async fn send(
        &self,
        endpoint: ProfileEndpoint,
        mut request: HttpRequest,
    ) -> Result<HttpResponse, ProfileError> {
        request.response_body_limit = RESPONSE_BODY_LIMIT;
        let response = self.http.send(request).await?;
        if !response.status.is_success() {
            return Err(ProfileError::Server {
                endpoint,
                status: response.status.as_u16(),
            });
        }
        Ok(response)
    }

    async fn decode<T: serde::de::DeserializeOwned>(
        &self,
        endpoint: ProfileEndpoint,
        response: HttpResponse,
    ) -> Result<T, ProfileError> {
        serde_json::from_slice(&response.body).map_err(|_| ProfileError::InvalidResponse {
            endpoint,
        })
    }

    fn url(origin: &Url, path: &str) -> Url {
        let mut url = origin.clone();
        url.set_path(path);
        url
    }
}
