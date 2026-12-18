use std::{
    collections::HashMap,
    sync::{
        Arc, LazyLock, Mutex, MutexGuard, Weak,
        atomic::{AtomicU64, Ordering},
    },
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use tokio::sync::OwnedMutexGuard;

use crate::{
    arca::{
        AccountIdentity, ArcaError, ArcaServerClient, BrowserSignInUrl, DeviceCredential,
        DeviceStatus,
    },
    secrets::{SecretStore, SecretStoreError},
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
    Saving,
    Linked { identity: AccountIdentity },
    Cancelled,
    Expired,
}

/// One controller per native local profile. Use a stable profile ID, not an Arca user ID.
pub struct SignIn {
    client: Arc<dyn ArcaServerClient>,
    secrets: Arc<dyn SecretStore>,
    account: String,
    slot: Arc<DeviceSlot>,
    slot_generation: u64,
    lifetime: Duration,
    inner: Arc<Mutex<Inner>>,
}

impl SignIn {
    pub fn new(
        profile_id: &str,
        client: Arc<dyn ArcaServerClient>,
        secrets: Arc<dyn SecretStore>,
    ) -> Self {
        Self::with_lifetime(profile_id, client, secrets, SIGN_IN_LIFETIME)
    }

    pub fn with_lifetime(
        profile_id: &str,
        client: Arc<dyn ArcaServerClient>,
        secrets: Arc<dyn SecretStore>,
        lifetime: Duration,
    ) -> Self {
        let account = format!(
            "arca-device:{}:{profile_id}:{}",
            profile_id.len(),
            client.credential_scope()
        );
        static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);
        Self {
            client,
            secrets,
            slot: device_slot(&account),
            slot_generation: NEXT_GENERATION.fetch_add(1, Ordering::Relaxed),
            account,
            lifetime,
            inner: Arc::default(),
        }
    }

    pub fn state(&self) -> SignInState {
        lock_current(&self.inner).phase.view()
    }

    /// Reads the owner bound to this local profile, not the current server claim.
    /// Native cleanup can use it after an account change without accessing the device proof.
    pub async fn stored_owner(&self) -> Result<Option<StoredOwner>, ArcaError> {
        Ok(self.stored_device().await?.map(|record| record.owner))
    }

    /// The stored device credential for this local profile, for native clients that
    /// authenticate other Arca Cloud routes with it. None while the profile is retired
    /// or another runtime took over the credential slot.
    pub async fn stored_credential(&self) -> Result<Option<DeviceCredential>, ArcaError> {
        let stored = self.stored_device().await?;
        match stored {
            // Re-parse so a corrupt stored token surfaces as InvalidCredential, not None.
            Some(record) => DeviceCredential::parse(record.token).map(Some),
            None => Ok(None),
        }
    }

    async fn stored_device(&self) -> Result<Option<StoredDevice>, ArcaError> {
        let active = self.slot.lock().await;
        let is_retired = || {
            matches!(
                lock_current(&self.inner).phase,
                Phase::Inactive | Phase::InactiveSaving | Phase::SigningOut | Phase::SignedOut
            )
        };
        if *active > self.slot_generation || is_retired() {
            return Ok(None);
        }
        let stored = self.read_stored_device().await;
        if is_retired() {
            return Ok(None);
        }
        stored
    }

    /// Revalidates the saved owner via /me, including when this runtime was already linked.
    /// A different owner must use a different local profile; no attempt can silently rebind it.
    pub async fn restore(&self) -> Result<SignInState, ArcaError> {
        let Some(operation) = self.begin(true) else {
            return Ok(self.state());
        };
        let result = self.restore_device(&operation).await;
        let mut inner = lock_current(&self.inner);
        if !inner.is_starting(operation.generation) {
            return Ok(inner.phase.view());
        }
        inner.phase = Phase::Idle;
        if let Some(identity) = result? {
            inner.phase = Phase::Linked(identity);
        }
        Ok(inner.phase.view())
    }

    async fn restore_device(
        &self,
        operation: &InFlight<'_>,
    ) -> Result<Option<AccountIdentity>, ArcaError> {
        let Some(record) = self.load_device(operation).await? else {
            return Ok(None);
        };
        if !lock_current(&self.inner).is_starting(operation.generation) {
            return Ok(None);
        }
        let credential = DeviceCredential::parse(record.token)?;
        match self.client.device_status(&credential).await? {
            DeviceStatus::Unlinked => Ok(None),
            DeviceStatus::Linked { identity } if record.owner.matches(&identity) => {
                Ok(Some(identity))
            }
            DeviceStatus::Linked { .. } => Err(ArcaError::AccountChanged),
        }
    }

    /// Returns the native-only URL, or `None` if an attempt is active or was canceled.
    pub async fn start(&self) -> Result<Option<BrowserSignInUrl>, ArcaError> {
        let Some(operation) = self.begin(false) else {
            return Ok(None);
        };
        let result = self.mint_for_profile(&operation).await;
        let mut inner = lock_current(&self.inner);
        if !inner.is_starting(operation.generation) {
            return Ok(None);
        }
        inner.phase = Phase::Idle;
        let Some((credential, url, bound_owner)) = result? else {
            return Ok(None);
        };
        let now = Instant::now();
        inner.phase = Phase::Pending(Attempt {
            credential,
            bound_owner,
            deadline: now + self.lifetime,
            next_poll: now,
            polling: false,
        });
        Ok(Some(url))
    }

    async fn mint_for_profile(
        &self,
        operation: &InFlight<'_>,
    ) -> Result<Option<(DeviceCredential, BrowserSignInUrl, Option<StoredOwner>)>, ArcaError> {
        self.client.check_browser_origin()?;
        let bound_owner = self
            .load_device(operation)
            .await?
            .map(|record| record.owner);
        if !lock_current(&self.inner).is_starting(operation.generation) {
            return Ok(None);
        }
        // The browser callback may outlive the attempt. Never persist an unfinished token.
        let credential = self.client.mint_device().await?;
        let url = self.client.browser_sign_in_url(&credential)?;
        Ok(Some((credential, url, bound_owner)))
    }

    async fn load_device(
        &self,
        operation: &InFlight<'_>,
    ) -> Result<Option<StoredDevice>, ArcaError> {
        let mut active = self.slot.lock().await;
        {
            let mut inner = lock_current(&self.inner);
            if !inner.is_starting(operation.generation) {
                return Ok(None);
            }
            if *active > self.slot_generation {
                inner.phase = Phase::Inactive;
                return Ok(None);
            }
            *active = self.slot_generation;
        }
        self.read_stored_device().await
    }

    async fn read_stored_device(&self) -> Result<Option<StoredDevice>, ArcaError> {
        let (secrets, account) = (Arc::clone(&self.secrets), self.account.clone());
        let stored = tokio::task::spawn_blocking(move || secrets.get(&account))
            .await
            .map_err(|_| SecretStoreError::Unavailable)??;
        decode_device(stored)
    }

    /// Runs at most one automatic status check. The shell schedules calls at `POLL_INTERVAL`.
    pub async fn poll(&self) -> Result<SignInState, ArcaError> {
        self.check(false).await
    }

    /// Checks now without extending the sign-in deadline.
    pub async fn check_again(&self) -> Result<SignInState, ArcaError> {
        self.check(true).await
    }

    /// Stops waiting in this app. There is no server API to revoke an abandoned device.
    /// After verification enters `Saving`, the write is committed to this profile only.
    pub fn cancel(&self) -> SignInState {
        let mut inner = lock_current(&self.inner);
        if matches!(inner.phase, Phase::Starting | Phase::Pending(_)) {
            inner.phase = Phase::Cancelled;
        }
        inner.phase.view()
    }

    /// Retires an outgoing controller so no pending result can publish after a profile switch.
    /// A write already in `Saving` can finish; reopening this profile waits for it.
    pub fn deactivate(&self) {
        let mut inner = lock_current(&self.inner);
        inner.phase = if inner.phase.is_saving() {
            Phase::InactiveSaving
        } else {
            Phase::Inactive
        };
    }

    /// Retires this controller before deleting its local credential. A verified save
    /// already in progress wins; retry after it finishes. This does not revoke on the server.
    pub async fn sign_out(&self) -> Result<(), ArcaError> {
        if !lock_current(&self.inner).phase.may_sign_out()? {
            return Ok(());
        }
        let write = Arc::clone(&self.slot).lock_owned().await;
        {
            let mut inner = lock_current(&self.inner);
            if !inner.phase.may_sign_out()? {
                return Ok(());
            }
            if *write != self.slot_generation {
                inner.phase = Phase::Inactive;
                return Ok(());
            }
            inner.phase = Phase::SigningOut;
        }
        let (inner, secrets, account) = (
            Arc::clone(&self.inner),
            Arc::clone(&self.secrets),
            self.account.clone(),
        );
        // Reserve the slot before detaching so replacement reads cannot overtake deletion.
        tokio::spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                let result = secrets.delete(&account);
                (write, result)
            })
            .await;
            let (_write, result) = match result {
                Ok((write, result)) => (Some(write), result),
                Err(_) => (None, Err(SecretStoreError::Unavailable)),
            };
            let mut inner = lock_current(&inner);
            if matches!(inner.phase, Phase::SigningOut) {
                inner.phase = if result.is_ok() {
                    Phase::SignedOut
                } else {
                    Phase::SignOutFailed
                };
            }
            result
        })
        .await
        .unwrap_or(Err(SecretStoreError::Unavailable))?;
        Ok(())
    }

    fn begin(&self, refreshing: bool) -> Option<InFlight<'_>> {
        let mut inner = lock_current(&self.inner);
        if matches!(inner.phase, Phase::Idle | Phase::Cancelled | Phase::Expired)
            || (refreshing && matches!(inner.phase, Phase::Linked(_)))
        {
            inner.generation += 1;
            inner.phase = Phase::Starting;
            Some(InFlight::new(
                &self.inner,
                inner.generation,
                Operation::Start,
            ))
        } else {
            None
        }
    }

    async fn check(&self, manual: bool) -> Result<SignInState, ArcaError> {
        let (mut operation, credential) = {
            let mut inner = lock_current(&self.inner);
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
            (
                InFlight::new(&self.inner, generation, Operation::Poll),
                attempt.credential.clone(),
            )
        };
        let result = self.client.device_status(&credential).await;
        let write = if matches!(result, Ok(DeviceStatus::Linked { .. })) {
            Some(Arc::clone(&self.slot).lock_owned().await)
        } else {
            None
        };
        let (attempt, identity) = {
            let mut inner = lock_current(&self.inner);
            operation.armed = false;
            if operation.generation != inner.generation {
                return Ok(inner.phase.view());
            }
            let Phase::Pending(attempt) = &mut inner.phase else {
                return Ok(inner.phase.view());
            };
            attempt.polling = false;
            let DeviceStatus::Linked { identity } = result? else {
                return Ok(SignInState::Waiting);
            };
            if **write
                .as_ref()
                .expect("Linked status reserved the credential slot")
                != self.slot_generation
            {
                inner.phase = Phase::Inactive;
                return Ok(SignInState::Cancelled);
            }
            if attempt
                .bound_owner
                .as_ref()
                .is_some_and(|owner| !owner.matches(&identity))
            {
                inner.phase = Phase::Idle;
                return Err(ArcaError::AccountChanged);
            }
            let Phase::Pending(attempt) = std::mem::replace(&mut inner.phase, Phase::Saving) else {
                unreachable!("Pending attempt checked under the same lock");
            };
            (attempt, identity)
        };
        let write = write.expect("Linked status reserved the credential slot");
        self.save_verified(operation.generation, attempt, identity, write)
            .await
    }

    async fn save_verified(
        &self,
        generation: u64,
        attempt: Attempt,
        identity: AccountIdentity,
        write: OwnedMutexGuard<u64>,
    ) -> Result<SignInState, ArcaError> {
        let record = StoredDevice {
            token: attempt.credential.token().to_owned(),
            owner: StoredOwner::from(&identity),
        };
        let (inner, secrets, account) = (
            Arc::clone(&self.inner),
            Arc::clone(&self.secrets),
            self.account.clone(),
        );
        // Once saving starts, finalization must happen even if the invoking task is dropped.
        tokio::spawn(async move {
            let result = tokio::task::spawn_blocking(move || {
                let result = (|| {
                    if let Some(saved) = decode_device(secrets.get(&account)?)?
                        && saved.owner != record.owner
                    {
                        return Err(ArcaError::AccountChanged);
                    }
                    let value = serde_json::to_string(&record)
                        .map_err(|_| SecretStoreError::Unavailable)?;
                    secrets.set(&account, &value)?;
                    Ok(())
                })();
                (write, result)
            })
            .await;
            let (_write, result) = match result {
                Ok((write, result)) => (Some(write), result),
                Err(_) => (None, Err(SecretStoreError::Unavailable.into())),
            };
            let mut inner = lock_current(&inner);
            if inner.generation != generation {
                return Ok(inner.phase.view());
            }
            if matches!(inner.phase, Phase::InactiveSaving) {
                inner.phase = Phase::Inactive;
            }
            if !matches!(inner.phase, Phase::Saving) {
                return Ok(inner.phase.view());
            }
            if let Err(error) = result {
                inner.phase = if error == ArcaError::AccountChanged {
                    Phase::Idle
                } else {
                    Phase::Pending(attempt)
                };
                inner.expire();
                return Err(error);
            }
            inner.phase = Phase::Linked(identity);
            Ok(inner.phase.view())
        })
        .await
        .map_err(|_| SecretStoreError::Unavailable)?
    }
}

