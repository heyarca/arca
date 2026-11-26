use std::{
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

use arca_core::{
    secrets::SecretStore,
    transport::{HttpTransport, ReqwestTransport},
};

use crate::{
    AttachmentRecord, AttachmentStore, GitHubAccount, GitHubEndpoints, MeetingSummary,
    RelayConnection, RelayError, RelayRepository, Scoped,
    device::DeviceFlow,
    github::{GitHub, User, valid_repo},
};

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
    pub(crate) cache: Option<MeetingCache>,
}

#[derive(Clone)]
pub(crate) struct Authorized {
    pub(crate) account: User,
    pub(crate) token: String,
}

pub(crate) struct MeetingCache {
    pub(crate) revision: Option<String>,
    pub(crate) meetings: Vec<MeetingSummary>,
}

#[derive(Clone, Copy)]
pub(crate) struct Scope<'a> {
    store: &'a RelayStore,
    generation: u32,
}

struct Persistence {
    secrets: Box<dyn SecretStore>,
    attachments: Box<dyn AttachmentStore>,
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
            state.profile = profile;
        }
        state.generation
    }

    pub fn generation(&self) -> u32 {
        self.lock().generation
    }

    pub fn disconnect(&self) -> Result<u32, RelayError> {
        let mut state = self.lock();
        state.reset();
        if let (Some(persistence), Some(profile)) = (&self.persistence, &state.profile) {
            let secret = persistence.secrets.delete(&secret_key(profile));
            let attachment = persistence.attachments.delete(profile);
            secret.map_err(|_| RelayError::Persistence)?;
            attachment?;
        }
        Ok(state.generation)
    }

    pub async fn restore_connection(&self) -> Result<Scoped<Option<RelayConnection>>, RelayError> {
        let scope = self.reset_flow()?;
        let saved = scope.access(|state| {
            let Some(persistence) = &self.persistence else {
                return Ok(None);
            };
            let profile = state.profile.as_deref().ok_or(RelayError::NoProfile)?;
            let Some(record) = persistence.attachments.load(profile)? else {
                return Ok(None);
            };
            let token = persistence
                .secrets
                .get(&secret_key(profile))
                .map_err(|_| RelayError::Persistence)?
                .filter(|token| !token.is_empty())
                .ok_or(RelayError::InvalidToken)?;
            Ok(Some((record, token)))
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
        expected_login: &str,
        full_name: &str,
    ) -> Result<Scoped<RelayConnection>, RelayError> {
        if !valid_repo(full_name) {
            return Err(RelayError::RepositoryUnavailable);
        }
        let (scope, auth) = {
            let mut state = self.lock();
            let auth = state.authorized.clone().ok_or(RelayError::InvalidToken)?;
            if !auth.account.login.eq_ignore_ascii_case(expected_login) {
                return Err(RelayError::WrongAccount);
            }
            state.reset();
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
            account_login: user.login,
            account_id: user.id,
            repo_full_name: repo.full_name,
            repo_id: repo.id,
            attached_at_unix_seconds: SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs(),
        };
        scope.publish(|state| {
            if let Some(persistence) = &self.persistence {
                let profile = state.profile.as_deref().ok_or(RelayError::NoProfile)?;
                persistence
                    .secrets
                    .set(&secret_key(profile), &auth.token)
                    .map_err(|_| RelayError::Persistence)?;
                persistence.attachments.save(profile, &record)?;
            }
            let result = connection(&record);
            state.attachment = Some(record);
            Ok(result)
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

    pub(crate) fn reset_flow(&self) -> Result<Scope<'_>, RelayError> {
        let mut state = self.lock();
        state.profile.as_ref().ok_or(RelayError::NoProfile)?;
        state.reset();
        Ok(self.scope_at(state.generation))
    }
}

impl State {
    fn reset(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.device = None;
        self.authorized = None;
        self.attachment = None;
        self.cache = None;
    }
}

impl Scope<'_> {
    pub(crate) fn access<T>(
        &self,
        apply: impl FnOnce(&mut State) -> Result<T, RelayError>,
    ) -> Result<T, RelayError> {
        let mut state = self.store.lock();
        if state.generation != self.generation {
            return Err(RelayError::Stale);
        }
        apply(&mut state)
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

fn secret_key(profile: &str) -> String {
    format!("github-relay:{profile}")
}
