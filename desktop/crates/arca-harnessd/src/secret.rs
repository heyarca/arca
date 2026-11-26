//! Keychain-backed secrets of the daemon. The caller secret authenticates local callers
//! (the desktop app) over the loopback API; the T3 secret authenticates the daemon against
//! the orchestrator. Neither secret ever appears in logs, errors or Debug output.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

use crate::Error;

pub const CALLER_SECRET_SERVICE: &str = "com.thezone.arca.harnessd";
pub const T3_SECRET_SERVICE: &str = "com.thezone.arca.harnessd.t3";

const RANDOM_SECRET_BYTES: usize = 32;

/// A secret value with a redacted Debug implementation.
#[derive(Clone, PartialEq, Eq)]
pub struct CallerSecret(String);

impl CallerSecret {
    pub fn new(value: String) -> Self {
        Self(value)
    }

    pub fn expose(&self) -> &str {
        &self.0
    }

    pub fn generate() -> Result<Self, Error> {
        let mut bytes = [0u8; RANDOM_SECRET_BYTES];
        getrandom::getrandom(&mut bytes).map_err(|error| {
            Error::SecretSource(format!("random secret generation failed: {error}"))
        })?;
        Ok(Self(URL_SAFE_NO_PAD.encode(bytes)))
    }
}

impl std::fmt::Debug for CallerSecret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("CallerSecret([redacted])")
    }
}

/// Reads the caller secret for `user_id`, creating a random 32-byte base64url value when
/// the Keychain item does not exist yet.
#[cfg(target_os = "macos")]
pub fn load_or_create_caller_secret(user_id: &str) -> Result<CallerSecret, Error> {
    load_or_create_keychain_secret(CALLER_SECRET_SERVICE, user_id)
}

#[cfg(not(target_os = "macos"))]
pub fn load_or_create_caller_secret(_user_id: &str) -> Result<CallerSecret, Error> {
    Err(Error::SecretSource(
        "the caller secret is stored in the macOS Keychain; this platform has no store".into(),
    ))
}

/// Reads the T3 orchestrator secret for `user_id`, creating it when missing.
#[cfg(target_os = "macos")]
pub fn load_or_create_t3_secret(user_id: &str) -> Result<CallerSecret, Error> {
    load_or_create_keychain_secret(T3_SECRET_SERVICE, user_id)
}

#[cfg(not(target_os = "macos"))]
pub fn load_or_create_t3_secret(_user_id: &str) -> Result<CallerSecret, Error> {
    Err(Error::SecretSource(
        "the t3 secret is stored in the macOS Keychain; this platform has no store".into(),
    ))
}

#[cfg(target_os = "macos")]
fn load_or_create_keychain_secret(
    service: &'static str,
    user_id: &str,
) -> Result<CallerSecret, Error> {
    let entry = keyring::Entry::new(service, user_id)
        .map_err(|error| Error::SecretSource(format!("keychain entry failed: {error}")))?;
    match entry.get_password() {
        Ok(secret) => Ok(CallerSecret::new(secret)),
        Err(keyring::Error::NoEntry) => {
            let secret = CallerSecret::generate()?;
            entry
                .set_password(secret.expose())
                .map_err(|error| Error::SecretSource(format!("keychain write failed: {error}")))?;
            Ok(secret)
        }
        Err(error) => Err(Error::SecretSource(format!(
            "keychain read failed: {error}"
        ))),
    }
}
