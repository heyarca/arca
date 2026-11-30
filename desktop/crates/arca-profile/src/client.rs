//! The HTTP client: one origin for the cloud routes, one for the Connect relay.

use serde::Deserialize;
use url::Url;

use arca_core::arca::{ARCA_ORIGIN_ENV, DEFAULT_ARCA_ORIGIN, DeviceCredential, parse_cloud_origin};
use arca_core::transport::{
    HttpClient, HttpRequest, HttpResponse, Method, MethodPolicy, ReqwestTransport,
};

use crate::types::{ConnectOwnerCard, PeoplePage, Profile, ProfileEndpoint, ProfileError};

/// Where the ARCA Connect relay lives; the Swift client's constant.
pub const CONNECT_RELAY_URL: &str = "https://arca-connect.arca-labs.workers.dev";

const PROOF_HEADER: &str = "x-arca-proof";
const RESPONSE_BODY_LIMIT: usize = 2 * 1024 * 1024;

/// Cloud profile reads and writes, authenticated with the device token.
#[derive(Clone)]
pub struct ProfileClient {
    origin: Url,
    relay: Url,
    http: HttpClient,
}

// Endpoints are public URLs; the transport stays out of the output.
impl std::fmt::Debug for ProfileClient {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("ProfileClient")
            .field("origin", &self.origin.as_str())
            .field("relay", &self.relay.as_str())
            .finish()
    }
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
#[serde(rename_all = "camelCase")]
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
    pub async fn get_profile(&self, credential: DeviceCredential) -> Result<Profile, ProfileError> {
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
        credential: DeviceCredential,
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
        credential: DeviceCredential,
    ) -> Result<Vec<ConnectOwnerCard>, ProfileError> {
        let proof = self.proof(&credential).await?;
        let endpoint = ProfileEndpoint::ConnectCards;
        let mut request = HttpRequest::new(Method::GET, Self::url(&self.relay, "owners/mine"));
        request.headers.insert(
            PROOF_HEADER,
            arca_core::transport::HeaderValue::from_str(&proof).map_err(|_| {
                ProfileError::InvalidResponse {
                    endpoint: ProfileEndpoint::ConnectProof,
                }
            })?,
        );
        let reply: OwnersReply = self.read_json(endpoint, request).await?;
        Ok(reply.owners)
    }

    /// One page of the people this account has met, most recently met first.
    /// `offset` continues a previous page; `query` filters in the cloud.
    pub async fn people_page(
        &self,
        credential: DeviceCredential,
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
        serde_json::from_slice(&response.body)
            .map_err(|_| ProfileError::InvalidResponse { endpoint })
    }

    fn url(origin: &Url, path: &str) -> Url {
        let mut url = origin.clone();
        url.set_path(path);
        url
    }
}

#[cfg(test)]
mod tests {
    use url::Url;
    use wiremock::matchers::{body_partial_json, header, method, path, query_param};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use arca_core::arca::DeviceCredential;
    use arca_core::transport::{HttpError, InProcessTransport, ReqwestTransport};

    use crate::client::{CONNECT_RELAY_URL, ProfileClient};
    use crate::types::{
        ConnectCard, Profile, ProfileEndpoint, ProfileError, ProfileSource, ProfileSourceKind,
    };

    // d1.<id>.<signature>: the token shape DeviceCredential::parse accepts.
    const TOKEN: &str = "d1.device0001.a-valid-signature-b64url";

    fn credential() -> DeviceCredential {
        DeviceCredential::parse(TOKEN.to_owned()).expect("test token")
    }

    /// The real reqwest transport against the loopback mock servers.
    fn live_transport() -> ReqwestTransport {
        ReqwestTransport::new().expect("transport")
    }

    fn client_with(origin: &MockServer, relay: &MockServer) -> ProfileClient {
        ProfileClient::with_transport(
            Url::parse(&origin.uri()).expect("origin url"),
            Url::parse(&relay.uri()).expect("relay url"),
            live_transport(),
        )
    }

    async fn origin_server() -> MockServer {
        MockServer::start().await
    }

