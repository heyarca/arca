use std::{
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

use arca_core::{
    secrets::SecretStore,
    transport::{HttpTransport, ReqwestTransport},
};

use crate::{
    AttachmentEntry, AttachmentRecord, AttachmentStore, CredentialSlot, GitHubAccount,
    GitHubEndpoints, MeetingSummary, RelayConnection, RelayError, RelayRepository, Scoped,
    credentials::{Confirmation, Persistence, fingerprint},
    device::DeviceFlow,
    github::{GitHub, Revision, User, valid_repo},
};

/// A native-only observation of one owner's saved relay state.
/// Pass it back unchanged to acknowledge what is being disconnected.
#[derive(Clone)]
pub struct LocalAttachment {
    owner_key: String,
    confirmation: Confirmation,
    connection: Option<RelayConnection>,
    cleanup_pending: bool,
}

impl LocalAttachment {
    pub fn connection(&self) -> Option<&RelayConnection> {
        self.connection.as_ref()
    }

    pub fn cleanup_pending(&self) -> bool {
        self.cleanup_pending
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DisconnectOutcome {
    Disconnected,
    AlreadyDisconnected,
    CleanupCompleted,
}

pub struct RelayStore {
    pub(crate) github: GitHub,
    state: Mutex<State>,
    persistence: Option<Persistence>,
}

#[derive(Default)]
pub(crate) struct State {
    generation: u32,
    profile: Option<String>,
    pub(crate) device: Option<DeviceFlow>,
    pub(crate) authorized: Option<Authorized>,
    pub(crate) attachment: Option<AttachmentRecord>,
    credential: Option<AttachmentRecord>,
    confirmation: Option<Confirmation>,
    pub(crate) cache: Option<MeetingCache>,
}

#[derive(Clone)]
pub(crate) struct Authorized {
    pub(crate) account: User,
    pub(crate) token: String,
}

pub(crate) struct MeetingCache {
    pub(crate) revision: Option<Revision>,
    pub(crate) meetings: Vec<MeetingSummary>,
}

#[derive(Clone, Copy)]
pub(crate) struct Scope<'a> {
    store: &'a RelayStore,
    generation: u32,
}

impl RelayStore {
    pub fn new(client_id: Option<&str>) -> Result<Self, RelayError> {
        let transport = ReqwestTransport::new().map_err(|_| RelayError::Initialization)?;
        Self::with_transport(client_id, transport, GitHubEndpoints::default())
    }

    pub fn with_transport(
        client_id: Option<&str>,
        transport: impl HttpTransport + 'static,
        endpoints: GitHubEndpoints,
    ) -> Result<Self, RelayError> {
        Ok(Self {
            github: GitHub::new(client_id, transport, endpoints)?,
            state: Mutex::default(),
            persistence: None,
        })
    }

    pub fn with_persistence(
        mut self,
        secrets: impl SecretStore + 'static,
        attachments: impl AttachmentStore + 'static,
    ) -> Self {
        self.persistence = Some(Persistence {
            secrets: Box::new(secrets),
            attachments: Box::new(attachments),
        });
        self
    }

    pub fn set_profile(&self, profile: Option<String>) -> u32 {
        let mut state = self.lock();
        if state.profile != profile {
            state.reset();
            state.confirmation = None;
            state.profile = profile;
        }
        state.generation
    }

    pub fn generation(&self) -> u32 {
        self.lock().generation
    }

    pub fn disconnect(&self, expected_generation: u32) -> Result<u32, RelayError> {
        let mut state = self.lock();
        state.require_generation(expected_generation)?;
        state.reset();
        if let (Some(persistence), Some(profile)) = (&self.persistence, state.profile.clone()) {
            let expected = state.confirmation.clone();
            persistence.disconnect(
                &profile,
                expected.as_ref(),
                |published, _removed_attachment| {
                    state.confirmation = Some(published);
                },
            )?;
        }
        Ok(state.generation)
    }

    /// Read saved display metadata without contacting GitHub or opening the vault.
    /// The native account owner supplies the trusted key, not an IPC caller.
    pub fn inspect_local(&self, owner_key: &str) -> Result<LocalAttachment, RelayError> {
        let persistence = self.persistence.as_ref().ok_or(RelayError::Persistence)?;
        let entry = persistence.inspect(owner_key)?;
        let confirmation = Confirmation::of(entry.as_ref());
        let (connection, cleanup_pending) = match entry {
            Some(AttachmentEntry::Attached(record)) => (Some(connection(&record)), false),
            Some(AttachmentEntry::Disconnected {
                cleanup_pending, ..
            }) => (None, cleanup_pending),
            None => (None, false),
        };
        Ok(LocalAttachment {
            owner_key: owner_key.to_owned(),
            confirmation,
            connection,
            cleanup_pending,
        })
    }

    /// Disconnect the observed saved entry without relying on the active profile.
    /// If vault cleanup fails, inspect again before retrying the saved tombstone.
    pub fn disconnect_local(
        &self,
        owner_key: &str,
        observed: LocalAttachment,
    ) -> Result<DisconnectOutcome, RelayError> {
        if observed.owner_key != owner_key {
            return Err(RelayError::Stale);
        }
        let persistence = self.persistence.as_ref().ok_or(RelayError::Persistence)?;
        let mut state = self.lock();
        persistence.disconnect(
            owner_key,
            Some(&observed.confirmation),
            |published, removed_attachment| {
                let obsolete_attachment =
                    state
                        .attachment
                        .as_ref()
                        .is_some_and(|current| match &published {
                            Confirmation::Disconnected(version) => *version > current.version,
                            Confirmation::Absent => true,
                            Confirmation::Confirmed { .. } => false,
                        });
                if state.profile.as_deref() == Some(owner_key)
                    && (removed_attachment || obsolete_attachment)
                {
                    state.reset();
                    state.confirmation = Some(published);
                }
            },
        )
    }

    pub async fn restore_connection(
        &self,
        expected_generation: u32,
    ) -> Result<Scoped<Option<RelayConnection>>, RelayError> {
        let scope = self.reset_flow(expected_generation)?;
        let saved = scope.access(|state| {
            let Some(persistence) = &self.persistence else {
                return Ok(None);
            };
            let profile = state.profile.as_deref().ok_or(RelayError::NoProfile)?;
            let restored = persistence.restore(profile)?;
            state.confirmation = Some(restored.confirmation);
            let binding = restored.binding?;
            state.credential = binding.as_ref().map(|(record, _)| record.clone());
            Ok(binding)
        })?;
        let Some((record, token)) = saved else {
            return scope.scoped(None);
        };
        let account = self
            .github
            .verify_attachment(scope, &record, &token)
            .await?
            .0;
        scope.publish(|state| {
            state.authorized = Some(Authorized { account, token });
            let result = connection(&record);
            state.attachment = Some(record);
            Ok(Some(result))
        })
    }

    pub async fn repositories(&self) -> Result<Scoped<Vec<RelayRepository>>, RelayError> {
        let scope = self.scope()?;
        let auth =
            scope.access(|state| state.authorized.clone().ok_or(RelayError::InvalidToken))?;
        self.github
            .verify_user(scope, &auth.token, auth.account.id, &auth.account.login)
            .await?;
        scope.check()?;
        let repositories = self.github.repositories(scope, &auth.token).await?;
        scope.scoped(repositories)
    }

    pub async fn confirm_repository(
        &self,
        expected_generation: u32,
        expected_login: &str,
        full_name: &str,
    ) -> Result<Scoped<RelayConnection>, RelayError> {
        if !valid_repo(full_name) {
            return Err(RelayError::RepositoryUnavailable);
        }
        let (scope, auth) = {
            let mut state = self.lock();
            state.require_generation(expected_generation)?;
            self.verify_credential(&mut state)?;
            let auth = state.authorized.clone().ok_or(RelayError::InvalidToken)?;
            if !auth.account.login.eq_ignore_ascii_case(expected_login) {
                return Err(RelayError::WrongAccount);
            }
            let credential = state.credential.take();
            state.reset();
            state.credential = credential;
            state.authorized = Some(auth.clone());
            (self.scope_at(state.generation), auth)
        };
        let user = self
            .github
            .verify_user(scope, &auth.token, auth.account.id, &auth.account.login)
            .await?;
        let repo = self
            .github
            .private_repository(scope, &auth.token, full_name)
            .await?;
        self.github.revision(scope, &auth.token, &repo).await?;
        let record = AttachmentRecord {
            version: 0,
            account_login: user.login,
            account_id: user.id,
            repo_full_name: repo.full_name,
            repo_id: repo.id,
            attached_at_unix_seconds: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
            confirmation_id: uuid::Uuid::new_v4().to_string(),
            credential_slot: CredentialSlot::First,
            credential_fingerprint: fingerprint(&auth.token),
        };
        scope.access_generation(|state| {
            let publish = |state: &mut State, record: AttachmentRecord| {
                let result = connection(&record);
                state.attachment = Some(record);
                Scoped {
                    generation: scope.generation(),
                    value: result,
                }
            };
            if let Some(persistence) = &self.persistence {
                let profile = state.profile.clone().ok_or(RelayError::NoProfile)?;
                let credential = state.credential.clone();
                let expected = state.confirmation.clone().unwrap_or_default();
                persistence.replace(
                    &profile,
                    &expected,
                    credential.as_ref(),
                    record,
                    &auth.token,
                    |record| {
                        state.confirmation = Some(Confirmation::attached(&record));
                        state.credential = Some(record.clone());
                        publish(state, record)
                    },
                )
            } else {
                Ok(publish(state, record))
            }
        })
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, State> {
        self.state.lock().expect("relay state lock poisoned")
    }

    fn scope_at(&self, generation: u32) -> Scope<'_> {
        Scope {
            store: self,
            generation,
        }
    }

    pub(crate) fn scope(&self) -> Result<Scope<'_>, RelayError> {
        let state = self.lock();
        state.profile.as_ref().ok_or(RelayError::NoProfile)?;
        Ok(self.scope_at(state.generation))
    }

    pub(crate) fn expected_scope(&self, expected_generation: u32) -> Result<Scope<'_>, RelayError> {
        let state = self.lock();
        state.require_generation(expected_generation)?;
        Ok(self.scope_at(state.generation))
    }

    pub(crate) fn start_flow(&self, expected_generation: u32) -> Result<Scope<'_>, RelayError> {
        let mut state = self.lock();
        state.require_generation(expected_generation)?;
        if state.confirmation.is_none()
            && let Some(persistence) = &self.persistence
            && let Some(profile) = &state.profile
        {
            state.confirmation = Some(persistence.confirmation(profile)?);
        }
        state.reset();
        Ok(self.scope_at(state.generation))
    }

    pub(crate) fn reset_flow(&self, expected_generation: u32) -> Result<Scope<'_>, RelayError> {
        let mut state = self.lock();
        state.require_generation(expected_generation)?;
        state.reset();
        Ok(self.scope_at(state.generation))
    }

    fn verify_credential(&self, state: &mut State) -> Result<(), RelayError> {
        if let (Some(persistence), Some(profile), Some(record)) =
            (&self.persistence, &state.profile, &state.credential)
            && let Err(error) = persistence.verify(profile, record)
        {
            state.reset();
            return Err(error);
        }
        Ok(())
    }
}

