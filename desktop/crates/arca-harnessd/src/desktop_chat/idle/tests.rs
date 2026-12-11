use super::*;
use std::path::Path as FsPath;

const TIMEOUT: Duration = Duration::from_secs(15 * 60);

async fn fixture() -> (tempfile::TempDir, App, rusqlite::Connection) {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let memory = Arc::new(
        brain::Memory::open(&path.join("brain.sqlite3"), path.join("memory-thread")).unwrap(),
    );
    let s = Arc::new(Service {
        state: path.to_owned(),
        owner: "local".into(),
        binary: FsPath::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/idle-engine.py"),
        git_card_engine: false,
        checkpoint_writes: Default::default(),
        turns: Default::default(),
        engine: Mutex::new(None),
        engine_child: Default::default(),
        idle: Default::default(),
        briefing: briefing::Briefing::for_tests(path, memory.clone(), "local"),
        memory,
        voice_sessions: Default::default(),
        calendar: calendar::Calendar::with_provider(
            Arc::new(calendar::tests_support::Refusing),
            path.join("calendar-writes.json"),
        ),
    });
    drop(s.engine().await.unwrap());
    let db = rusqlite::Connection::open(path.join("engine/userdata/statev2.sqlite")).unwrap();
    db.execute_batch(
        "CREATE TABLE orchestration_v2_projection_threads(thread_id, deleted_at);
         CREATE TABLE orchestration_v2_projection_runs(thread_id, status);
         CREATE TABLE orchestration_v2_projection_runtime_requests(thread_id, status, payload_json);
         INSERT INTO orchestration_v2_projection_threads VALUES ('thread',NULL);",
    )
    .unwrap();
    (dir, s, db)
}

fn age(s: &Service, elapsed: Duration) {
    s.idle.state.lock().unwrap().last = Instant::now() - elapsed;
}

async fn resident(s: &Service) -> bool {
    s.engine_child.alive().await
}

#[tokio::test]
async fn expires_only_after_the_full_timeout_and_next_request_restarts() {
    let (_dir, s, _db) = fixture().await;
    age(&s, TIMEOUT - Duration::from_secs(1));
    stop_if_idle(&s, TIMEOUT).await.unwrap();
    assert!(resident(&s).await);
    age(&s, TIMEOUT);
    stop_if_idle(&s, TIMEOUT).await.unwrap();
    assert!(!resident(&s).await);
    assert_eq!(
        list(State(s.clone())).await.unwrap().0[0]["title"],
        "Idle test"
    );
    let _ = providers(
        State(s.clone()),
        axum::extract::Query(CatalogQuery { background: true }),
    )
    .await
    .unwrap();
    assert!(!resident(&s).await);
    let _ = providers(
        State(s.clone()),
        axum::extract::Query(CatalogQuery { background: false }),
    )
    .await
    .unwrap();
    assert!(resident(&s).await);
}

