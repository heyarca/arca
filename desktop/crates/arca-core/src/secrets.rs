use std::{collections::HashMap, sync::Mutex};

use serde::{Deserialize, Serialize};
use thiserror::Error;

pub const KEYCHAIN_SERVICE: &str = "com.thezone.arca.desktop";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, Error)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum SecretStoreError {
    #[error("Could not access the secret store.")]
    Unavailable,
}

/// Rust-only storage. A missing entry is not an error, and deletion is idempotent.
pub trait SecretStore: Send + Sync {
    fn get(&self, account: &str) -> Result<Option<String>, SecretStoreError>;
    fn set(&self, account: &str, secret: &str) -> Result<(), SecretStoreError>;
    fn delete(&self, account: &str) -> Result<(), SecretStoreError>;
}

#[derive(Default)]
pub struct MemorySecretStore {
    entries: Mutex<HashMap<String, String>>,
}

#[cfg(target_os = "macos")]
pub struct KeychainSecretStore {
    service: &'static str,
}

#[cfg(target_os = "macos")]
impl KeychainSecretStore {
    pub fn new(service: &'static str) -> Self {
        Self { service }
    }
}

#[cfg(target_os = "macos")]
impl Default for KeychainSecretStore {
    fn default() -> Self {
        Self::new(KEYCHAIN_SERVICE)
    }
}
