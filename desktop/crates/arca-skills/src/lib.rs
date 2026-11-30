//! Local gamification state and the skill catalog for the Arca desktop app.
//!
//! A port of the Swift `CompanionProgress` and `SkillsView` from
//! `apps/arca/ArcaVoice/Features/Growth`: XP, levels and coins earned by real
//! events only (a meeting summarized, a to-do done, a day report delivered),
//! the companion skins the wallet can buy, and the skill list with its
//! readiness rules. There is no tapping for coins — that is the difference
//! between a companion that grows with your work and a slot machine.
//!
//! Progress lives in device-local SQLite in one versioned `progress` row.
//! [`SkillsService`] is the IPC command surface (`skills_progress`,
//! `skills_catalog`, `skills_awake`, `skills_award_xp`, plus the skin shop
//! operations): the Tauri host wraps each method in a thin
//! `#[tauri::command]` and manages the service as app state. All methods are
//! blocking and cheap — single-row reads and writes.

#![forbid(unsafe_code)]

mod catalog;
mod error;
mod progress;
mod readiness;
mod service;
mod skins;
mod store;

pub use catalog::{Requirement, SKILLS, Skill, skill};
pub use error::SkillsError;
pub use progress::{
    ProgressState, SkillEvent, XP_PER_LEVEL, format_timestamp, level_for_xp, skill_level,
};
pub use readiness::{SkillAwake, SkillEnvironment, is_awake};
pub use service::{AwardOutcome, BuyOutcome, CatalogSkill, ProgressSnapshot, SkillsService};
pub use skins::{DEFAULT_SKIN_ID, SKINS, Skin, skin, skin_price};
