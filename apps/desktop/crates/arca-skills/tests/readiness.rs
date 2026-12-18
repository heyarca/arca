//! Skill catalog and readiness: the awake table under different API key,
//! connector, and permission states, and the usage counts the skill cards
//! render. All environments are constructed in the test; no real keys.

use arca_skills::{SKILLS, SkillEnvironment, SkillsService, is_awake, skill};

fn environment(overrides: impl FnOnce(&mut SkillEnvironment)) -> SkillEnvironment {
    let mut environment = SkillEnvironment::default();
    overrides(&mut environment);
    environment
}

#[test]
fn catalog_matches_the_swift_list_in_order() {
    let ids: Vec<&str> = SKILLS.iter().map(|skill| skill.id.as_str()).collect();
    assert_eq!(
        ids,
        vec![
            "brain", "ears", "diarize", "eyes", "todo", "web", "notes", "browser", "gmail",
            "calendar",
        ]
    );
    // Spot-check the requirements the task calls out.
    assert_eq!(
        skill("brain").unwrap().requirement,
        arca_skills::Requirement::Anthropic
    );
    assert_eq!(
        skill("diarize").unwrap().requirement,
        arca_skills::Requirement::OpenAi
    );
    assert_eq!(
        skill("eyes").unwrap().requirement,
        arca_skills::Requirement::ScreenRecording
    );
    assert_eq!(
        skill("gmail").unwrap().requirement,
        arca_skills::Requirement::Connector {
            slug: "GMAIL".to_owned()
        }
    );
    assert_eq!(
        skill("calendar").unwrap().requirement,
        arca_skills::Requirement::Connector {
            slug: "GOOGLECALENDAR".to_owned()
        }
    );
}

#[test]
fn an_empty_environment_wakes_only_the_free_skills() {
    let skills = service();
    let report = skills.skills_awake(&SkillEnvironment::default());
    let awake: Vec<&str> = report
        .iter()
        .filter(|row| row.awake)
        .map(|row| row.skill_id.as_str())
        .collect();
    assert_eq!(awake, vec!["todo", "browser"]);

    // Every sleeping card names its fix, in both languages.
    let brain = report.iter().find(|row| row.skill_id == "brain").unwrap();
    assert!(!brain.awake);
    assert_eq!(brain.status_ko, "설정에서 Anthropic 키를 넣어주세요");
    assert_eq!(brain.status_en, "Add an Anthropic key in Settings");
}

#[test]
fn anthropic_and_openai_keys_wake_their_skills() {
    let skills = service();
    let anthropic = environment(|env| env.anthropic_key = true);
    let report = skills.skills_awake(&anthropic);
    let awake: Vec<&str> = report
        .iter()
        .filter(|row| row.awake)
        .map(|row| row.skill_id.as_str())
        .collect();
    assert_eq!(
        awake,
        vec!["brain", "ears", "todo", "web", "notes", "browser"]
    );

    let both = environment(|env| {
        env.anthropic_key = true;
        env.openai_key = true;
    });
    let report = skills.skills_awake(&both);
    let awake: Vec<&str> = report
        .iter()
        .filter(|row| row.awake)
        .map(|row| row.skill_id.as_str())
        .collect();
    assert_eq!(
        awake,
        vec![
            "brain", "ears", "diarize", "todo", "web", "notes", "browser"
        ]
    ); // catalog order
}

#[test]
fn connectors_wake_only_their_own_skill() {
    let skills = service();
    let gmail_only = environment(|env| {
        env.connectors.insert("GMAIL".to_owned(), true);
    });
    assert!(is_awake(skill("gmail").unwrap(), &gmail_only));
    assert!(!is_awake(skill("calendar").unwrap(), &gmail_only));

    // A different connector slug stays asleep; absence reads as not connected.
    let calendar = environment(|env| {
        env.connectors.insert("GOOGLECALENDAR".to_owned(), true);
    });
    assert!(is_awake(skill("calendar").unwrap(), &calendar));
    assert!(!is_awake(skill("gmail").unwrap(), &calendar));

    let sleeping = skills.skills_awake(&gmail_only);
    let calendar_row = sleeping
        .iter()
        .find(|row| row.skill_id == "calendar")
        .unwrap();
    assert_eq!(
        calendar_row.status_ko,
        "연결된 앱에서 Googlecalendar 연결하기"
    );
    assert_eq!(
        calendar_row.status_en,
        "Connect Googlecalendar in Connected apps"
    );
}

