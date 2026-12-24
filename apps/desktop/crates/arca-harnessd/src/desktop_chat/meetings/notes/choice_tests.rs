//! Which AI writes the notes, and what a recording says when none can.
use super::*;
use crate::desktop_chat::meetings::tests::{fixture, service_with};
use tempfile::tempdir;

fn service(path: &FsPath) -> MeetingsApp {
    service_with(path, share::Share::new(Arc::new(share::Offline)))
}
fn chatgpt() -> Value {
    json!({"instanceId":"codex","driver":"codex","enabled":true,"installed":true,"status":"ready",
        "auth":{"status":"authenticated","type":"chatgpt","subscriptionSharing":true},
        "supportedRuntimeModes":["approval-required","full-access"],
        "models":[{"slug":"gpt-metered","name":"GPT · API","isDefault":true},
            {"slug":"gpt-small","name":"GPT small"},
            {"slug":"gpt-everyday","name":"GPT everyday","isDefault":true}]})
}
fn claude() -> Value {
    json!({"instanceId":"claudeAgent","driver":"claudeAgent","enabled":true,"installed":true,"status":"ready",
        "auth":{"status":"authenticated","type":"max"},
        "models":[{"slug":"claude-sonnet","name":"Sonnet","isDefault":true},
            {"slug":DEFAULT_NOTE_MODEL,"name":"Opus"}]})
}
fn api_key() -> Value {
    json!({"instanceId":"claude-api","driver":"claudeAgent","enabled":true,"installed":true,"status":"ready",
        "auth":{"status":"authenticated","type":"apiKey"},
        "models":[{"slug":DEFAULT_NOTE_MODEL,"name":"Opus","isDefault":true}]})
}
fn signed_out() -> Value {
    json!({"instanceId":"codex","driver":"codex","enabled":true,"installed":true,"status":"ready",
        "auth":{"status":"unauthenticated"},"models":[{"slug":"gpt-everyday","isDefault":true}]})
}

/// A recording whose transcript is saved, processed with these providers signed in.
async fn finish(s: &MeetingsApp, providers: Value) -> Meeting {
    *s.note_catalog.lock().unwrap() = Some(json!({"providers": providers}));
    s.set_model_call(|prompt| {
        assert!(prompt.contains("I will send the report."));
        Ok(json!({"title":"Report","tldr":"- It goes out.","topics":[],"decisions":[],"promises":[]})
            .to_string())
    });
    let mut m = fixture(s);
    m.notes = None;
    (m.provider, m.model) = (None, None);
    m.phase = Phase::Transcribing;
    s.save(&m).unwrap();
    run_job(s, &mut m, NotesRun::Automatic).await;
    s.get(m.id).unwrap()
}
fn outcomes(s: &MeetingsApp) -> Vec<String> {
    let events = s.meeting_events.lock().unwrap();
    let outcome = |line: &String| {
        let event: Value = serde_json::from_str(line.strip_prefix("chat-event ").unwrap()).unwrap();
        event["outcome"].as_str().unwrap().to_owned()
    };
    events.iter().map(outcome).collect()
}

#[tokio::test]
async fn someone_with_only_chatgpt_gets_notes_from_its_own_default_model() {
    let dir = tempdir().unwrap();
    let s = service(dir.path());
    let m = finish(&s, json!([api_key(), chatgpt()])).await;
    assert!(m.phase == Phase::Complete, "{:?}", m.error);
    assert_eq!(m.provider.as_deref(), Some("codex"));
    // Not the usage-billed row, though the provider prefers that one too.
    assert_eq!(m.model.as_deref(), Some("gpt-everyday"));
    assert_eq!(m.notes.unwrap().title, "Report");
    // Using what is connected is not a choice the person made.
    assert!(s.note_model().unwrap().is_none());
    assert_eq!(outcomes(&s), ["notes"]);
}

#[tokio::test]
async fn the_usual_model_wins_wherever_it_is_connected() {
    let dir = tempdir().unwrap();
    let s = service(dir.path());
    let m = finish(&s, json!([chatgpt(), claude()])).await;
    assert_eq!(m.provider.as_deref(), Some("claudeAgent"));
    assert_eq!(m.model.as_deref(), Some(DEFAULT_NOTE_MODEL));
}

#[tokio::test]
async fn without_any_ai_the_transcript_is_ready_and_says_what_to_do() {
    for providers in [json!([]), json!([signed_out(), api_key()])] {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let m = finish(&s, providers).await;
        assert!(m.phase == Phase::TranscriptReady);
        assert_eq!(m.next_step, Some(NextStep::ConnectAi));
        assert_eq!(m.error.as_deref(), Some(NOTES_NEED_AI));
        assert_eq!(m.segments.len(), 1);
        assert!(m.notes.is_none() && m.model.is_none());
        assert_eq!(outcomes(&s), ["transcript"]);
    }
}

