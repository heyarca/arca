//! The commitments a message may mention.
use super::super::tests_support::{chat, memory_in, promise};
use super::*;
use arca_brain::DueSpec;
use serde_json::json;

const NOW: i64 = 1_797_899_400_000;

#[test]
fn open_commitments_come_soonest_first_with_whose_they_are_and_where_from() {
    let dir = tempfile::tempdir().unwrap();
    let memory = memory_in(dir.path());
    let meeting = uuid::Uuid::new_v4().to_string();
    let folder = dir.path().join("meetings").join(&meeting);
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("meeting.json"),
        r#"{"notes":{"title":"견적 회의"}}"#,
    )
    .unwrap();
    let day = DueSpec::LocalDate {
        date: "2026-12-24".into(),
        timezone: "Asia/Seoul".into(),
    };
    let typed = json!({"commandId":"c1","action":"언젠가 할 일"});
    let typed = crate::desktop_chat::todos::todo_input(&typed).unwrap();
    memory.add_todo(&typed).unwrap();
    promise(
        &memory,
        Some("박민성"),
        "견적서 보내기",
        Some(day),
        json!({ "meetingId": meeting }),
    );
    promise(
        &memory,
        Some("지현"),
        "도면 확인",
        Some(DueSpec::At(NOW)),
        chat("도면"),
    );

    let rows = commitments(&memory, &["박민성".into()], NOW).unwrap();
    let seen: Vec<_> = rows.iter().map(|c| (c.what.as_str(), c.mine)).collect();
    assert_eq!(
        seen,
        [
            ("도면 확인", Some(false)),
            // A recording needs the owner entity, even when the names match.
            ("견적서 보내기", Some(false)),
            ("언젠가 할 일", Some(true)),
        ]
    );
    // A due item of a recording has no quoted text, only the recording it came from.
    assert_eq!(rows[1].from.as_deref(), Some("견적 회의"));
    assert_eq!(rows[1].day.as_deref(), Some("2026-12-24"));
    assert_eq!(rows[2].from, None, "a to-do they typed names itself");
    let unknown = commitments(&memory, &[], NOW).unwrap();
    assert_eq!(
        unknown[1].mine,
        Some(false),
        "a recording needs the owner entity"
    );
}

#[test]
fn a_commitment_that_was_moved_or_finished_is_not_the_one_that_was_read() {
    let dir = tempfile::tempdir().unwrap();
    let memory = memory_in(dir.path());
    let p = promise(
        &memory,
        None,
        "보고서",
        Some(DueSpec::At(NOW)),
        chat("보고"),
    );
    let told = vec![(
        p.id.clone(),
        commitments(&memory, &[], NOW).unwrap()[0].revision.clone(),
    )];
    assert!(unchanged(&memory, &told, NOW));
    assert!(unchanged(&memory, &[], NOW));
    assert!(!unchanged(&memory, &[(p.id.clone(), "at:1".into())], NOW));
    assert!(!unchanged(&memory, &[("gone".into(), "none".into())], NOW));
}

#[test]
fn the_owner_goes_by_the_saved_name_the_account_name_and_by_me() {
    let dir = tempfile::tempdir().unwrap();
    let memory = memory_in(dir.path());
    let settings = BriefingSettings {
        display_name: " 박민성 ".into(),
        ..Default::default()
    };
    let folder = dir.path().join("meetings");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("preferences.json"),
        r#"{"disabled":false,"ownerName":"Dana Lee"}"#,
    )
    .unwrap();
    let names = owner_names(dir.path(), &memory, &settings);
    assert!(names.contains(&"박민성".to_owned()), "{names:?}");
    // The iPhone signs their to-dos with the name on the account.
    assert_eq!(mine("Dana Lee", &names), Some(true));
    assert_eq!(mine("민성님", &names), Some(true));
    assert_eq!(mine("지현", &names), Some(false));
    assert_eq!(mine("나", &[]), Some(true));
    assert_eq!(mine("지현", &[]), None);
}