// Reserve the slot before entering Saving. The blocking task holds it until the
// write finishes, even if the controller is retired or the caller is dropped.
type DeviceSlot = tokio::sync::Mutex<u64>;

fn device_slot(account: &str) -> Arc<DeviceSlot> {
    static SLOTS: LazyLock<Mutex<HashMap<String, Weak<DeviceSlot>>>> =
        LazyLock::new(Mutex::default);
    let mut slots = SLOTS.lock().expect("Device slot registry lock poisoned");
    if let Some(slot) = slots.get(account).and_then(Weak::upgrade) {
        return slot;
    }
    slots.retain(|_, slot| slot.strong_count() > 0);
    let slot = Arc::new(DeviceSlot::default());
    slots.insert(account.to_owned(), Arc::downgrade(&slot));
    slot
}

fn decode_device(value: Option<String>) -> Result<Option<StoredDevice>, ArcaError> {
    value
        .map(|value| serde_json::from_str(&value).map_err(|_| ArcaError::InvalidCredential))
        .transpose()
}

fn lock_current(inner: &Mutex<Inner>) -> MutexGuard<'_, Inner> {
    let mut inner = inner.lock().expect("Sign-in state lock poisoned");
    inner.expire();
    inner
}

struct InFlight<'a> {
    inner: &'a Mutex<Inner>,
    generation: u64,
    operation: Operation,
    armed: bool,
}

