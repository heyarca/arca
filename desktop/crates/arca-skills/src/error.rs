//! The error surface of the skills crate. Every variant is closed — no
//! foreign error payloads — so the type is safe to expose to IPC and to the
//! generated bindings, mirroring the other desktop crates.

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
pub enum SkillsError {
    #[error("The skills store is unavailable.")]
    Store,
    #[error("Stored progress data is corrupt.")]
    Corrupt,
    #[error("Unknown skill event: {0}.")]
    UnknownEvent(String),
    #[error("Unknown skin: {0}.")]
    UnknownSkin(String),
    #[error("Not enough coins: this skin costs {needed} and the wallet holds {available}.")]
    InsufficientCoins { needed: i64, available: i64 },
    #[error("The skin {0} is not owned.")]
    SkinNotOwned(String),
}

/// Maps SQLite failures onto the closed [`SkillsError::Store`] variant.
pub(crate) fn db(_: rusqlite::Error) -> SkillsError {
    SkillsError::Store
}
