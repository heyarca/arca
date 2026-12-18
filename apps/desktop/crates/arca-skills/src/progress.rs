//! The `CompanionProgress` port: XP, levels and coins earned by real events,
//! with the companion's skin ownership and wearing state, persisted in one
//! SQLite row. Level math matches the Swift class exactly: level 1 owns
//! 0..119 XP and every further 120 XP is another level.

use std::collections::BTreeMap;
use std::str::FromStr;

use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

use crate::error::SkillsError;
use crate::skins::DEFAULT_SKIN_ID;

/// XP needed per level. The Swift companion divides by 120 and never carries
/// a threshold table, so neither does the port.
pub const XP_PER_LEVEL: i64 = 120;

/// The companion's growth events, with the XP and coins each award pays.
/// Values match the Swift `CompanionProgress.Event`; ids are snake_case in
/// the desktop port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[cfg_attr(feature = "specta", derive(specta::Type))]
#[serde(rename_all = "snake_case")]
pub enum SkillEvent {
    MeetingSummarized,
    ChatTurn,
    MemoryLearned,
    DayReport,
    TodoDone,
    InsightWoven,
    NoteSaved,
    BrowserTask,
}

impl SkillEvent {
    pub const ALL: [SkillEvent; 8] = [
        SkillEvent::MeetingSummarized,
        SkillEvent::ChatTurn,
        SkillEvent::MemoryLearned,
        SkillEvent::DayReport,
        SkillEvent::TodoDone,
        SkillEvent::InsightWoven,
        SkillEvent::NoteSaved,
        SkillEvent::BrowserTask,
    ];

    pub fn id(self) -> &'static str {
        match self {
            SkillEvent::MeetingSummarized => "meeting_summarized",
            SkillEvent::ChatTurn => "chat_turn",
            SkillEvent::MemoryLearned => "memory_learned",
            SkillEvent::DayReport => "day_report",
            SkillEvent::TodoDone => "todo_done",
            SkillEvent::InsightWoven => "insight_woven",
            SkillEvent::NoteSaved => "note_saved",
            SkillEvent::BrowserTask => "browser_task",
        }
    }

    pub fn xp(self) -> i64 {
        match self {
            SkillEvent::MeetingSummarized => 30,
            SkillEvent::ChatTurn => 3,
            SkillEvent::MemoryLearned => 2,
            SkillEvent::DayReport => 20,
            SkillEvent::TodoDone => 6,
            SkillEvent::InsightWoven => 12,
            SkillEvent::NoteSaved => 8,
            SkillEvent::BrowserTask => 10,
        }
    }

    pub fn coins(self) -> i64 {
        match self {
            SkillEvent::MeetingSummarized => 12,
            SkillEvent::ChatTurn => 1,
            SkillEvent::MemoryLearned => 0,
            SkillEvent::DayReport => 8,
            SkillEvent::TodoDone => 3,
            SkillEvent::InsightWoven => 5,
            SkillEvent::NoteSaved => 3,
            SkillEvent::BrowserTask => 4,
        }
    }

    /// The award-category label on the home toast, Korean first.
    pub fn label_ko(self) -> &'static str {
        match self {
            SkillEvent::MeetingSummarized => "회의 요약",
            SkillEvent::ChatTurn => "대화",
            SkillEvent::MemoryLearned => "새 기억",
            SkillEvent::DayReport => "하루 리포트",
            SkillEvent::TodoDone => "할 일 끝내기",
            SkillEvent::InsightWoven => "인사이트 정리",
            SkillEvent::NoteSaved => "노트 저장",
            SkillEvent::BrowserTask => "브라우저 작업",
        }
    }

    /// The award-category label on the home toast, English second.
    pub fn label_en(self) -> &'static str {
        match self {
            SkillEvent::MeetingSummarized => "Meeting summarized",
            SkillEvent::ChatTurn => "Chat",
            SkillEvent::MemoryLearned => "New memory",
            SkillEvent::DayReport => "Day report",
            SkillEvent::TodoDone => "To-do done",
            SkillEvent::InsightWoven => "Insight",
            SkillEvent::NoteSaved => "Note saved",
            SkillEvent::BrowserTask => "Browser task",
        }
    }
}

impl FromStr for SkillEvent {
    type Err = SkillsError;

    fn from_str(id: &str) -> Result<Self, Self::Err> {
        SkillEvent::ALL
            .into_iter()
            .find(|event| event.id() == id)
            .ok_or_else(|| SkillsError::UnknownEvent(id.to_owned()))
    }
}

