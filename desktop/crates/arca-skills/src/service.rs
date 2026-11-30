//! The IPC command surface. The four commands the desktop UI calls —
//! `skills_progress`, `skills_catalog`, `skills_awake`, `skills_award_xp` —
//! plus the skin shop operations behind the coats screen. The Tauri host
//! wraps each method in a thin `#[tauri::command]` and manages one service
//! as app state; the methods themselves are blocking and cheap.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::catalog::{SKILLS, Skill};
use crate::error::SkillsError;
use crate::progress::{ProgressState, SkillEvent, XP_PER_LEVEL, format_timestamp, skill_level};
use crate::readiness::{SkillAwake, SkillEnvironment, readiness};
use crate::skins::skin_price;
use crate::store::SkillsStore;

pub struct SkillsService {
    store: SkillsStore,
}

impl SkillsService {
    /// Opens (creating and migrating when needed) the store at `path`, the
    /// SQLite file inside the app data directory.
    pub fn open(path: &Path) -> Result<Self, SkillsError> {
        Ok(Self {
            store: SkillsStore::open(path)?,
        })
    }

    /// A private in-memory store: tests and previews.
    pub fn open_in_memory() -> Result<Self, SkillsError> {
        Ok(Self {
            store: SkillsStore::open_in_memory()?,
        })
    }

    /// `skills_progress`: the companion's level, wallet, and skins.
    pub fn skills_progress(&self) -> Result<ProgressSnapshot, SkillsError> {
        let state = self.store.load()?;
        Ok(ProgressSnapshot::of(&state))
    }

    /// `skills_catalog`: the skill list with this companion's usage counts.
    pub fn skills_catalog(&self) -> Result<Vec<CatalogSkill>, SkillsError> {
        let state = self.store.load()?;
        Ok(SKILLS
            .iter()
            .map(|skill| {
                let uses = skill.event.map_or(0, |event| state.count(event));
                CatalogSkill::of(skill, uses)
            })
            .collect())
    }

    /// `skills_awake`: which skills are awake in the environment the host
    /// reports, each with the status line its sleeping card shows. Infallible:
    /// readiness reads the environment, not the store.
    pub fn skills_awake(&self, environment: &SkillEnvironment) -> Vec<SkillAwake> {
        readiness(&SKILLS, environment)
    }

    /// `skills_award_xp`: pays one real event — XP, coins, count, timestamp —
    /// and reports whether the companion leveled up.
    pub fn skills_award_xp(&self, event_id: &str) -> Result<AwardOutcome, SkillsError> {
        let event: SkillEvent = event_id.parse()?;
        let at = format_timestamp(OffsetDateTime::now_utc()).map_err(|_| SkillsError::Store)?;
        let mut state = self.store.load()?;
        let previous_level = state.level();
        let (xp_gained, coins_gained) = state.award(event, &at);
        self.store.save(&state)?;
        let level = state.level();
        Ok(AwardOutcome {
            event,
            xp_gained,
            coins_gained,
            leveled_up: level > previous_level,
            level,
            snapshot: ProgressSnapshot::of(&state),
        })
    }

    /// Buying a coat: the wallet pays the catalog price, and an owned skin is
    /// a no-op instead of a second charge.
    pub fn buy_skin(&self, skin_id: &str) -> Result<BuyOutcome, SkillsError> {
        let price =
            skin_price(skin_id).ok_or_else(|| SkillsError::UnknownSkin(skin_id.to_owned()))?;
        let mut state = self.store.load()?;
        if state.owns(skin_id) {
            return Ok(BuyOutcome::AlreadyOwned);
        }
        if state.coins < price {
            return Err(SkillsError::InsufficientCoins {
                needed: price,
                available: state.coins,
            });
        }
        state.coins -= price;
        state.owned_skins.push(skin_id.to_owned());
        self.store.save(&state)?;
        Ok(BuyOutcome::Purchased)
    }

    /// Wearing a coat the companion owns.
    pub fn wear_skin(&self, skin_id: &str) -> Result<ProgressSnapshot, SkillsError> {
        let mut state = self.store.load()?;
        if !state.owns(skin_id) {
            return Err(SkillsError::SkinNotOwned(skin_id.to_owned()));
        }
        state.wearing_skin = skin_id.to_owned();
        self.store.save(&state)?;
        Ok(ProgressSnapshot::of(&state))
    }
}

/// The wire shape of the companion state — what `skills_progress` returns.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct ProgressSnapshot {
    pub level: i64,
    pub xp_total: i64,
    pub xp_into_level: i64,
    pub xp_per_level: i64,
    pub coins: i64,
    pub owned_skins: Vec<String>,
    pub wearing_skin: String,
    pub event_counts: BTreeMap<String, i64>,
    pub last_award_at: Option<String>,
}

impl ProgressSnapshot {
    pub(crate) fn of(state: &ProgressState) -> Self {
        Self {
            level: state.level(),
            xp_total: state.xp_total,
            xp_into_level: state.xp_into_level(),
            xp_per_level: XP_PER_LEVEL,
            coins: state.coins,
            owned_skins: state.owned_skins.clone(),
            wearing_skin: state.wearing_skin.clone(),
            event_counts: state.event_counts.clone(),
            last_award_at: state.last_award_at.clone(),
        }
    }
}

/// One row of `skills_catalog`: the Swift card's data plus this companion's
/// usage — the count that draws its stars.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct CatalogSkill {
    pub id: String,
    pub name_ko: String,
    pub name_en: String,
    pub blurb_ko: String,
    pub blurb_en: String,
    pub symbol: String,
    pub tint: u32,
    pub event: Option<SkillEvent>,
    pub requirement: crate::catalog::Requirement,
    pub try_prompt_ko: Option<String>,
    pub try_prompt_en: Option<String>,
    pub uses: i64,
    pub skill_level: i64,
}

impl CatalogSkill {
    pub(crate) fn of(skill: &Skill, uses: i64) -> Self {
        Self {
            id: skill.id.clone(),
            name_ko: skill.name_ko.clone(),
            name_en: skill.name_en.clone(),
            blurb_ko: skill.blurb_ko.clone(),
            blurb_en: skill.blurb_en.clone(),
            symbol: skill.symbol.clone(),
            tint: skill.tint,
            event: skill.event,
            requirement: skill.requirement.clone(),
            try_prompt_ko: skill.try_prompt_ko.clone(),
            try_prompt_en: skill.try_prompt_en.clone(),
            uses,
            skill_level: skill_level(uses),
        }
    }
}

/// What `skills_award_xp` returns: what was paid, whether a level was
/// crossed, and the state after the award.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub struct AwardOutcome {
    pub event: SkillEvent,
    pub xp_gained: i64,
    pub coins_gained: i64,
    pub leveled_up: bool,
    pub level: i64,
    pub snapshot: ProgressSnapshot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "camelCase")]
pub enum BuyOutcome {
    Purchased,
    AlreadyOwned,
}
