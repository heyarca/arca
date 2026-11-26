use std::{
    collections::BTreeMap,
    fs,
    io::{self, Write},
    path::PathBuf,
    sync::Mutex,
};

use serde::{Deserialize, Serialize};
use tempfile::NamedTempFile;

use crate::RelayError;

/// Only confirmed selection metadata. Credentials belong to the secret store.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AttachmentRecord {
    pub account_login: String,
    pub account_id: u64,
    pub repo_full_name: String,
    pub repo_id: u64,
    pub attached_at_unix_seconds: u64,
}

pub trait AttachmentStore: Send + Sync {
    fn load(&self, profile: &str) -> Result<Option<AttachmentRecord>, RelayError>;
    fn save(&self, profile: &str, record: &AttachmentRecord) -> Result<(), RelayError>;
    fn delete(&self, profile: &str) -> Result<(), RelayError>;
}

type Records = BTreeMap<String, AttachmentRecord>;

#[derive(Default)]
pub struct MemoryAttachmentStore {
    records: Mutex<Records>,
}

impl AttachmentStore for MemoryAttachmentStore {
    fn load(&self, profile: &str) -> Result<Option<AttachmentRecord>, RelayError> {
        Ok(self
            .records
            .lock()
            .map_err(|_| RelayError::Persistence)?
            .get(profile)
            .cloned())
    }

    fn save(&self, profile: &str, record: &AttachmentRecord) -> Result<(), RelayError> {
        self.records
            .lock()
            .map_err(|_| RelayError::Persistence)?
            .insert(profile.to_owned(), record.clone());
        Ok(())
    }

    fn delete(&self, profile: &str) -> Result<(), RelayError> {
        self.records
            .lock()
            .map_err(|_| RelayError::Persistence)?
            .remove(profile);
        Ok(())
    }
}

pub struct JsonAttachmentStore {
    path: PathBuf,
    lock: Mutex<()>,
}

impl JsonAttachmentStore {
    /// The app supplies a file in its own data directory.
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self {
            path: path.into(),
            lock: Mutex::new(()),
        }
    }

    fn read(&self) -> Result<Records, RelayError> {
        match fs::read(&self.path) {
            Ok(bytes) => serde_json::from_slice(&bytes).map_err(|_| RelayError::Persistence),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Records::new()),
            Err(_) => Err(RelayError::Persistence),
        }
    }

    fn write(&self, records: &Records) -> Result<(), RelayError> {
        let parent = self.path.parent().ok_or(RelayError::Persistence)?;
        fs::create_dir_all(parent).map_err(|_| RelayError::Persistence)?;
        let mut file = NamedTempFile::new_in(parent).map_err(|_| RelayError::Persistence)?;
        serde_json::to_writer(file.as_file_mut(), records).map_err(|_| RelayError::Persistence)?;
        file.flush().map_err(|_| RelayError::Persistence)?;
        file.persist(&self.path)
            .map_err(|_| RelayError::Persistence)?;
        Ok(())
    }
}

impl AttachmentStore for JsonAttachmentStore {
    fn load(&self, profile: &str) -> Result<Option<AttachmentRecord>, RelayError> {
        let _lock = self.lock.lock().map_err(|_| RelayError::Persistence)?;
        Ok(self.read()?.remove(profile))
    }

    fn save(&self, profile: &str, record: &AttachmentRecord) -> Result<(), RelayError> {
        let _lock = self.lock.lock().map_err(|_| RelayError::Persistence)?;
        let mut records = self.read()?;
        records.insert(profile.to_owned(), record.clone());
        self.write(&records)
    }

    fn delete(&self, profile: &str) -> Result<(), RelayError> {
        let _lock = self.lock.lock().map_err(|_| RelayError::Persistence)?;
        let mut records = self.read()?;
        if records.remove(profile).is_some() {
            self.write(&records)?;
        }
        Ok(())
    }
}