/// The persisted companion state: totals, per-event counts, and what the
/// companion owns and wears. A fresh state starts at level 1 with an empty
/// wallet, owning and wearing the original coat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgressState {
    pub xp_total: i64,
    pub coins: i64,
    pub owned_skins: Vec<String>,
    pub wearing_skin: String,
    pub event_counts: BTreeMap<String, i64>,
    pub last_award_at: Option<String>,
}

impl Default for ProgressState {
    fn default() -> Self {
        Self::new()
    }
}

impl ProgressState {
    pub fn new() -> Self {
        Self {
            xp_total: 0,
            coins: 0,
            owned_skins: vec![DEFAULT_SKIN_ID.to_owned()],
            wearing_skin: DEFAULT_SKIN_ID.to_owned(),
            event_counts: BTreeMap::new(),
            last_award_at: None,
        }
    }

    pub fn level(&self) -> i64 {
        level_for_xp(self.xp_total)
    }

    pub fn xp_into_level(&self) -> i64 {
        self.xp_total % XP_PER_LEVEL
    }

    /// How many times the event has been awarded — the usage counter the
    /// skill cards render as stars.
    pub fn count(&self, event: SkillEvent) -> i64 {
        self.event_counts.get(event.id()).copied().unwrap_or(0)
    }

    pub fn owns(&self, skin_id: &str) -> bool {
        self.owned_skins.iter().any(|owned| owned == skin_id)
    }

    /// Applies one event award: XP, coins, the event count, and the award
    /// timestamp. Returns the XP and coins gained. Every award traces to a
    /// real event; nothing else may move the wallet.
    pub(crate) fn award(&mut self, event: SkillEvent, at: &str) -> (i64, i64) {
        self.xp_total += event.xp();
        self.coins += event.coins();
        *self.event_counts.entry(event.id().to_owned()).or_insert(0) += 1;
        self.last_award_at = Some(at.to_owned());
        (event.xp(), event.coins())
    }

    /// Whatever the companion wears at first launch is theirs: the owned list
    /// is padded with the worn skin on load, like the Swift load does.
    pub(crate) fn pad_owned_with_wearing(&mut self) {
        if !self.owns(&self.wearing_skin) {
            self.owned_skins.push(self.wearing_skin.clone());
        }
    }
}

/// Level 1 owns 0..119 XP; every further `XP_PER_LEVEL` is another level.
pub fn level_for_xp(xp_total: i64) -> i64 {
    1 + xp_total / XP_PER_LEVEL
}

/// A skill card's star level from its usage count, matching the Swift
/// `SkillCard.skillLevel`: unused skills are level 0, then one star per
/// doubling, capped at five.
pub fn skill_level(uses: i64) -> i64 {
    if uses <= 0 {
        0
    } else {
        (1 + i64::ilog2(uses + 1) as i64).min(5)
    }
}

/// Stored timestamps are RFC 3339 strings in UTC, like the harness store.
pub fn format_timestamp(at: OffsetDateTime) -> Result<String, time::error::Format> {
    at.format(&Rfc3339)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn event_ids_round_trip_through_from_str() {
        for event in SkillEvent::ALL {
            assert_eq!(event.id().parse::<SkillEvent>().unwrap(), event);
        }
        assert!("coin_rain".parse::<SkillEvent>().is_err());
    }

    #[test]
    fn skill_level_matches_swift_math() {
        assert_eq!(skill_level(0), 0);
        assert_eq!(skill_level(1), 2);
        assert_eq!(skill_level(2), 2);
        assert_eq!(skill_level(3), 3);
        assert_eq!(skill_level(7), 4);
        assert_eq!(skill_level(15), 5);
        assert_eq!(skill_level(128), 5);
    }

    #[test]
    fn award_moves_wallet_and_counts() {
        let mut state = ProgressState::new();
        let (xp, coins) = state.award(SkillEvent::MeetingSummarized, "2026-11-30T00:00:00Z");
        assert_eq!((xp, coins), (30, 12));
        assert_eq!(state.xp_total, 30);
        assert_eq!(state.coins, 12);
        assert_eq!(state.count(SkillEvent::MeetingSummarized), 1);
        assert_eq!(state.last_award_at.as_deref(), Some("2026-11-30T00:00:00Z"));
    }
}
