//! Secrets of the daemon. The caller secret authenticates callers of the loopback tcp
//! endpoint; the T3 secret authenticates the daemon against the orchestrator. Local
//! callers on the Unix socket authenticate through the peer check, not a secret.
//! Secrets never appear in logs, errors or Debug output.

use std::io::Read;
use std::os::unix::fs::{MetadataExt, OpenOptionsExt, PermissionsExt};
use std::path::Path;

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;

use crate::Error;

/// The smallest accepted caller secret after trimming, in bytes.
const MIN_CALLER_SECRET_BYTES: usize = 32;

pub const CALLER_SECRET_SERVICE: &str = "com.thezone.arca.harnessd.caller";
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

/// The caller secret of the tcp endpoint: the trimmed content of
/// `auth.callerSecretFile` when configured, otherwise the Keychain item (service
/// `com.thezone.arca.harnessd.caller`, account = user id), created as 32 random bytes
/// encoded as base64url when missing.
pub fn load_caller_secret(file: Option<&Path>, user_id: &str) -> Result<CallerSecret, Error> {
    match file {
        Some(path) => load_caller_secret_file(path),
        None => load_or_create_caller_secret(user_id),
    }
}

/// Reads the secret file through an owned descriptor: the final component is opened
/// with O_NOFOLLOW and the owner, mode and type checks run with fstat on that
/// descriptor, so a file swapped behind the path cannot change what is read. The
/// trimmed content must be at least 32 bytes.
fn load_caller_secret_file(path: &Path) -> Result<CallerSecret, Error> {
    let file = std::fs::OpenOptions::new()
        .read(true)
        .custom_flags(libc::O_NOFOLLOW)
        .open(path)
        .map_err(|error| {
            if error.raw_os_error() == Some(libc::ELOOP) {
                Error::Config(format!(
                    "{} is a symlink; the caller secret file must not be a symlink",
                    path.display()
                ))
            } else {
                Error::Config(format!(
                    "cannot read the caller secret file {}: {error}",
                    path.display()
                ))
            }
        })?;
    let meta = file
        .metadata()
        .map_err(|error| Error::Config(format!("cannot stat {}: {error}", path.display())))?;
    if !meta.is_file() {
        return Err(Error::Config(format!(
            "{} exists and is not a regular file",
            path.display()
        )));
    }
    let uid = unsafe { libc::geteuid() };
    if meta.uid() != uid {
        return Err(Error::Config(format!(
            "{} is owned by uid {}, not by the running user {uid}",
            path.display(),
            meta.uid()
        )));
    }
    let mode = meta.permissions().mode() & 0o777;
    if mode != 0o600 {
        return Err(Error::Config(format!(
            "{} has mode {:o}; the caller secret file must have mode 600",
            path.display(),
            mode
        )));
    }
    let mut raw = String::new();
    (&file).read_to_string(&mut raw).map_err(|error| {
        Error::Config(format!(
            "cannot read the caller secret file {}: {error}",
            path.display()
        ))
    })?;
    let secret = raw.trim();
    if secret.as_bytes().len() < MIN_CALLER_SECRET_BYTES {
        return Err(Error::Config(format!(
            "the caller secret file {} must hold at least {MIN_CALLER_SECRET_BYTES} bytes after trimming",
            path.display()
        )));
    }
    Ok(CallerSecret::new(secret.to_owned()))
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
