//! Companion progress behavior: XP accumulation, level ups, the coin
//! wallet, and the skin shop, against in-memory and file-backed SQLite.

use std::collections::BTreeMap;

use arca_skills::{
    BuyOutcome, ProgressState, SkillsError, SkillsService, XP_PER_LEVEL, skill_level,
};
use rusqlite::Connection;
use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;

fn service() -> SkillsService {
    SkillsService::open_in_memory().expect("in-memory store opens")
}

#[test]
fn fresh_companion_starts_at_level_one_with_ember() {
    let skills = service();
    let snapshot = skills.skills_progress().unwrap();
    assert_eq!(snapshot.level, 1);
    assert_eq!(snapshot.xp_total, 0);
    assert_eq!(snapshot.xp_into_level, 0);
    assert_eq!(snapshot.xp_per_level, XP_PER_LEVEL);
    assert_eq!(snapshot.coins, 0);
    assert_eq!(snapshot.owned_skins, vec!["ember".to_owned()]);
    assert_eq!(snapshot.wearing_skin, "ember");
    assert_eq!(snapshot.event_counts, BTreeMap::new());
    assert_eq!(snapshot.last_award_at, None);
}

#[test]
fn xp_accumulates_per_event_with_counts_and_coins() {
    let skills = service();
    for _ in 0..2 {
        skills.skills_award_xp("meeting_summarized").unwrap();
    }
    skills.skills_award_xp("insight_woven").unwrap();
    skills.skills_award_xp("todo_done").unwrap();

    let snapshot = skills.skills_progress().unwrap();
    // 30 + 30 + 12 + 6 XP; 12 + 12 + 5 + 3 coins.
    assert_eq!(snapshot.xp_total, 78);
    assert_eq!(snapshot.coins, 32);
    assert_eq!(snapshot.level, 1);
    assert_eq!(
        snapshot.event_counts,
        BTreeMap::from([
            ("meeting_summarized".to_owned(), 2),
            ("insight_woven".to_owned(), 1),
            ("todo_done".to_owned(), 1),
        ])
    );
    assert!(snapshot.last_award_at.is_some());
}

#[test]
fn every_event_id_is_payable_with_its_swift_values() {
    let skills = service();
    let expected: [(&str, i64, i64); 8] = [
        ("meeting_summarized", 30, 12),
        ("chat_turn", 3, 1),
        ("memory_learned", 2, 0),
        ("day_report", 20, 8),
        ("todo_done", 6, 3),
        ("insight_woven", 12, 5),
        ("note_saved", 8, 3),
        ("browser_task", 10, 4),
    ];
    for (id, xp, coins) in expected {
        let outcome = skills.skills_award_xp(id).unwrap();
        assert_eq!(outcome.event.id(), id);
        assert_eq!(outcome.xp_gained, xp);
        assert_eq!(outcome.coins_gained, coins);
    }
    let snapshot = skills.skills_progress().unwrap();
    let total_xp: i64 = expected.iter().map(|(_, xp, _)| xp).sum();
    let total_coins: i64 = expected.iter().map(|(_, _, coins)| coins).sum();
    assert_eq!(snapshot.xp_total, total_xp);
    assert_eq!(snapshot.coins, total_coins);
}

#[test]
fn level_up_crosses_every_120_xp() {
    let skills = service();
    // Three meetings = 90 XP: still level 1, no crossing yet.
    for _ in 0..3 {
        let outcome = skills.skills_award_xp("meeting_summarized").unwrap();
        assert!(!outcome.leveled_up);
        assert_eq!(outcome.level, 1);
    }
    // The fourth meeting crosses 120: level 2, zero XP into the level.
    let outcome = skills.skills_award_xp("meeting_summarized").unwrap();
    assert!(outcome.leveled_up);
    assert_eq!(outcome.level, 2);
    assert_eq!(outcome.snapshot.xp_total, 120);
    assert_eq!(outcome.snapshot.xp_into_level, 0);
    // Six more XP from a done to-do stays inside level 2.
    let outcome = skills.skills_award_xp("todo_done").unwrap();
    assert!(!outcome.leveled_up);
    assert_eq!(outcome.level, 2);
    assert_eq!(outcome.snapshot.xp_into_level, 6);
}

#[test]
fn unknown_events_are_rejected_without_touching_the_wallet() {
    let skills = service();
    let error = skills.skills_award_xp("coin_rain").unwrap_err();
    assert_eq!(error, SkillsError::UnknownEvent("coin_rain".to_owned()));
    assert_eq!(skills.skills_progress().unwrap().xp_total, 0);
}