impl State {
    fn require_generation(&self, expected: u32) -> Result<(), RelayError> {
        if self.generation != expected {
            return Err(RelayError::Stale);
        }
        self.profile.as_ref().ok_or(RelayError::NoProfile)?;
        Ok(())
    }

    fn reset(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.device = None;
        self.authorized = None;
        self.attachment = None;
        self.credential = None;
        self.cache = None;
    }
}

impl Scope<'_> {
    pub(crate) fn generation(&self) -> u32 {
        self.generation
    }

    fn access_generation<T>(
        &self,
        apply: impl FnOnce(&mut State) -> Result<T, RelayError>,
    ) -> Result<T, RelayError> {
        let mut state = self.store.lock();
        if state.generation != self.generation {
            return Err(RelayError::Stale);
        }
        apply(&mut state)
    }

    pub(crate) fn access<T>(
        &self,
        apply: impl FnOnce(&mut State) -> Result<T, RelayError>,
    ) -> Result<T, RelayError> {
        self.access_generation(|state| {
            if let (Some(persistence), Some(profile), Some(record)) = (
                &self.store.persistence,
                state.profile.clone(),
                state.credential.clone(),
            ) {
                match persistence.with_verified(&profile, &record, || apply(state)) {
                    Ok(result) => result,
                    Err(error) => {
                        state.reset();
                        Err(error)
                    }
                }
            } else {
                apply(state)
            }
        })
    }

    pub(crate) fn refuse<T>(&self, error: RelayError) -> Result<T, RelayError> {
        self.access(|state| {
            state.reset();
            Err(error)
        })
    }

    pub(crate) fn check(&self) -> Result<(), RelayError> {
        self.access(|_| Ok(()))
    }

    pub(crate) fn publish<T>(
        &self,
        apply: impl FnOnce(&mut State) -> Result<T, RelayError>,
    ) -> Result<Scoped<T>, RelayError> {
        self.access(|state| {
            Ok(Scoped {
                generation: self.generation,
                value: apply(state)?,
            })
        })
    }

    pub(crate) fn scoped<T>(&self, value: T) -> Result<Scoped<T>, RelayError> {
        self.publish(|_| Ok(value))
    }
}

fn connection(record: &AttachmentRecord) -> RelayConnection {
    RelayConnection {
        account: GitHubAccount {
            login: record.account_login.clone(),
        },
        repository: RelayRepository {
            full_name: record.repo_full_name.clone(),
        },
    }
}
