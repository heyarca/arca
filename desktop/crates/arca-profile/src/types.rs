//! The wire types and the error the client answers with.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// The user's profile kept on Arca Cloud (`api/arca/profile`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct Profile {
    #[serde(default)]
    pub display_name: String,
    #[serde(default)]
    pub headline: String,
    #[serde(default)]
    pub company: String,
    #[serde(default)]
    pub avatar_url: String,
    /// Carried through untouched: the cloud's PUT replaces the row wholesale,
    /// so dropping these would erase them.
    #[serde(default)]
    pub company_url: Option<String>,
    #[serde(default)]
    pub sources: Vec<ProfileSource>,
}

/// Where a profile field was learned from, as the cloud validates it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ProfileSource {
    pub kind: ProfileSourceKind,
    pub label: String,
    #[serde(default)]
    pub url: Option<String>,
    pub confidence: f64,
}

/// Which lookup produced the field.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "lowercase")]
pub enum ProfileSourceKind {
    Google,
    Gravatar,
    Domain,
    User,
}

/// The public card content a relay owner publishes. `avatar` and `socials` are
/// not edited on the desktop, so they are kept verbatim as JSON.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ConnectCard {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub role: String,
    #[serde(default)]
    pub company: String,
    #[serde(default)]
    pub bio: String,
    #[serde(default)]
    pub links: Vec<String>,
    #[serde(default)]
    pub avatar: Value,
    #[serde(default)]
    pub socials: Value,
}

/// One card the linked account owns on the ARCA Connect relay (`owners/mine`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ConnectOwnerCard {
    pub owner_id: String,
    pub handle: String,
    pub card: Option<ConnectCard>,
    pub photo_url: Option<String>,
}

/// One person the account has met, as the people API summarizes them.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct Person {
    pub id: String,
    pub slug: String,
    pub name: String,
    #[serde(default)]
    pub company: Option<String>,
    #[serde(default)]
    pub role: Option<String>,
    #[serde(default)]
    pub photo_url: Option<String>,
    #[serde(default)]
    pub avatar: Option<i64>,
    #[serde(default)]
    pub emails: Vec<String>,
    #[serde(default)]
    pub phones: Vec<String>,
    #[serde(default)]
    pub recording_consent: Option<bool>,
    /// RFC 3339 timestamps straight from the cloud.
    #[serde(default)]
    pub first_met_at: Option<String>,
    #[serde(default)]
    pub last_met_at: Option<String>,
    #[serde(default)]
    pub encounter_count: u32,
    #[serde(default)]
    pub last_place: Option<String>,
    #[serde(default)]
    pub verified: bool,
}

/// One page of the people list, most recently met first.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct PeoplePage {
    pub people: Vec<Person>,
    /// Pass back as `offset` for the next page; absent on the last page.
    #[serde(default)]
    pub next_offset: Option<u32>,
}

/// Which cloud surface answered.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum ProfileEndpoint {
    Profile,
    ConnectProof,
    ConnectCards,
    People,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, thiserror::Error)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum ProfileError {
    #[error("The Arca Cloud origin must be HTTPS or a local loopback HTTP origin.")]
    InvalidOrigin,
    #[error("{error}")]
    Http {
        #[from]
        error: arca_core::transport::HttpError,
    },
    #[error("Arca Cloud returned HTTP {status} from {endpoint}.")]
    Server {
        endpoint: ProfileEndpoint,
        status: u16,
    },
    #[error("Arca Cloud returned an invalid response from {endpoint}.")]
    InvalidResponse { endpoint: ProfileEndpoint },
    #[error("This device is not signed in to an Arca account.")]
    SignInRequired,
}

impl std::fmt::Display for ProfileEndpoint {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Profile => write!(f, "profile"),
            Self::ConnectProof => write!(f, "connect/proof"),
            Self::ConnectCards => write!(f, "connect/cards"),
            Self::People => write!(f, "people"),
        }
    }
}
