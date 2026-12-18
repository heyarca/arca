//! Read-only GitHub attachment and meeting relay for the active local profile.
//!
//! Persist confirmed selections in the app data directory and credentials in
//! the native secret store. Keep only the last successful meeting summaries in
//! memory for offline display. Meeting details are never cached by this crate.

#![forbid(unsafe_code)]

mod attachment;
mod credentials;
mod device;
mod github;
mod meetings;
mod store;
mod types;
mod wire;

pub use attachment::{
    AttachmentEntry, AttachmentRecord, AttachmentStore, AttachmentTransaction, CredentialSlot,
    JsonAttachmentStore, MemoryAttachmentStore,
};
pub use github::GitHubEndpoints;
pub use store::{DisconnectOutcome, LocalAttachment, RelayStore};
pub use types::*;