#[tokio::test]
async fn a_saved_choice_that_is_unavailable_is_never_replaced() {
    for providers in [json!([claude()]), json!([])] {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let path = s.dir.join("note-model.json");
        let choice = br#"{"provider":"codex","model":"gpt-everyday"}"#;
        fs::write(&path, choice).unwrap();
        let m = finish(&s, providers).await;
        assert!(m.phase == Phase::TranscriptReady);
        assert_eq!(m.next_step, Some(NextStep::ChooseModel));
        assert_eq!(m.error.as_deref(), Some(NOTE_MODEL_NOT_READY));
        assert!(m.notes.is_none() && m.model.is_none());
        assert_eq!(fs::read(path).unwrap(), choice);
    }
    // The same choice is used once its account is back.
    let dir = tempdir().unwrap();
    let s = service(dir.path());
    let choice = br#"{"provider":"codex","model":"gpt-small"}"#;
    fs::write(s.dir.join("note-model.json"), choice).unwrap();
    let m = finish(&s, json!([claude(), chatgpt()])).await;
    assert_eq!(m.model.as_deref(), Some("gpt-small"));
}

#[tokio::test]
async fn a_choice_that_cannot_be_read_asks_for_a_new_one() {
    let dir = tempdir().unwrap();
    let s = service(dir.path());
    fs::write(s.dir.join("note-model.json"), b"{not json").unwrap();
    let m = finish(&s, json!([claude()])).await;
    assert!(m.phase == Phase::TranscriptReady);
    assert_eq!(m.next_step, Some(NextStep::ChooseModel));
}

#[tokio::test]
async fn sign_ins_the_engine_still_checks_are_waited_for() {
    let mut starting = claude();
    starting["auth"] = json!({"status":"unknown"});
    starting["status"] = json!("checking");
    let round = std::sync::atomic::AtomicUsize::new(0);
    let read = || {
        let n = round.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let providers = match n {
            0..20 => json!([chatgpt(), starting]),
            _ => json!([chatgpt(), claude()]),
        };
        async move { Ok(json!({"providers": providers})) }
    };
    assert_eq!(route(None, read).await.unwrap().model, DEFAULT_NOTE_MODEL);
    // One that never answers does not hold the notes back for good.
    let read = || async { Ok(json!({"providers":[starting, chatgpt()]})) };
    assert_eq!(route(None, read).await.unwrap().model, "gpt-everyday");
}

#[tokio::test]
async fn an_engine_problem_can_be_retried_and_its_text_stays_out_of_the_recording() {
    let read = || async { Err(Failure("Provider said: I will send the report.")) };
    let stopped = route(None, read).await.unwrap_err();
    assert_eq!(stopped.step, NextStep::TryAgain);
    assert_eq!(stopped.reason, NOTES_NOT_WRITTEN);
    assert_eq!(stopped.log, "the AI provider reported an error");
    let known = no_answer(Failure("engine startup timed out"));
    assert_eq!(known.log, "engine startup timed out");
}

#[tokio::test]
async fn a_recording_stuck_as_failed_opens_with_its_transcript_and_is_not_rewritten() {
    let dir = tempdir().unwrap();
    let s = service(dir.path());
    let mut m = fixture(&s);
    m.notes = None;
    m.phase = Phase::Failed;
    m.error =
        Some("Select a signed-in subscription or explicitly choose a usage-billed model".into());
    let mut file = json!(m);
    file.as_object_mut().unwrap().remove("nextStep");
    let path = s.folder(m.id).join("meeting.json");
    fs::write(&path, file.to_string()).unwrap();
    // One without a transcript did fail.
    let mut empty = fixture(&s);
    (empty.notes, empty.phase) = (None, Phase::Failed);
    empty.segments = vec![];
    s.save(&empty).unwrap();
    let before = fs::read(&path).unwrap();

    let _router = router(s.chat.clone()).unwrap();
    let Json(shown) = detail(State(s.clone()), Path(m.id), None).await.unwrap();
    assert_eq!(shown["meeting"]["phase"], "transcriptReady");
    assert_eq!(shown["meeting"]["nextStep"], "tryAgain");
    let Json(rows) = list(State(s.clone())).await.unwrap();
    let phase = |id: Uuid| {
        let rows = rows["meetings"].as_array().unwrap();
        rows.iter().find(|r| r["id"] == json!(id)).unwrap()["phase"].clone()
    };
    assert_eq!(phase(m.id), "transcriptReady");
    assert_eq!(phase(empty.id), "failed");
    assert_eq!(fs::read(&path).unwrap(), before);
    assert!(s.meeting_events.lock().unwrap().is_empty());
}
