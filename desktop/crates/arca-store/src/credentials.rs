use arca_core::secrets::SecretStore;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};

use crate::{AttachmentRecord, AttachmentStore, AttachmentTransaction, CredentialSlot, RelayError};

pub(crate) struct Persistence {
    pub(crate) secrets: Box<dyn SecretStore>,
    pub(crate) attachments: Box<dyn AttachmentStore>,
}

impl Persistence {
    pub(crate) fn restore(
        &self,
        profile: &str,
    ) -> Result<Option<(AttachmentRecord, String)>, RelayError> {
        let attachment = self.attachments.lock()?;
        let Some(record) = attachment.load(profile)? else {
            self.delete(profile, CredentialSlot::First)?;
            self.delete(profile, CredentialSlot::Second)?;
            return Ok(None);
        };
        let token = self.token(profile, &record)?;
        self.delete(profile, record.credential_slot.other())?;
        Ok(Some((record, token)))
    }

    pub(crate) fn verify(
        &self,
        profile: &str,
        expected: &AttachmentRecord,
    ) -> Result<(), RelayError> {
        self.with_verified(profile, expected, || ())
    }

    pub(crate) fn with_verified<T>(
        &self,
        profile: &str,
        expected: &AttachmentRecord,
        apply: impl FnOnce() -> T,
    ) -> Result<T, RelayError> {
        let attachment = self.attachments.lock()?;
        self.verify_locked(&*attachment, profile, expected)?;
        Ok(apply())
    }

    pub(crate) fn replace<T>(
        &self,
        profile: &str,
        expected: Option<&AttachmentRecord>,
        mut record: AttachmentRecord,
        token: &str,
        publish: impl FnOnce(AttachmentRecord) -> T,
    ) -> Result<T, RelayError> {
        let mut attachment = self.attachments.lock()?;
        if let Some(expected) = expected {
            self.verify_locked(&*attachment, profile, expected)?;
        }
        if let Some(previous) = attachment.load(profile)? {
            record.credential_slot = previous.credential_slot.other();
        }
        // Keep the committed slot untouched until its replacement is durable.
        self.secrets
            .set(&secret_key(profile, record.credential_slot), token)
            .map_err(|_| RelayError::Persistence)?;
        attachment.save(profile, &record)?;
        self.delete(profile, record.credential_slot.other())?;
        Ok(publish(record))
    }

    pub(crate) fn disconnect(&self, profile: &str) -> Result<(), RelayError> {
        let mut attachment = self.attachments.lock()?;
        attachment.delete(profile)?;
        let first = self.delete(profile, CredentialSlot::First);
        let second = self.delete(profile, CredentialSlot::Second);
        first.and(second)
    }

    fn verify_locked(
        &self,
        attachment: &dyn AttachmentTransaction,
        profile: &str,
        expected: &AttachmentRecord,
    ) -> Result<(), RelayError> {
        let record = attachment.load(profile)?.ok_or(RelayError::InvalidToken)?;
        if record != *expected {
            return Err(RelayError::Stale);
        }
        self.token(profile, &record).map(|_| ())
    }

    fn token(&self, profile: &str, record: &AttachmentRecord) -> Result<String, RelayError> {
        self.secrets
            .get(&secret_key(profile, record.credential_slot))
            .map_err(|_| RelayError::Persistence)?
            .filter(|token| {
                !token.is_empty() && fingerprint(token) == record.credential_fingerprint
            })
            .ok_or(RelayError::InvalidToken)
    }

    fn delete(&self, profile: &str, slot: CredentialSlot) -> Result<(), RelayError> {
        self.secrets
            .delete(&secret_key(profile, slot))
            .map_err(|_| RelayError::Persistence)
    }
}

pub(crate) fn fingerprint(token: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(token.as_bytes()))
}

fn secret_key(profile: &str, slot: CredentialSlot) -> String {
    let slot = match slot {
        CredentialSlot::First => "1",
        CredentialSlot::Second => "2",
    };
    format!("github-relay:{slot}:{profile}")
}
