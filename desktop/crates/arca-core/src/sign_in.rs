use std::{
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use url::Url;

use crate::{
    arca::{AccountIdentity, ArcaError, ArcaServerClient, DeviceCredential, DeviceStatus},
    secrets::SecretStore,
};

/// Matches the Google sign-in state cookie lifetime on the Arca server.
pub const SIGN_IN_LIFETIME: Duration = Duration::from_secs(5 * 60);
pub const POLL_INTERVAL: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "status", rename_all = "camelCase")]
pub enum SignInState {
    Idle,
    Starting,
    Waiting,
    Linked { identity: AccountIdentity },
    Cancelled,
    Expired,
}

pub struct SignIn {
    client: Arc<dyn ArcaServerClient>,
    secrets: Arc<dyn SecretStore>,
    lifetime: Duration,
    inner: Mutex<Inner>,
}

impl SignIn {
    pub fn new(client: Arc<dyn ArcaServerClient>, secrets: Arc<dyn SecretStore>) -> Self {
        Self::with_lifetime(client, secrets, SIGN_IN_LIFETIME)
    }

    pub fn with_lifetime(
        client: Arc<dyn ArcaServerClient>,
        secrets: Arc<dyn SecretStore>,
        lifetime: Duration,
    ) -> Self {
        Self {
            client,
            secrets,
            lifetime,
            inner: Mutex::new(Inner::default()),
        }
    }

    pub fn state(&self) -> SignInState {
        self.inner().phase.view()
    }

    /// Restores a saved linked device by asking Arca who owns it. Never mints a token.
    pub async fn restore(&self) -> Result<SignInState, ArcaError> {
        let generation = self.inner().begin();
        let Some(generation) = generation else {
            return Ok(self.state());
        };
        let result = self.restore_device().await;
        let mut inner = self.inner();
        if !inner.is_starting(generation) {
            return Ok(inner.phase.view());
        }
        inner.phase = Phase::Idle;
        if let Some(DeviceStatus::Linked { identity }) = result? {
            inner.phase = Phase::Linked(identity);
        }
        Ok(inner.phase.view())
    }

    async fn restore_device(&self) -> Result<Option<DeviceStatus>, ArcaError> {
        let Some(token) = self.secrets.get(&self.device_account())? else {
            return Ok(None);
        };
        let credential = DeviceCredential::parse(token)?;
        self.client.device_status(&credential).await.map(Some)
    }

    /// Returns the native-only URL, or `None` if an attempt is active or was canceled.
    pub async fn start(&self) -> Result<Option<Url>, ArcaError> {
        let Some(generation) = self.inner().begin() else {
            return Ok(None);
        };
        // Keep an unfinished browser attempt off disk; its callback can outlive this app.
        let minted = self.client.mint_device().await;
        let mut inner = self.inner();
        if !inner.is_starting(generation) {
            return Ok(None);
        }
        inner.phase = Phase::Idle;
        let credential = minted?;
        let url = self.client.browser_sign_in_url(&credential);
        let now = Instant::now();
        inner.phase = Phase::Pending(Attempt {
            credential,
            deadline: now + self.lifetime,
            next_poll: now,
            polling: false,
        });
        Ok(Some(url))
    }

    /// Runs at most one automatic status check. The shell schedules calls at `POLL_INTERVAL`.
    pub async fn poll(&self) -> Result<SignInState, ArcaError> {
        self.check(false).await
    }

    /// Checks now without extending the sign-in deadline.
    pub async fn check_again(&self) -> Result<SignInState, ArcaError> {
        self.check(true).await
    }

    pub fn cancel(&self) -> SignInState {
        let mut inner = self.inner();
        if matches!(inner.phase, Phase::Starting | Phase::Pending(_)) {
            inner.phase = Phase::Cancelled;
        }
        inner.phase.view()
    }

    async fn check(&self, manual: bool) -> Result<SignInState, ArcaError> {
        let (generation, credential) = {
            let mut inner = self.inner();
            let generation = inner.generation;
            let Phase::Pending(attempt) = &mut inner.phase else {
                return Ok(inner.phase.view());
            };
            let now = Instant::now();
            if attempt.polling || (!manual && now < attempt.next_poll) {
                return Ok(SignInState::Waiting);
            }
            attempt.polling = true;
            attempt.next_poll = now + POLL_INTERVAL;
            (generation, attempt.credential.clone())
        };
        let result = self.client.device_status(&credential).await;
        let mut inner = self.inner();
        if generation == inner.generation
            && let Phase::Pending(attempt) = &mut inner.phase
        {
            attempt.polling = false;
            if let DeviceStatus::Linked { identity } = result? {
                self.secrets
                    .set(&self.device_account(), credential.token())?;
                inner.phase = Phase::Linked(identity);
            }
        }
        Ok(inner.phase.view())
    }

    fn inner(&self) -> std::sync::MutexGuard<'_, Inner> {
        let mut inner = self.inner.lock().expect("Sign-in state lock poisoned");
        if let Phase::Pending(attempt) = &inner.phase
            && Instant::now() >= attempt.deadline
        {
            inner.phase = Phase::Expired;
        }
        inner
    }

    fn device_account(&self) -> String {
        format!("arca-device:{}", self.client.credential_scope())
    }
}

#[derive(Default)]
struct Inner {
    generation: u64,
    phase: Phase,
}

impl Inner {
    fn begin(&mut self) -> Option<u64> {
        match self.phase {
            Phase::Idle | Phase::Cancelled | Phase::Expired => {
                self.generation += 1;
                self.phase = Phase::Starting;
                Some(self.generation)
            }
            _ => None,
        }
    }

    fn is_starting(&self, generation: u64) -> bool {
        self.generation == generation && matches!(self.phase, Phase::Starting)
    }
}

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Starting,
    Pending(Attempt),
    Linked(AccountIdentity),
    Cancelled,
    Expired,
}

impl Phase {
    fn view(&self) -> SignInState {
        match self {
            Self::Idle => SignInState::Idle,
            Self::Starting => SignInState::Starting,
            Self::Pending(_) => SignInState::Waiting,
            Self::Linked(identity) => SignInState::Linked {
                identity: identity.clone(),
            },
            Self::Cancelled => SignInState::Cancelled,
            Self::Expired => SignInState::Expired,
        }
    }
}

struct Attempt {
    credential: DeviceCredential,
    deadline: Instant,
    next_poll: Instant,
    polling: bool,
}