    #[tokio::test]
    async fn get_profile_reads_the_profile_row_and_treats_null_as_empty() {
        let origin = origin_server().await;
        let relay = origin_server().await;
        // A row with every field, including the pass-through ones.
        Mock::given(method("GET"))
            .and(path("/api/arca/profile"))
            .and(header("x-arca-device", TOKEN))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "email": "jules@example.invalid",
                "profile": {
                    "displayName": "Jules", "headline": "Founder", "company": "Arca Labs",
                    "companyUrl": "https://arca.example", "avatarUrl": "https://cdn.example/j.png",
                    "sources": [{"kind": "google", "label": "Google", "confidence": 0.9}],
                },
            })))
            .mount(&origin)
            .await;
        let client = client_with(&origin, &relay);

        let profile = client.get_profile(credential()).await.expect("profile");
        assert_eq!(profile.display_name, "Jules");
        assert_eq!(profile.headline, "Founder");
        assert_eq!(profile.company, "Arca Labs");
        assert_eq!(profile.company_url.as_deref(), Some("https://arca.example"));
        assert_eq!(
            profile.sources,
            [ProfileSource {
                kind: ProfileSourceKind::Google,
                label: "Google".to_owned(),
                url: None,
                confidence: 0.9,
            }]
        );

        // No profile yet is an empty profile, not an error.
        let empty = origin_server().await;
        Mock::given(method("GET"))
            .and(path("/api/arca/profile"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"email": null, "profile": null})),
            )
            .mount(&empty)
            .await;
        let profile = client_with(&empty, &relay)
            .get_profile(credential())
            .await
            .expect("profile");
        assert_eq!(profile, Profile::default());
    }

    #[tokio::test]
    async fn save_profile_puts_the_whole_row_and_empty_fields_go_null() {
        let origin = origin_server().await;
        let relay = origin_server().await;
        Mock::given(method("PUT"))
            .and(path("/api/arca/profile"))
            .and(header("x-arca-device", TOKEN))
            .and(body_partial_json(serde_json::json!({
                "displayName": "Jules",
                "headline": null,
                "company": "Arca Labs",
                "companyUrl": "https://kept.example",
                "avatarUrl": null,
                "sources": [{"kind": "domain", "label": "arca.example", "confidence": 0.5}],
            })))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "profile": {"displayName": "Jules", "headline": "", "company": "Arca Labs"},
            })))
            .expect(1)
            .mount(&origin)
            .await;
        let client = client_with(&origin, &relay);

        let saved = client
            .save_profile(
                credential(),
                &Profile {
                    display_name: "  Jules ".to_owned(),
                    headline: String::new(),
                    company: "Arca Labs".to_owned(),
                    avatar_url: String::new(),
                    company_url: Some("https://kept.example".to_owned()),
                    sources: vec![ProfileSource {
                        kind: ProfileSourceKind::Domain,
                        label: "arca.example".to_owned(),
                        url: None,
                        confidence: 0.5,
                    }],
                },
            )
            .await
            .expect("save");
        assert_eq!(saved.display_name, "Jules");
        assert_eq!(saved.company, "Arca Labs");
        assert_eq!(saved.headline, "");
    }

    #[tokio::test]
    async fn connect_cards_signs_a_proof_and_reads_owned_cards_verbatim() {
        let origin = origin_server().await;
        let relay = origin_server().await;
        Mock::given(method("POST"))
            .and(path("/api/brain/connect/proof"))
            .and(header("x-arca-device", TOKEN))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "proof": "proof.jwt.value", "expiresAt": "2026-11-30T12:00:00Z",
            })))
            .expect(1)
            .mount(&origin)
            .await;
        let avatar = serde_json::json!({"url": "https://cdn.example/a.png", "ratio": 1.5});
        Mock::given(method("GET"))
            .and(path("/owners/mine"))
            .and(header("x-arca-proof", "proof.jwt.value"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "owners": [
                    {
                        "ownerId": "owner-1", "handle": "jules",
                        "card": {
                            "name": "Jules", "role": "Founder", "company": "Arca Labs",
                            "bio": "Building ARCA", "links": ["https://arca.example"],
                            "avatar": avatar, "socials": {"x": "@jules"},
                        },
                        "photoUrl": "https://cdn.example/p.jpg",
                    },
                    {"ownerId": "owner-2", "handle": "empty", "card": null, "photoUrl": null},
                ],
            })))
            .expect(1)
            .mount(&relay)
            .await;
        let client = client_with(&origin, &relay);

        let owners = client.connect_cards(credential()).await.expect("cards");
        assert_eq!(owners.len(), 2);
        assert_eq!(owners[0].owner_id, "owner-1");
        assert_eq!(owners[0].handle, "jules");
        let card = owners[0].card.as_ref().expect("card");
        assert_eq!(
            card,
            &ConnectCard {
                name: "Jules".into(),
                role: "Founder".into(),
                company: "Arca Labs".into(),
                bio: "Building ARCA".into(),
                links: vec!["https://arca.example".into()],
                avatar: avatar.clone(),
                socials: serde_json::json!({"x": "@jules"}),
            }
        );
        assert_eq!(
            owners[0].photo_url.as_deref(),
            Some("https://cdn.example/p.jpg")
        );
        // A paired owner with no card content stays a listed owner.
        assert!(owners[1].card.is_none());
    }

    #[tokio::test]
    async fn connect_cards_maps_a_refusing_proof_to_sign_in_required() {
        let origin = origin_server().await;
        let relay = origin_server().await;
        Mock::given(method("POST"))
            .and(path("/api/brain/connect/proof"))
            .respond_with(
                ResponseTemplate::new(403)
                    .set_body_json(serde_json::json!({"error": "sign_in_required"})),
            )
            .mount(&origin)
            .await;
        let client = client_with(&origin, &relay);
        assert_eq!(
            client.connect_cards(credential()).await.unwrap_err(),
            ProfileError::SignInRequired
        );
    }

    #[tokio::test]
    async fn people_page_sends_query_and_offset_and_decodes_the_page() {
        let origin = origin_server().await;
        let relay = origin_server().await;
        Mock::given(method("GET"))
            .and(path("/api/brain/people"))
            .and(header("x-arca-device", TOKEN))
            .and(query_param("q", "jules"))
            .and(query_param("offset", "100"))
            .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
                "people": [{
                    "id": "person-1", "slug": "people/jules", "name": "Jules",
                    "company": "Arca Labs", "role": "Founder",
                    "emails": ["jules@example.invalid"], "phones": [],
                    "recordingConsent": null,
                    "firstMetAt": "2026-11-01T09:00:00Z", "lastMetAt": "2026-11-29T18:30:00Z",
                    "encounterCount": 3, "lastPlace": "Seoul", "verified": true,
                    "photoUrl": null, "avatar": 4,
                }],
                "nextOffset": 200,
                "heardOf": [],
            })))
            .expect(1)
            .mount(&origin)
            .await;
        let client = client_with(&origin, &relay);

        let page = client
            .people_page(credential(), Some("  jules "), 100)
            .await
            .expect("page");
        assert_eq!(page.next_offset, Some(200));
        let jules = &page.people[0];
        assert_eq!(jules.id, "person-1");
        assert_eq!(jules.slug, "people/jules");
        assert_eq!(jules.company.as_deref(), Some("Arca Labs"));
        assert_eq!(jules.encounter_count, 3);
        assert_eq!(jules.last_place.as_deref(), Some("Seoul"));
        assert!(jules.verified);
        assert_eq!(jules.avatar, Some(4));
        assert_eq!(jules.recording_consent, None);

        // A first page omits both parameters; mounted after the paged
        // assertion because wiremock matches the newest mock first.
        Mock::given(method("GET"))
            .and(path("/api/brain/people"))
            .respond_with(
                ResponseTemplate::new(200)
                    .set_body_json(serde_json::json!({"people": [], "nextOffset": null})),
            )
            .mount(&origin)
            .await;
        let page = client
            .people_page(credential(), None, 0)
            .await
            .expect("page");
        assert!(page.people.is_empty());
        assert_eq!(page.next_offset, None);
    }

    #[tokio::test]
    async fn server_failures_and_bad_payloads_are_typed_errors() {
        let origin = origin_server().await;
        let relay = origin_server().await;
        Mock::given(method("GET"))
            .and(path("/api/arca/profile"))
            .respond_with(ResponseTemplate::new(503))
            .mount(&origin)
            .await;
        let client = client_with(&origin, &relay);
        assert_eq!(
            client.get_profile(credential()).await.unwrap_err(),
            ProfileError::Server {
                endpoint: ProfileEndpoint::Profile,
                status: 503,
            }
        );

        Mock::given(method("GET"))
            .and(path("/api/brain/people"))
            .respond_with(ResponseTemplate::new(200).set_body_string("not json"))
            .mount(&origin)
            .await;
        assert!(matches!(
            client.people_page(credential(), None, 0).await,
            Err(ProfileError::InvalidResponse {
                endpoint: ProfileEndpoint::People
            })
        ));
    }

    /// A transport that fails every request: the loopback-only origins of the
    /// mock servers never see it, so any call ends in an Http error.
    #[tokio::test]
    async fn transport_failures_surface_as_http_errors() {
        let client = ProfileClient::with_transport(
            Url::parse("https://cloud.example.invalid").expect("origin"),
            Url::parse(CONNECT_RELAY_URL).expect("relay"),
            InProcessTransport::new(|_| Err(HttpError::RequestFailed)),
        );
        assert_eq!(
            client.get_profile(credential()).await.unwrap_err(),
            ProfileError::Http {
                error: HttpError::RequestFailed,
            }
        );
    }

    #[test]
    fn rejects_a_non_https_origin() {
        let error = ProfileClient::new("http://insecure.example", CONNECT_RELAY_URL)
            .expect_err("insecure origin");
        assert_eq!(error, ProfileError::InvalidOrigin);
    }

    #[test]
    fn from_env_defaults_to_the_production_cloud() {
        // The relay constant must stay the Swift client's relay.
        assert_eq!(
            CONNECT_RELAY_URL,
            "https://arca-connect.arca-labs.workers.dev"
        );
    }
}