#[tokio::test]
async fn active_runs_pending_question_and_detached_pty_each_hold_the_engine() {
    let (dir, s, db) = fixture().await;
    for status in ["queued", "running", "waiting"] {
        db.execute(
            "INSERT INTO orchestration_v2_projection_runs VALUES ('thread',?1)",
            [status],
        )
        .unwrap();
        age(&s, TIMEOUT);
        stop_if_idle(&s, TIMEOUT).await.unwrap();
        assert!(resident(&s).await, "{status}");
        db.execute_batch("DELETE FROM orchestration_v2_projection_runs")
            .unwrap();
    }
    db.execute(
        "INSERT INTO orchestration_v2_projection_runtime_requests VALUES ('thread','pending',?1)",
        [r#"{"responseCapability":{"type":"live"}}"#],
    )
    .unwrap();
    age(&s, TIMEOUT);
    stop_if_idle(&s, TIMEOUT).await.unwrap();
    assert!(resident(&s).await, "live question");
    db.execute_batch("DELETE FROM orchestration_v2_projection_runtime_requests")
        .unwrap();

    let pty = dir.path().join("pty");
    std::fs::write(&pty, "").unwrap();
    age(&s, TIMEOUT);
    stop_if_idle(&s, TIMEOUT).await.unwrap();
    assert!(resident(&s).await, "detached PTY");
    std::fs::remove_file(pty).unwrap();
    stop_if_idle(&s, TIMEOUT).await.unwrap();
    assert!(resident(&s).await, "quiet period starts after the PTY ends");
    age(&s, TIMEOUT);
    stop_if_idle(&s, TIMEOUT).await.unwrap();
    assert!(!resident(&s).await);
}

#[tokio::test]
async fn talk_memory_and_relay_requests_hold_the_engine() {
    let (_dir, s, _db) = fixture().await;
    talk::idle_test_session(&s).await;
    age(&s, TIMEOUT);
    stop_if_idle(&s, TIMEOUT).await.unwrap();
    assert!(resident(&s).await, "Talk");
    s.voice_sessions.lock().await.clear();
    stop_if_idle(&s, TIMEOUT).await.unwrap();

    // A queued/background memory job holds the same token used by after_turn.
    let memory = s.idle.track();
    age(&s, TIMEOUT);
    stop_if_idle(&s, TIMEOUT).await.unwrap();
    assert!(resident(&s).await, "memory");
    drop(memory);
    stop_if_idle(&s, TIMEOUT).await.unwrap();
    assert!(
        resident(&s).await,
        "quiet period starts after the memory job ends"
    );

    let entered = Arc::new(tokio::sync::Notify::new());
    let finish = Arc::new(tokio::sync::Notify::new());
    let route = Router::new()
        .route(
            "/",
            get({
                let entered = entered.clone();
                let finish = finish.clone();
                move || async move {
                    entered.notify_one();
                    finish.notified().await;
                }
            }),
        )
        .layer(axum::middleware::from_fn_with_state(
            s.clone(),
            relay_request,
        ));
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let addr = listener.local_addr().unwrap();
    let serve = tokio::spawn(async move { axum::serve(listener, route).await.unwrap() });
    let relay = tokio::spawn(async move {
        reqwest::Client::builder()
            .no_proxy()
            .build()
            .unwrap()
            .get(format!("http://{addr}"))
            .send()
            .await
            .unwrap()
    });
    entered.notified().await;
    age(&s, TIMEOUT);
    stop_if_idle(&s, TIMEOUT).await.unwrap();
    assert!(resident(&s).await, "relay");
    finish.notify_one();
    assert!(relay.await.unwrap().status().is_success());
    serve.abort();
    age(&s, TIMEOUT);
    stop_if_idle(&s, TIMEOUT).await.unwrap();
    assert!(!resident(&s).await);
}

#[cfg(feature = "relay-e2e")]
#[tokio::test]
async fn phone_relay_list_stays_cold_and_open_restarts() {
    use futures_util::{SinkExt, StreamExt};
    use tokio_tungstenite::tungstenite::Message;
    let (_dir, s, _db) = fixture().await;
    age(&s, TIMEOUT);
    stop_if_idle(&s, TIMEOUT).await.unwrap();
    let relay = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let addr = relay.local_addr().unwrap();
    let chat = chat_router(s.clone()).layer(axum::middleware::from_fn_with_state(
        s.clone(),
        relay_request,
    ));
    let routes =
        arca_relay_link::loopback_routes(chat, "fixture-owner".into(), format!("ws://{addr}/host"));
    let http = tokio::net::TcpListener::bind(("127.0.0.1", 0))
        .await
        .unwrap();
    let http_addr = http.local_addr().unwrap();
    let serve = tokio::spawn(async move { axum::serve(http, routes).await.unwrap() });
    let client = reqwest::Client::builder().no_proxy().build().unwrap();
    assert!(
        client
            .post(format!("http://{http_addr}/phone-link/session"))
            .json(&json!({"token":"d1.fixture","account":"fixture-owner"}))
            .send()
            .await
            .unwrap()
            .status()
            .is_success()
    );
    let (socket, _) = relay.accept().await.unwrap();
    let mut ws = tokio_tungstenite::accept_async(socket).await.unwrap();
    let id = "a".repeat(64);
    for (request, expected) in [("list", "threads"), ("open", "snapshot")] {
        ws.send(Message::text(
            json!({"type":request,"channel":"test","request":request,"thread":id}).to_string(),
        ))
        .await
        .unwrap();
        let response = tokio::time::timeout(Duration::from_secs(5), ws.next())
            .await
            .unwrap()
            .unwrap()
            .unwrap();
        let body: Value = serde_json::from_slice(&response.into_data()).unwrap();
        assert_eq!(body["type"], expected);
        assert_eq!(resident(&s).await, request == "open");
    }
    serve.abort();
}
