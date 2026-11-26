use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::{self, Write},
    path::{Path, PathBuf},
    sync::{Mutex, MutexGuard},
};

use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use crate::RelayError;

/// Only confirmed selection metadata and its credential identifier.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentRecord {
    pub account_login: String,
    pub account_id: u64,
    pub repo_full_name: String,
    pub repo_id: u64,
    pub attached_at_unix_seconds: u64,
    pub confirmation_id: String,
    pub credential_slot: CredentialSlot,
    pub credential_fingerprint: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum CredentialSlot {
    First,
    Second,
}

impl CredentialSlot {
    pub(crate) fn other(self) -> Self {
        match self {
            Self::First => Self::Second,
            Self::Second => Self::First,
        }
    }
}

pub trait AttachmentStore: Send + Sync {
    /// Serialize record and credential operations across handles for this store.
    fn lock(&self) -> Result<Box<dyn AttachmentTransaction + '_>, RelayError>;
}

pub trait AttachmentTransaction {
    fn load(&self, profile: &str) -> Result<Option<AttachmentRecord>, RelayError>;
    /// Publish the record atomically. A successful return is durable.
    fn save(&mut self, profile: &str, record: &AttachmentRecord) -> Result<(), RelayError>;
    fn delete(&mut self, profile: &str) -> Result<(), RelayError>;
}

type Records = BTreeMap<String, AttachmentRecord>;

#[derive(Default)]
pub struct MemoryAttachmentStore {
    records: Mutex<Records>,
}

struct MemoryTransaction<'a>(MutexGuard<'a, Records>);

impl AttachmentStore for MemoryAttachmentStore {
    fn lock(&self) -> Result<Box<dyn AttachmentTransaction + '_>, RelayError> {
        Ok(Box::new(MemoryTransaction(
            self.records.lock().map_err(|_| RelayError::Persistence)?,
        )))
    }
}

impl AttachmentTransaction for MemoryTransaction<'_> {
    fn load(&self, profile: &str) -> Result<Option<AttachmentRecord>, RelayError> {
        Ok(self.0.get(profile).cloned())
    }

    fn save(&mut self, profile: &str, record: &AttachmentRecord) -> Result<(), RelayError> {
        self.0.insert(profile.to_owned(), record.clone());
        Ok(())
    }

    fn delete(&mut self, profile: &str) -> Result<(), RelayError> {
        self.0.remove(profile);
        Ok(())
    }
}

pub struct JsonAttachmentStore {
    path: PathBuf,
}

struct JsonTransaction<'a> {
    path: &'a Path,
    _lock: File,
}

impl JsonAttachmentStore {
    /// The app supplies a file in its own data directory.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into() }
    }
}

impl AttachmentStore for JsonAttachmentStore {
    fn lock(&self) -> Result<Box<dyn AttachmentTransaction + '_>, RelayError> {
        let parent = self.path.parent().ok_or(RelayError::Persistence)?;
        fs::create_dir_all(parent).map_err(|_| RelayError::Persistence)?;
        let mut name = self.path.as_os_str().to_os_string();
        name.push(".lock");
        let mut options = File::options();
        options.read(true).write(true).create(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let lock = options.open(name).map_err(|_| RelayError::Persistence)?;
        lock.lock().map_err(|_| RelayError::Persistence)?;
        Ok(Box::new(JsonTransaction {
            path: &self.path,
            _lock: lock,
        }))
    }
}

impl JsonTransaction<'_> {
    fn read(&self) -> Result<Records, RelayError> {
        match fs::read(self.path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| RelayError::Persistence),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Records::new()),
            Err(_) => Err(RelayError::Persistence),
        }
    }

    fn write(&self, records: &Records) -> Result<(), RelayError> {
        let parent = self.path.parent().ok_or(RelayError::Persistence)?;
        let mut file = NamedTempFile::new_in(parent).map_err(|_| RelayError::Persistence)?;
        serde_json::to_writer(file.as_file_mut(), records).map_err(|_| RelayError::Persistence)?;
        file.flush().map_err(|_| RelayError::Persistence)?;
        file.as_file()
            .sync_all()
            .map_err(|_| RelayError::Persistence)?;
        file.persist(self.path)
            .map_err(|_| RelayError::Persistence)?;
        #[cfg(unix)]
        File::open(parent)
            .and_then(|dir| dir.sync_all())
            .map_err(|_| RelayError::Persistence)?;
        Ok(())
    }
}

impl AttachmentTransaction for JsonTransaction<'_> {
    fn load(&self, profile: &str) -> Result<Option<AttachmentRecord>, RelayError> {
        Ok(self.read()?.remove(profile))
    }

    fn save(&mut self, profile: &str, record: &AttachmentRecord) -> Result<(), RelayError> {
        let mut records = self.read()?;
        records.insert(profile.to_owned(), record.clone());
        self.write(&records)
    }

    fn delete(&mut self, profile: &str) -> Result<(), RelayError> {
        let mut records = self.read()?;
        if records.remove(profile).is_some() {
            self.write(&records)?;
        }
        Ok(())
    }
}