enum Operation {
    Start,
    Poll,
}

impl<'a> InFlight<'a> {
    fn new(inner: &'a Mutex<Inner>, generation: u64, operation: Operation) -> Self {
        Self {
            inner,
            generation,
            operation,
            armed: true,
        }
    }
}

impl Drop for InFlight<'_> {
    fn drop(&mut self) {
        if !self.armed {
            return;
        }
        let mut inner = lock_current(self.inner);
        if inner.generation != self.generation {
            return;
        }
        match (&self.operation, &mut inner.phase) {
            (Operation::Start, Phase::Starting) => inner.phase = Phase::Idle,
            (Operation::Poll, Phase::Pending(attempt)) => {
                attempt.polling = false;
                attempt.next_poll = Instant::now();
            }
            _ => {}
        }
    }
}

#[derive(Default)]
struct Inner {
    generation: u64,
    phase: Phase,
}

impl Inner {
    fn is_starting(&self, generation: u64) -> bool {
        self.generation == generation && matches!(self.phase, Phase::Starting)
    }

    fn expire(&mut self) {
        if let Phase::Pending(attempt) = &self.phase
            && Instant::now() >= attempt.deadline
        {
            self.phase = Phase::Expired;
        }
    }
}

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    Starting,
    Pending(Attempt),
    Saving,
    Linked(AccountIdentity),
    Cancelled,
    Expired,
    Inactive,
    InactiveSaving,
    SigningOut,
    SignOutFailed,
    SignedOut,
}

