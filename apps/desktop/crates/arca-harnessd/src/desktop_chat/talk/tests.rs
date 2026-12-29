use super::*;
use std::path::Path as FsPath;

fn config(path: &FsPath) -> Value {
    let binary = FsPath::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/talk-claude.py");
    json!({"providers":[{"driver":"claudeAgent", "instanceId":"launcher", "enabled":true, "installed":true,
        "auth":{"status":"authenticated","type":"max","claudeSubscriptionRoute":"subscription"},
        "models":[{"slug":"sonnet"},{"slug":"claude-haiku-5-5"}]}],
        "settings":{"providerInstances":{"launcher":{"config":{"binaryPath":binary,"homePath":path}}}}})
}

fn service(path: &FsPath) -> App {
    Arc::new(Service {
        #[cfg(target_os = "macos")]
        share: Default::default(),
        voice_sessions: Default::default(),
        turns: Default::default(),
        engine: Mutex::new(None),
        engine_child: Default::default(),
        idle: Default::default(),
        state: path.to_owned(),
        owner: "test".into(),
        binary: path.join("unused"),
        git_card_engine: false,
        checkpoint_writes: Default::default(),
        briefing: super::super::briefing::Briefing::for_tests(
            path,
            Arc::new(
                brain::Memory::open(&path.join("brain.sqlite3"), path.join("memory-thread"))
                    .unwrap(),
            ),
            "test",
        ),
        memory: Arc::new(
            brain::Memory::open(&path.join("brain.sqlite3"), path.join("memory-thread")).unwrap(),
        ),
        calendar: calendar::Calendar::with_provider(
            Arc::new(calendar::tests_support::Refusing),
            path.join("calendar-writes.json"),
        ),
    })
}

#[test]
fn never_selects_custom_endpoint_or_unverified_plan() {
    let mut cfg = config(FsPath::new("/unused"));
    for (route, endpoint) in [
        (json!("customServer"), Value::Null),
        (json!("subscription"), json!("https://gateway.invalid")),
        (json!("other"), Value::Null),
        (Value::Null, Value::Null),
    ] {
        cfg["providers"][0]["auth"]["claudeSubscriptionRoute"] = route;
        cfg["providers"][0]["auth"]["endpoint"] = endpoint;
        assert!(candidates(&cfg, &Open::default()).is_empty());
    }
}

#[tokio::test]
async fn a_stale_subscription_snapshot_cannot_release_even_the_warmup() {
    let dir = tempfile::tempdir().unwrap();
    let app = service(dir.path());
    let cfg = config(dir.path());
    for mode in ["key", "gateway", "tools"] {
        std::fs::write(dir.path().join("mode"), mode).unwrap();
        let ready = open_ready(&app, "test", &cfg, &Open::default(), &mut Vec::new())
            .await
            .unwrap();
        assert!(ready.is_none());
        assert!(!dir.path().join("requests").exists());
    }
}

async fn message(app: &App, text: &str, summary: Option<&str>) -> String {
    let response = turn(
        State(app.clone()),
        Path("test".into()),
        Json(Utterance {
            text: text.into(),
            summary_language: summary.map(str::to_owned),
        }),
    )
    .await
    .unwrap();
    let body = axum::body::to_bytes(response.into_body(), 8192)
        .await
        .unwrap();
    String::from_utf8(body.to_vec()).unwrap()
}

#[tokio::test]
async fn claude_only_streams_speech_and_hands_off_work_on_one_warm_session() {
    let dir = tempfile::tempdir().unwrap();
    std::fs::write(dir.path().join("mode"), "ok").unwrap();
    let app = service(dir.path());
    let ready = open_ready(
        &app,
        "test",
        &config(dir.path()),
        &Open::default(),
        &mut Vec::new(),
    )
    .await
    .unwrap()
    .unwrap();
    assert_eq!(ready["model"], "claude-haiku-5-5");
    assert_eq!(ready["provider"], "launcher");
    let hello = message(&app, "안녕하세요", None).await;
    assert_eq!(
        hello,
        "event: text\ndata: \"안녕\"\n\nevent: text\ndata: \"!\"\n\nevent: done\ndata: null\n\n"
    );
    assert_eq!(
        message(&app, "Edit the project.", None).await,
        "event: work\ndata: null\n\n"
    );
    assert!(
        message(&app, "project result", Some("ko"))
            .await
            .contains("data: \"완료\"")
    );
    assert!(
        message(&app, "Repeat W.", None)
            .await
            .starts_with("event: text\ndata: \"W\"")
    );
    let log = std::fs::read_to_string(dir.path().join("requests")).unwrap();
    let requests: Vec<(u32, String)> = log
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    let pid = requests[0].0;
    assert_eq!(requests[0].1, "Say OK.");
    assert_eq!(
        requests
            .iter()
            .filter(|(p, _)| *p == pid)
            .map(|(_, t)| t.as_str())
            .collect::<Vec<_>>(),
        ["Say OK.", "안녕하세요", "Edit the project.", "Repeat W."]
    );
    assert_eq!(requests.len(), 5);
    let _ = close(State(app.clone()), Path("test".into())).await;
    assert!(app.voice_sessions.lock().await.is_empty());
}
