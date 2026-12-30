// Exercise the packaged daemon entry point with no engine reachable. Existing
// thread metadata and the empty profile must both work before the first task.
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[path = "support/isolation.rs"]
mod isolation;

#[tokio::test]
async fn authenticated_history_does_not_launch_an_engine() {
    let profile = tempfile::tempdir().unwrap();
    let inherited = tempfile::tempdir().unwrap();
    let other_db = inherited.path().join("brain.sqlite3");
    arca_brain::BrainStore::open(&other_db)
        .unwrap()
        .create_entity(
            &arca_brain::Commit::new("test", "foreign", "f"),
            arca_brain::EntityKind::Person,
            "Other profile",
        )
        .unwrap();
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_arca-harnessd"))
        .env("ARCA_BRAIN_DB", &other_db)
        .arg("--desktop-chat")
        .arg(profile.path())
        .arg(profile.path().join("no-engine"))
        .arg("local")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let bearer = "ac".repeat(32);
    let mut input = child.stdin.take().unwrap();
    input.write_all(bearer.as_bytes()).await.unwrap();
    drop(input);
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let ready = tokio::time::timeout(Duration::from_secs(5), lines.next_line())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let port = ready
        .strip_prefix("listening ")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    let url = format!("http://127.0.0.1:{port}/v3/chat/threads");
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    assert_eq!(http.get(&url).send().await.unwrap().status(), 401);
    let rows = || async {
        http.get(&url)
            .bearer_auth(&bearer)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json::<serde_json::Value>()
            .await
            .unwrap()
    };
    assert_eq!(rows().await, serde_json::json!([]));
    let saved = serde_json::json!([{"id":"old-thread","title":"From the previous launch"}]);
    std::fs::write(profile.path().join("thread-list.json"), saved.to_string()).unwrap();
    assert_eq!(rows().await, saved);
    let first_task = http
        .get(format!("http://127.0.0.1:{port}/v3/chat/providers"))
        .bearer_auth(&bearer)
        .send()
        .await
        .unwrap();
    assert_eq!(first_task.status(), 503);
    let read = |path: &'static str| {
        let (http, bearer) = (http.clone(), bearer.clone());
        async move {
            http.get(format!("http://127.0.0.1:{port}{path}"))
                .bearer_auth(&bearer)
                .send()
                .await
                .unwrap()
                .error_for_status()
                .unwrap()
                .json::<serde_json::Value>()
                .await
                .unwrap()
        }
    };
    // The World screen's skills come from the built-in catalog, no engine needed.
    let skills = read("/v3/skills").await;
    assert_eq!(skills.as_array().unwrap().len(), arca_skills::SKILLS.len());
    assert_eq!(skills[0]["nameEn"], "Brain");
    // Connect's people come from the local brain: empty first, then what meeting notes added.
    assert_eq!(read("/v3/brain/people").await, serde_json::json!([]));
    let brain = arca_brain::BrainStore::open(&profile.path().join("brain.sqlite3")).unwrap();
    brain
        .create_entity(
            &arca_brain::Commit::new("test", "person-1", "h1"),
            arca_brain::EntityKind::Person,
            "Yeo Joonho",
        )
        .unwrap();
    let people = read("/v3/brain/people").await;
    assert_eq!(people[0]["name"], "Yeo Joonho");
    assert_eq!(people[0]["openPromises"], 0);
    assert_eq!(
        read("/v3/brain/promises").await,
        serde_json::json!({"open":0,"done":0,"broken":0,"snoozed":0,"asks":{"kept":0,"missed":0}})
    );
    let commit = |tag: &str| arca_brain::Commit::new("test", tag, tag);
    let other = brain
        .create_entity(&commit("person-2"), arca_brain::EntityKind::Person, "Alice")
        .unwrap()
        .value;
    let event = brain
        .record_event(
            &commit("source"),
            arca_brain::NewEvent {
                channel: arca_brain::EventChannel::Meeting,
                source_account: "local".into(),
                source_object: "meeting".into(),
                source_revision: "1".into(),
                segment_key: "1".into(),
                thread_key: None,
                occurred_at: 1,
                trust: arca_brain::EventTrust::Direct,
                source_ref: serde_json::json!({}),
                content_hash: "sample".into(),
            },
        )
        .unwrap()
        .value;
    brain
        .add_promise(
            &commit("promise"),
            arca_brain::NewPromise {
                commitment_key: "first".into(),
                promisor_id: people[0]["id"].as_str().unwrap().into(),
                beneficiary_id: other.id,
                action: "Review".into(),
                source_event_id: event.id,
                source_span: arca_brain::SourceSpan::Record,
                due: None,
            },
            None,
        )
        .unwrap();
    let people = read("/v3/brain/people").await;
    assert_eq!(people.as_array().unwrap().len(), 2);
    assert!(
        people
            .as_array()
            .unwrap()
            .iter()
            .all(|person| person["openPromises"] == 1)
    );
    assert_eq!(read("/v3/brain/promises").await["open"], 1);
    // Only local dates of actual messages in live threads count.
    assert_eq!(read("/v3/chat/activity-days").await, serde_json::json!([]));
    let dir = profile.path().join("engine/userdata");
    std::fs::create_dir_all(&dir).unwrap();
    let db = rusqlite::Connection::open(dir.join("statev2.sqlite")).unwrap();
    db.execute_batch(
        "CREATE TABLE orchestration_v2_projection_messages(thread_id, role, created_at);
        CREATE TABLE orchestration_v2_projection_threads(thread_id, deleted_at);
        INSERT INTO orchestration_v2_projection_threads VALUES ('chat',NULL),('deleted','y');
        INSERT INTO orchestration_v2_projection_messages VALUES
        ('chat','user','2026-11-02T12:00:00'),('chat','assistant','2026-11-02T12:01:00'),
        ('chat','assistant','2026-11-03T12:00:00'),('chat','system','2026-11-04T12:00:00'),
        ('deleted','user','2026-11-05T12:00:00');",
    )
    .unwrap();
    db.execute_batch(
        "CREATE TABLE orchestration_v2_projection_runs(thread_id, status);
        INSERT INTO orchestration_v2_projection_runs VALUES ('chat','waiting');",
    )
    .unwrap();
    let deferred = http
        .post(format!(
            "http://127.0.0.1:{port}/v3/memory/days/2026-11-02/summary"
        ))
        .bearer_auth(&bearer)
        .json(&serde_json::json!({}))
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap()
        .json::<serde_json::Value>()
        .await
        .unwrap();
    assert_eq!(deferred["deferred"], true);
    let expected_days = ["2026-11-02T12:00:00", "2026-11-03T12:00:00"].map(|stamp| {
        db.query_row("SELECT date(?1, 'localtime')", [stamp], |row| {
            row.get::<_, String>(0)
        })
        .unwrap()
    });
    assert_eq!(
        read("/v3/chat/activity-days").await,
        serde_json::json!(expected_days)
    );
    child.kill().await.unwrap();
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn a_moved_account_keeps_its_gmail_profile() {
    let home = tempfile::tempdir().unwrap();
    let state = home.path().join(".arca/u/0/state");
    std::fs::create_dir_all(&state).unwrap();
    let account = home.path().join("chat").join("a1".repeat(32));
    // No sign-in was handed over, so a valid profile stops at "disconnected" without a request.
    // An invalid one is refused before that.
    for (account, issue) in [(Some(&account), "disconnected"), (None, "scopeChanged")] {
        let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_arca-harnessd"))
            .env("HOME", home.path())
            .arg("--desktop-chat")
            .arg(&state)
            .arg(home.path().join("no-engine"))
            .arg("owner-1")
            .args(account)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let bearer = "ac".repeat(32);
        let mut input = child.stdin.take().unwrap();
        input.write_all(bearer.as_bytes()).await.unwrap();
        drop(input);
        let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
        let ready = tokio::time::timeout(Duration::from_secs(5), lines.next_line())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let port = ready.strip_prefix("listening ").unwrap();
        let status = reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .get(format!("http://127.0.0.1:{port}/v3/memory/gmail"))
            .bearer_auth(&bearer)
            .send()
            .await
            .unwrap()
            .json::<serde_json::Value>()
            .await
            .unwrap();
        assert_eq!(status["issue"], issue);
        child.kill().await.unwrap();
    }
}