#[test]
fn screen_recording_needs_both_permission_and_day_tracker() {
    let skills = service();
    let permission_only = environment(|env| env.screen_recording = true);
    assert!(!is_awake(skill("eyes").unwrap(), &permission_only));
    let tracker_only = environment(|env| env.day_tracker = true);
    assert!(!is_awake(skill("eyes").unwrap(), &tracker_only));
    let both = environment(|env| {
        env.screen_recording = true;
        env.day_tracker = true;
    });
    assert!(is_awake(skill("eyes").unwrap(), &both));
    let rows = skills.skills_awake(&permission_only);
    let eyes = rows.iter().find(|row| row.skill_id == "eyes").unwrap();
    assert_eq!(eyes.status_ko, "화면 기록과 하루 기록을 켜주세요");
    assert_eq!(eyes.status_en, "Turn on Screen Recording and Day log");
}

#[test]
fn catalog_usage_counts_come_from_awarded_events() {
    let skills = service();
    skills.skills_award_xp("meeting_summarized").unwrap();
    skills.skills_award_xp("meeting_summarized").unwrap();
    skills.skills_award_xp("meeting_summarized").unwrap();

    let catalog = skills.skills_catalog().unwrap();
    let ears = catalog.iter().find(|row| row.id == "ears").unwrap();
    assert_eq!(ears.uses, 3);
    assert_eq!(ears.skill_level, arca_skills::skill_level(3));
    // Skills without an event never show usage.
    let diarize = catalog.iter().find(|row| row.id == "diarize").unwrap();
    assert_eq!(diarize.uses, 0);
    assert_eq!(diarize.skill_level, 0);
    let brain = catalog.iter().find(|row| row.id == "brain").unwrap();
    assert_eq!(brain.uses, 0);
    assert_eq!(brain.skill_level, 0);
}

#[test]
fn catalog_rows_carry_the_swift_copy() {
    let skills = service();
    let catalog = skills.skills_catalog().unwrap();
    let brain = catalog.iter().find(|row| row.id == "brain").unwrap();
    assert_eq!(brain.name_ko, "브레인");
    assert_eq!(brain.name_en, "Brain");
    assert_eq!(
        brain.blurb_en,
        "Links what it learns from meetings and chats. Finds hidden connections too."
    );
    assert_eq!(brain.tint, 0x9b7bff);
    assert_eq!(
        brain.try_prompt_en.as_deref(),
        Some("Search my memory for recent project notes and organize them")
    );
    let ears = catalog.iter().find(|row| row.id == "ears").unwrap();
    assert_eq!(ears.try_prompt_ko, None);
}

#[test]
fn environment_json_accepts_the_host_report() {
    let json = serde_json::json!({
        "anthropicKey": true,
        "openaiKey": false,
        "connectors": { "GMAIL": true },
        "screenRecording": true,
        "dayTracker": false
    });
    let environment: SkillEnvironment = serde_json::from_value(json).unwrap();
    assert!(environment.anthropic_key);
    assert!(!environment.openai_key);
    assert!(environment.connector("GMAIL"));
    assert!(!environment.connector("GOOGLECALENDAR"));
    assert!(environment.screen_recording);
    assert!(!environment.day_tracker);
}

#[test]
fn requirement_json_is_tagged_for_the_bindings() {
    use arca_skills::Requirement;
    assert_eq!(
        serde_json::to_value(Requirement::Anthropic).unwrap(),
        serde_json::json!({ "kind": "anthropic" })
    );
    assert_eq!(
        serde_json::to_value(Requirement::Connector {
            slug: "GMAIL".to_owned()
        })
        .unwrap(),
        serde_json::json!({ "kind": "connector", "slug": "GMAIL" })
    );
    assert_eq!(
        serde_json::to_value(Requirement::ScreenRecording).unwrap(),
        serde_json::json!({ "kind": "screenRecording" })
    );
}

fn service() -> SkillsService {
    SkillsService::open_in_memory().expect("in-memory store opens")
}