impl Phase {
    fn is_saving(&self) -> bool {
        matches!(self, Self::Saving | Self::InactiveSaving)
    }

    fn may_sign_out(&self) -> Result<bool, ArcaError> {
        if self.is_saving() {
            return Err(ArcaError::SignOutWhileSaving);
        }
        Ok(!matches!(self, Self::Inactive | Self::SignedOut))
    }

    fn view(&self) -> SignInState {
        match self {
            Self::Idle => SignInState::Idle,
            Self::Starting => SignInState::Starting,
            Self::Pending(_) => SignInState::Waiting,
            Self::Saving => SignInState::Saving,
            Self::Linked(identity) => SignInState::Linked {
                identity: identity.clone(),
            },
            Self::Cancelled
            | Self::Inactive
            | Self::InactiveSaving
            | Self::SigningOut
            | Self::SignOutFailed
            | Self::SignedOut => SignInState::Cancelled,
            Self::Expired => SignInState::Expired,
        }
    }
}

struct Attempt {
    credential: DeviceCredential,
    bound_owner: Option<StoredOwner>,
    deadline: Instant,
    next_poll: Instant,
    polling: bool,
}

#[derive(Serialize, Deserialize)]
struct StoredDevice {
    token: String,
    owner: StoredOwner,
}

/// Native-only identifiers for the account previously bound to a local profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StoredOwner {
    pub user_id: String,
    pub organization_id: String,
}

impl StoredOwner {
    fn from(identity: &AccountIdentity) -> Self {
        Self {
            user_id: identity.user_id.clone(),
            organization_id: identity.organization_id.clone(),
        }
    }

    fn matches(&self, identity: &AccountIdentity) -> bool {
        self.user_id == identity.user_id && self.organization_id == identity.organization_id
    }
}
