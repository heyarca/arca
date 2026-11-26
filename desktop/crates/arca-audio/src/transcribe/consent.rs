use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{
    error::TranscribeError,
    store,
    time::{rfc3339, unix_now},
};

/// Arca Cloud transcription only runs under this scope. A consent recorded
/// for anything else does not authorize uploads.
pub const CONSENT_SCOPE: &str = "transcribe";

/// The recorded fact that this profile opted into Arca Cloud transcription.
/// Stored per profile at an app-injected path.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloudConsent {
    granted_at: String,
    scope: String,
}

impl CloudConsent {
    pub fn new(granted_at: String, scope: String) -> Self {
        Self { granted_at, scope }
    }

    /// Records the moment of consent in RFC 3339 UTC.
    pub fn grant_now() -> Result<Self, TranscribeError> {
        let granted_at = rfc3339(unix_now()?);
        Ok(Self {
            granted_at,
            scope: CONSENT_SCOPE.to_owned(),
        })
    }

    pub fn granted_at(&self) -> &str {
        &self.granted_at
    }

    pub fn scope(&self) -> &str {
        &self.scope
    }

    fn covers_transcription(&self) -> bool {
        self.scope == CONSENT_SCOPE && !self.granted_at.trim().is_empty()
    }
}

/// Client-side upload policy. Loads the consent record from disk and gates
/// every network action behind [`TranscriptionPolicy::require_consent`];
/// a missing, unreadable, or out-of-scope record is
/// [`TranscribeError::ConsentRequired`], never a best-effort upload.
#[derive(Clone, Debug, Default)]
pub struct TranscriptionPolicy {
    consent: Option<CloudConsent>,
}

impl TranscriptionPolicy {
    /// Reads the consent record; a file that exists but is not valid consent
    /// fails closed the same way a missing file does.
    pub fn load(path: &Path) -> Result<Self, TranscribeError> {
        let bytes = match std::fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(Self { consent: None });
            }
            Err(error) => return Err(error.into()),
        };
        let consent: Option<CloudConsent> =
            serde_json::from_slice(&bytes).map_err(|_| TranscribeError::ConsentRequired)?;
        Ok(Self { consent })
    }

    /// Records consent for this profile and persists it atomically.
    pub fn record_consent(
        &mut self,
        consent: CloudConsent,
        path: &Path,
    ) -> Result<(), TranscribeError> {
        if !consent.covers_transcription() {
            return Err(TranscribeError::ConsentRequired);
        }
        store::atomic_write(path, &serde_json::to_vec(&consent)?)?;
        self.consent = Some(consent);
        Ok(())
    }

    /// The gate every upload path passes before touching the network.
    pub fn require_consent(&self) -> Result<&CloudConsent, TranscribeError> {
        self.consent
            .as_ref()
            .filter(|consent| consent.covers_transcription())
            .ok_or(TranscribeError::ConsentRequired)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn consent_fails_closed_without_a_valid_scope() {
        let policy = TranscriptionPolicy { consent: None };
        assert!(policy.require_consent().is_err());

        let mismatched = CloudConsent::new("2026-11-26T00:00:00Z".into(), "summary".into());
        let policy = TranscriptionPolicy {
            consent: Some(mismatched),
        };
        assert!(policy.require_consent().is_err());
    }
}
