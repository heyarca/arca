use arca_core::secrets::SecretStore;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use sha2::{Digest, Sha256};

use crate::{
    AttachmentEntry, AttachmentRecord, AttachmentStore, AttachmentTransaction, CredentialSlot,
    DisconnectOutcome, RelayError,
};

pub(crate) struct Persistence {
    pub(crate) secrets: Box<dyn SecretStore>,
    pub(crate) attachments: Box<dyn AttachmentStore>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) enum Confirmation {
    #[default]
    Absent,
    Disconnected(u64),
    Confirmed {
        version: u64,
        id: String,
        fingerprint: String,
    },
}

impl Confirmation {
    pub(crate) fn of(entry: Option<&AttachmentEntry>) -> Self {
        match entry {
            Some(AttachmentEntry::Attached(record)) => Self::attached(record),
            Some(AttachmentEntry::Disconnected { version, .. }) => Self::Disconnected(*version),
            None => Self::Absent,
        }
    }

    pub(crate) fn attached(record: &AttachmentRecord) -> Self {
        Self::Confirmed {
            version: record.version,
            id: record.confirmation_id.clone(),
            fingerprint: record.credential_fingerprint.clone(),
        }
    }

    fn require(&self, current: Option<&AttachmentEntry>) -> Result<(), RelayError> {
        if self != &Self::of(current) {
            return Err(RelayError::Stale);
        }
        Ok(())
    }
}

pub(crate) struct Restored {
    pub(crate) confirmation: Confirmation,
    pub(crate) binding: Result<Option<(AttachmentRecord, String)>, RelayError>,
}

impl Persistence {
    pub(crate) fn inspect(&self, profile: &str) -> Result<Option<AttachmentEntry>, RelayError> {
        self.attachments.lock()?.load(profile)
    }

    pub(crate) fn confirmation(&self, profile: &str) -> Result<Confirmation, RelayError> {
        Ok(Confirmation::of(self.inspect(profile)?.as_ref()))
    }

    pub(crate) fn restore(&self, profile: &str) -> Result<Restored, RelayError> {
        let mut attachment = self.attachments.lock()?;
        let entry = attachment.load(profile)?;
        let confirmation = Confirmation::of(entry.as_ref());
        let binding = match entry {
            None => self.delete_both(profile).map(|()| None),
            Some(AttachmentEntry::Disconnected {
                version,
                cleanup_pending,
            }) => {
                if cleanup_pending {
                    self.finish_disconnect(&mut *attachment, profile, version)
                        .map(|()| None)
                } else {
                    self.delete_both(profile).map(|()| None)
                }
            }
            Some(AttachmentEntry::Attached(record)) => {
                self.token(profile, &record).and_then(|token| {
                    self.delete(profile, record.credential_slot.other())?;
                    Ok(Some((record, token)))
                })
            }
        };
        Ok(Restored {
            confirmation,
            binding,
        })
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
        expected: &Confirmation,
        credential: Option<&AttachmentRecord>,
        mut record: AttachmentRecord,
        token: &str,
        publish: impl FnOnce(AttachmentRecord) -> T,
    ) -> Result<T, RelayError> {
        let mut attachment = self.attachments.lock()?;
        let previous = attachment.load(profile)?;
        expected.require(previous.as_ref())?;
        if let Some(credential) = credential {
            self.token(profile, credential)?;
        }
        record.version = next_version(previous.as_ref())?;
        if let Some(AttachmentEntry::Attached(previous)) = previous {
            record.credential_slot = previous.credential_slot.other();
        }
        // Keep the committed slot untouched until its replacement is durable.
        self.secrets
            .set(&secret_key(profile, record.credential_slot), token)
            .map_err(|_| RelayError::Persistence)?;
        attachment.save(profile, &AttachmentEntry::Attached(record.clone()))?;
        self.delete(profile, record.credential_slot.other())?;
        Ok(publish(record))
    }

    pub(crate) fn disconnect(
        &self,
        profile: &str,
        expected: Option<&Confirmation>,
        publish: impl FnOnce(Confirmation, bool),
    ) -> Result<DisconnectOutcome, RelayError> {
        let mut attachment = self.attachments.lock()?;
        let current = attachment.load(profile)?;
        if let Some(expected) = expected {
            expected.require(current.as_ref())?;
        } else if matches!(current, Some(AttachmentEntry::Attached(_))) {
            return Err(RelayError::Stale);
        }
        match current.as_ref() {
            None => {
                publish(Confirmation::Absent, false);
                Ok(DisconnectOutcome::AlreadyDisconnected)
            }
            Some(AttachmentEntry::Disconnected {
                version,
                cleanup_pending,
            }) => {
                publish(Confirmation::Disconnected(*version), false);
                if *cleanup_pending {
                    self.finish_disconnect(&mut *attachment, profile, *version)?;
                    Ok(DisconnectOutcome::CleanupCompleted)
                } else {
                    Ok(DisconnectOutcome::AlreadyDisconnected)
                }
            }
            Some(AttachmentEntry::Attached(_)) => {
                let version = next_version(current.as_ref())?;
                attachment.save(
                    profile,
                    &AttachmentEntry::Disconnected {
                        version,
                        cleanup_pending: true,
                    },
                )?;
                publish(Confirmation::Disconnected(version), true);
                self.finish_disconnect(&mut *attachment, profile, version)?;
                Ok(DisconnectOutcome::Disconnected)
            }
        }
    }

    fn finish_disconnect(
        &self,
        attachment: &mut dyn AttachmentTransaction,
        profile: &str,
        version: u64,
    ) -> Result<(), RelayError> {
        self.delete_both(profile)?;
        attachment.save(
            profile,
            &AttachmentEntry::Disconnected {
                version,
                cleanup_pending: false,
            },
        )
    }

    fn delete_both(&self, profile: &str) -> Result<(), RelayError> {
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
        let Some(AttachmentEntry::Attached(record)) = attachment.load(profile)? else {
            return Err(RelayError::InvalidToken);
        };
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

fn next_version(current: Option<&AttachmentEntry>) -> Result<u64, RelayError> {
    current
        .map_or(0, AttachmentEntry::version)
        .checked_add(1)
        .ok_or(RelayError::Persistence)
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
