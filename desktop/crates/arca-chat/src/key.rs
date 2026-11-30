//! The user's model API key: a provisioned 0600 secret file under `~/.arca`
//! (the same shape as the harnessd provisioned secrets) or the login Keychain.
//! A missing source reads as "not configured"; a broken source is an error.
//! Key values never enter errors or Debug output.

use std::io::Read;
use std::path::Path;

use arca_core::secrets::SecretStore;
use thiserror::Error;

/// The smallest accepted key after trimming, in bytes. API keys are far longer;
/// this only rejects empty or padded junk.
const MIN_KEY_BYTES: usize = 16;

#[derive(Clone, PartialEq, Eq)]
pub struct ApiKey(String);

impl ApiKey {
    pub fn expose(&self) -> &str {
        &self.0
    }

    pub(crate) fn parse(raw: &str) -> Option<Self> {
        let trimmed = raw.trim();
        (trimmed.len() >= MIN_KEY_BYTES).then(|| Self(trimmed.to_owned()))
    }
}

impl std::fmt::Debug for ApiKey {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.write_str("ApiKey([redacted])")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum KeyError {
    #[error("The model API key source could not be read.")]
    Source,
}

/// Reads a provisioned key file through an owned descriptor: the final component
/// is opened with `O_NOFOLLOW` and the type and mode checks run with fstat on that
/// descriptor, so a file swapped behind the path cannot change what is read.
/// A missing file is `Ok(None)`.
pub fn from_secret_file(path: &Path) -> Result<Option<ApiKey>, KeyError> {
    let file = match open_secret_file(path) {
        Ok(file) => file,
        Err(_) if !path.exists() => return Ok(None),
        Err(_) => return Err(KeyError::Source),
    };
    let meta = file.metadata().map_err(|_| KeyError::Source)?;
    if !meta.is_file() {
        return Err(KeyError::Source);
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        // A 0600 file is readable only by its owner (or root), so the mode check
        // also pins who wrote the key.
        if meta.permissions().mode() & 0o777 != 0o600 {
            return Err(KeyError::Source);
        }
    }
    let mut raw = String::new();
    (&file)
        .read_to_string(&mut raw)
        .map_err(|_| KeyError::Source)?;
    ApiKey::parse(&raw).map(Some).ok_or(KeyError::Source)
}

fn open_secret_file(path: &Path) -> std::io::Result<std::fs::File> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        return std::fs::OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NOFOLLOW)
            .open(path);
    }
    #[cfg(not(unix))]
    {
        std::fs::OpenOptions::new().read(true).open(path)
    }
}

/// Reads a key from the native secret store. A missing entry is `Ok(None)`.
pub fn from_store(store: &dyn SecretStore, account: &str) -> Result<Option<ApiKey>, KeyError> {
    match store.get(account) {
        Ok(Some(raw)) => ApiKey::parse(&raw).map(Some).ok_or(KeyError::Source),
        Ok(None) => Ok(None),
        Err(_) => Err(KeyError::Source),
    }
}
