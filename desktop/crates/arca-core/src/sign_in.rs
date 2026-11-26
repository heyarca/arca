use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use url::Url;

use crate::{
    arca::{AccountIdentity, ArcaError, ArcaServerClient},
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
        todo!()
    }

    /// Restores a saved linked device by asking Arca who owns it. Never mints a token.
    pub async fn restore(&self) -> Result<SignInState, ArcaError> {
        todo!()
    }

    /// Returns the URL to open natively, or `None` if this attempt is no longer current.
    pub async fn start(&self) -> Result<Option<Url>, ArcaError> {
        todo!()
    }

    /// Runs at most one automatic status check. The shell schedules calls at `POLL_INTERVAL`.
    pub async fn poll(&self) -> Result<SignInState, ArcaError> {
        todo!()
    }

    /// Checks now without extending the sign-in deadline.
    pub async fn check_again(&self) -> Result<SignInState, ArcaError> {
        todo!()
    }

    pub fn cancel(&self) -> SignInState {
        todo!()
    }
}

#[derive(Default)]
struct Inner;