#[test]
fn coins_earn_and_spend_through_the_skin_shop() {
    let skills = service();

    // Five meetings = 60 coins. Buying before earning fails and charges nothing.
    let error = skills.buy_skin("tide").unwrap_err();
    assert_eq!(
        error,
        SkillsError::InsufficientCoins {
            needed: 60,
            available: 0
        }
    );
    for _ in 0..5 {
        skills.skills_award_xp("meeting_summarized").unwrap();
    }
    assert_eq!(skills.skills_progress().unwrap().coins, 60);

    // The purchase drains the wallet exactly by the catalog price.
    assert_eq!(skills.buy_skin("tide").unwrap(), BuyOutcome::Purchased);
    let snapshot = skills.skills_progress().unwrap();
    assert_eq!(snapshot.coins, 0);
    assert!(snapshot.owned_skins.contains(&"tide".to_owned()));

    // Owning twice is a no-op, not a second charge.
    assert_eq!(skills.buy_skin("tide").unwrap(), BuyOutcome::AlreadyOwned);
    assert_eq!(skills.skills_progress().unwrap().coins, 0);

    // The default coat is owned from the first launch.
    assert_eq!(skills.buy_skin("ember").unwrap(), BuyOutcome::AlreadyOwned);

    // Wearing works only for owned skins, and switching updates the state.
    assert_eq!(
        skills.wear_skin("moss").unwrap_err(),
        SkillsError::SkinNotOwned("moss".to_owned())
    );
    let snapshot = skills.wear_skin("tide").unwrap();
    assert_eq!(snapshot.wearing_skin, "tide");
    assert_eq!(skills.skills_progress().unwrap().wearing_skin, "tide");
}

#[test]
fn unknown_skins_are_not_sellable() {
    let skills = service();
    assert_eq!(
        skills.buy_skin("not-a-skin").unwrap_err(),
        SkillsError::UnknownSkin("not-a-skin".to_owned())
    );
}

#[test]
fn progress_survives_reopening_the_store() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested").join("companion.sqlite3");
    {
        let skills = SkillsService::open(&path).unwrap();
        // Eight day reports = 160 XP and 64 coins; the tide coat costs 60.
        for _ in 0..8 {
            skills.skills_award_xp("day_report").unwrap();
        }
        skills.buy_skin("tide").unwrap();
        skills.wear_skin("tide").unwrap();
    }
    let skills = SkillsService::open(&path).unwrap();
    let snapshot = skills.skills_progress().unwrap();
    assert_eq!(snapshot.xp_total, 160);
    assert_eq!(snapshot.level, 2);
    assert_eq!(snapshot.xp_into_level, 40);
    assert_eq!(snapshot.coins, 4);
    assert_eq!(snapshot.wearing_skin, "tide");
    assert!(snapshot.owned_skins.contains(&"tide".to_owned()));
    let last_award = snapshot.last_award_at.as_deref().unwrap();
    OffsetDateTime::parse(last_award, &Rfc3339).unwrap();
}

#[test]
fn a_worn_skin_from_an_older_store_becomes_owned_on_load() {
    // A store written by an older build that never padded the owned list.
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("companion.sqlite3");
    {
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch(
                r#"CREATE TABLE progress (
                     id            TEXT PRIMARY KEY,
                     event_counts  TEXT NOT NULL,
                     xp_total      INTEGER NOT NULL DEFAULT 0,
                     coins         INTEGER NOT NULL DEFAULT 0,
                     owned_skins   TEXT NOT NULL,
                     wearing_skin  TEXT NOT NULL,
                     last_award_at TEXT
                 );
                 INSERT INTO progress (id, event_counts, xp_total, coins, owned_skins, wearing_skin)
                 VALUES ('companion', '{}', 5, 1, '["ember"]', 'tide');"#,
            )
            .unwrap();
    }
    let skills = SkillsService::open(&path).unwrap();
    let snapshot = skills.skills_progress().unwrap();
    assert_eq!(
        snapshot.owned_skins,
        vec!["ember".to_owned(), "tide".to_owned()]
    );
    assert_eq!(snapshot.wearing_skin, "tide");
}

#[test]
fn corrupt_rows_report_a_closed_error() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("companion.sqlite3");
    {
        let connection = Connection::open(&path).unwrap();
        connection
            .execute_batch(
                r#"CREATE TABLE progress (
                     id            TEXT PRIMARY KEY,
                     event_counts  TEXT NOT NULL,
                     xp_total      INTEGER NOT NULL DEFAULT 0,
                     coins         INTEGER NOT NULL DEFAULT 0,
                     owned_skins   TEXT NOT NULL,
                     wearing_skin  TEXT NOT NULL,
                     last_award_at TEXT
                 );
                 INSERT INTO progress (id, event_counts, xp_total, coins, owned_skins, wearing_skin)
                 VALUES ('companion', '{not json', 0, 0, '["ember"]', 'ember');"#,
            )
            .unwrap();
    }
    let skills = SkillsService::open(&path).unwrap();
    assert_eq!(skills.skills_progress().unwrap_err(), SkillsError::Corrupt);
}

#[test]
fn snapshot_json_is_camel_case_for_the_bindings() {
    let skills = service();
    skills.skills_award_xp("browser_task").unwrap();
    let json = serde_json::to_value(skills.skills_progress().unwrap()).unwrap();
    for key in [
        "xpTotal",
        "xpIntoLevel",
        "xpPerLevel",
        "ownedSkins",
        "wearingSkin",
        "eventCounts",
        "lastAwardAt",
    ] {
        assert!(json.get(key).is_some(), "missing {key}");
    }
}

#[test]
fn fresh_default_state_matches_the_swift_genesis() {
    let state = ProgressState::new();
    assert_eq!(state.level(), 1);
    assert_eq!(state.owned_skins, vec!["ember".to_owned()]);
    assert_eq!(state.wearing_skin, "ember");
    assert_eq!(skill_level(0), 0);
}