// The gestures route and the Memory reads run on the local Brain alone, with
// no engine: remember dedupes by command id and shows up in Memory search.
#[tokio::test]
async fn gestures_route_remembers_and_dedupes_without_an_engine() {
    let profile = tempfile::tempdir().unwrap();
    let ignored = profile.path().join("ignored-override.sqlite3");
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_arca-harnessd"))
        .arg("--desktop-chat")
        .arg(profile.path())
        .arg(profile.path().join("no-engine"))
        .arg("local")
        .env("ARCA_BRAIN_DB", &ignored)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let bearer = "bd".repeat(32);
    let mut input = child.stdin.take().unwrap();
    input.write_all(bearer.as_bytes()).await.unwrap();
    drop(input);
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let ready = tokio::time::timeout(Duration::from_secs(5), lines.next_line())
        .await
        .unwrap()
        .unwrap()
        .unwrap();
    let port: u16 = ready.strip_prefix("listening ").unwrap().parse().unwrap();
    let base = format!("http://127.0.0.1:{port}");
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let dir = profile.path().join("engine/userdata");
    std::fs::create_dir_all(&dir).unwrap();
    let db = rusqlite::Connection::open(dir.join("statev2.sqlite")).unwrap();
    db.execute_batch(
        "CREATE TABLE orchestration_v2_projection_messages(thread_id, message_id, payload_json);
        CREATE TABLE orchestration_v2_projection_threads(thread_id, deleted_at);
        INSERT INTO orchestration_v2_projection_threads VALUES ('t1',NULL);",
    )
    .unwrap();
    let message = serde_json::json!({"id":"m1","threadId":"t1","role":"assistant","createdBy":"agent","creationSource":"provider",
        "updatedAt":"r1","text":"Ship the beta on Friday","streaming":false});
    db.execute(
        "INSERT INTO orchestration_v2_projection_messages VALUES ('t1','m1',?1)",
        [message.to_string()],
    )
    .unwrap();
    let gesture = |command: &str, quote: &str| {
        serde_json::json!({
            "kind": "highlight", "commandId": command, "collectionId": "chat", "action": "remember",
            "target": {"author":"user","threadId": "t1", "messageId": "m1", "sourceRevision": "r1",
                       "startByte": 0, "endByte": quote.len(), "quote": quote}
        })
    };
    let post = |body: serde_json::Value| {
        let request = http
            .post(format!("{base}/v3/gestures"))
            .bearer_auth(&bearer)
            .json(&body);
        async move { request.send().await.unwrap() }
    };
    assert_eq!(
        http.post(format!("{base}/v3/gestures"))
            .json(&gesture("c1", "x"))
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    let first: serde_json::Value = post(gesture("c1", "Ship the beta on Friday"))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(first["status"], "accepted");
    let duplicate: serde_json::Value = post(gesture("different-id", "Ship the beta on Friday"))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(first["memoryRef"], duplicate["memoryRef"]);
    let writings: serde_json::Value = http
        .get(format!("{base}/v3/memory/writings"))
        .bearer_auth(&bearer)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(writings["writings"], serde_json::json!([]));
    let mut stale = gesture("stale", "Ship the beta on Friday");
    stale["target"]["sourceRevision"] = "old".into();
    assert_eq!(post(stale).await.status(), 400);
    let replay: serde_json::Value = post(gesture("c1", "Ship the beta on Friday"))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(replay["status"], "deduplicated");
    assert_eq!(replay["gestureId"], first["gestureId"]);
    assert_eq!(post(gesture("c1", "Something else")).await.status(), 409);
    let mut bad = gesture("c2", "x");
    bad["action"] = "shout".into();
    assert_eq!(post(bad).await.status(), 400);
    let found: serde_json::Value = http
        .get(format!("{base}/v3/memory/search?q=beta"))
        .bearer_auth(&bearer)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(found["claims"][0]["value"], "Ship the beta on Friday");
    assert_eq!(found["claims"][0]["predicate"], "note");
    let index: serde_json::Value = http
        .get(format!("{base}/v3/memory"))
        .bearer_auth(&bearer)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(index["ownerId"].is_string());
    assert!(!ignored.exists());
    assert!(profile.path().join("brain.sqlite3").is_file());
    child.kill().await.unwrap();
}

#[tokio::test]
async fn quit_reaps_engine_during_readiness_and_catalog() {
    let profile = tempfile::tempdir().unwrap();
    let engine =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/idle-engine.py");
    let bearer = "dc".repeat(32);
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let limit = Duration::from_secs(10);

    // The same profile must reopen after each interrupted engine operation.
    for phase in ["readiness", "catalog", "ready"] {
        let stall = profile.path().join(format!("stall-{phase}"));
        if phase == "readiness" {
            std::fs::write(&stall, "").unwrap();
        }
        let mut daemon = tokio::process::Command::new(env!("CARGO_BIN_EXE_arca-harnessd"))
            .arg("--desktop-chat")
            .arg(profile.path())
            .arg(&engine)
            .arg("local")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .kill_on_drop(true)
            .spawn()
            .unwrap();
        let mut stdin = daemon.stdin.take().unwrap();
        stdin.write_all(bearer.as_bytes()).await.unwrap();
        drop(stdin);
        let line = tokio::time::timeout(
            limit,
            BufReader::new(daemon.stdout.take().unwrap())
                .lines()
                .next_line(),
        )
        .await
        .unwrap()
        .unwrap()
        .unwrap();
        let port = line.strip_prefix("listening ").unwrap();
        let url = format!("http://127.0.0.1:{port}/v3/chat/providers");
        let request = http.get(&url).bearer_auth(&bearer);
        let pid = if phase == "ready" {
            let response = tokio::time::timeout(limit, request.send())
                .await
                .unwrap()
                .unwrap();
            assert!(response.status().is_success());
            None
        } else {
            // The background route takes the engine state lock during its catalog RPC.
            let request = if phase == "catalog" {
                let warmed = tokio::time::timeout(limit, request.send())
                    .await
                    .unwrap()
                    .unwrap();
                assert!(warmed.status().is_success());
                std::fs::write(&stall, "").unwrap();
                http.get(format!("{url}?background=true"))
                    .bearer_auth(&bearer)
            } else {
                request
            };
            let pending = tokio::spawn(request.send());
            let marker = profile.path().join(format!("waiting-{phase}"));
            let pid: libc::pid_t = tokio::time::timeout(limit, async {
                loop {
                    if let Ok(pid) = std::fs::read_to_string(&marker)
                        && let Ok(pid) = pid.parse()
                    {
                        break pid;
                    }
                    tokio::time::sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .unwrap();
            assert!(!pending.is_finished());
            Some((pid, pending))
        };

        let daemon_pid = daemon.id().unwrap() as libc::pid_t;
        assert_eq!(unsafe { libc::kill(daemon_pid, libc::SIGTERM) }, 0);
        let status = tokio::time::timeout(limit, daemon.wait()).await.unwrap();
        if let Some((pid, pending)) = pid {
            pending.abort();
            let still_running = unsafe { libc::kill(pid, 0) } == 0;
            if still_running {
                // Clean up only this test fixture if the regression reappears.
                unsafe { libc::kill(pid, libc::SIGKILL) };
            }
            assert!(!still_running, "{phase} left its engine running");
            std::fs::remove_file(stall).unwrap();
        }
        assert!(
            status.unwrap().success(),
            "daemon failed to quit during {phase}"
        );
    }
}
