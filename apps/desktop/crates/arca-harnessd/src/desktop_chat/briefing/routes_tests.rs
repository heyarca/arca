//! The settings API and the old read-only chat, called the way the daemon's router calls them.
use super::super::evidence::WeatherLocation;
use super::super::schedule::TestClock;
use super::super::tests_support::{FakeSources, Told, memory_in};
use super::super::{Briefing, RESERVED_THREAD};
use super::*;
use crate::desktop_chat::{App, Service, calendar, delete, detail, list, threads, turns};
use axum::extract::Path;
use std::sync::Arc;

/// 2026-12-01 08:00 UTC.
const MORNING: i64 = 1_796_112_000_000;

struct Fixture {
    _dir: tempfile::TempDir,
    s: App,
    told: Arc<Told>,
    sources: Arc<FakeSources>,
}

fn fixture() -> Fixture {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path();
    let memory = memory_in(path);
    let b = Briefing::for_tests(path, memory.clone(), "local");
    let (told, sources) = (
        Arc::new(Told::default()),
        FakeSources::new(Default::default()),
    );
    b.set_clock(Arc::new(TestClock::at(MORNING)));
    b.set_notifier(told.clone());
    b.set_sources(sources.clone());
    let s = Arc::new(Service {
        #[cfg(target_os = "macos")]
        share: Default::default(),
        state: path.to_owned(),
        owner: "local".into(),
        // There is no engine here, and nothing below may need one.
        binary: path.join("t3"),
        git_card_engine: false,
        checkpoint_writes: Default::default(),
        turns: Default::default(),
        engine: tokio::sync::Mutex::new(None),
        engine_child: Default::default(),
        idle: Default::default(),
        memory,
        briefing: b.clone(),
        voice_sessions: Default::default(),
        calendar: calendar::Calendar::with_provider(
            Arc::new(calendar::tests_support::Refusing),
            path.join("calendar-writes.json"),
        ),
    });
    b.attach(s.clone());
    Fixture {
        _dir: dir,
        s,
        told,
        sources,
    }
}

async fn read(response: Response) -> (u16, Value) {
    let status = response.status().as_u16();
    let body = axum::body::to_bytes(response.into_body(), 1 << 20).await;
    (
        status,
        serde_json::from_slice(&body.unwrap()).unwrap_or_default(),
    )
}

impl Fixture {
    fn state(&self) -> Value {
        state_json(&self.s.briefing).unwrap()
    }
    async fn save(&self, revision: i64, settings: Value) -> (u16, Value) {
        let body = json!({"expectedRevision":revision,"settings":settings});
        let body = Json(serde_json::from_value(body).unwrap());
        read(update_settings(State(self.s.clone()), body).await.unwrap()).await
    }
    async fn run(&self, command: &str) -> (u16, Value) {
        let body = Json(serde_json::from_value(json!({ "commandId": command })).unwrap());
        read(run_now(State(self.s.clone()), body).await.unwrap()).await
    }
    async fn clear(&self, revision: i64) -> (u16, Value) {
        let body = Json(serde_json::from_value(json!({ "expectedRevision": revision })).unwrap());
        read(clear_history(State(self.s.clone()), body).await.unwrap()).await
    }
    /// A brief an earlier version delivered.
    fn old_brief(&self) {
        let store = self.s.briefing.store.lock().unwrap();
        let meta = json!({"id":"b1","kind":"morning","sources":[{"id":"feed-1#1"}]}).to_string();
        store
            .conn
            .execute(
                "INSERT INTO briefing_messages VALUES ('b1','j1','morning:2026-11-30','morning','Arca 3.2 shipped.',?1,?2)",
                rusqlite::params![meta, MORNING - 1_000],
            )
            .unwrap();
    }
}

#[tokio::test]
async fn settings_start_on_and_a_write_is_checked_and_audited() {
    let f = fixture();
    let state = f.state();
    assert_eq!(
        (&state["revision"], &state["settings"]["enabled"]),
        (&json!(0), &json!(true))
    );
    assert!(state["nextScheduledAt"].is_string());
    assert!(
        !state["zone"].as_str().unwrap().is_empty(),
        "this Mac's own"
    );
    assert!(state["settings"].get("consentToModelProcessing").is_none());

    let (status, state) = f
        .save(0, json!({"timezone":"Asia/Seoul","enabled":false}))
        .await;
    assert_eq!((status, &state["revision"]), (200, &json!(1)));
    assert_eq!(state["zone"], "Asia/Seoul");
    assert_eq!(state["nextScheduledAt"], Value::Null);
    assert_eq!(
        state["settingsAudit"][0]["fields"],
        json!(["enabled", "timezone"])
    );
    assert_eq!(f.save(0, json!({"timezone":"UTC"})).await.0, 409);
    let (status, body) = f.save(1, json!({"timezone":"Mars/Olympus"})).await;
    assert_eq!((status, &body["code"]), (400, &json!("badRequest")));
    assert_eq!(f.state()["revision"], 1);
}

#[tokio::test]
async fn send_now_is_one_event_per_command() {
    let f = fixture();
    let (status, event) = f.run("cmd-1").await;
    assert_eq!(
        (status, &event["kind"], &event["status"]),
        (200, &json!("morning"), &json!("waiting"))
    );
    assert_eq!(f.run("cmd-1").await.1["id"], event["id"]);
    assert_eq!(f.state()["recent"].as_array().unwrap().len(), 1);
    assert_eq!(f.run("a b").await.0, 400);
}

#[tokio::test]
async fn places_come_from_the_location_search_only() {
    let f = fixture();
    f.sources.places.lock().unwrap().push(WeatherLocation {
        name: "Yeouido".into(),
        latitude: 37.5219,
        longitude: 126.9245,
    });
    let of = |q: &str| locations(State(f.s.clone()), Query(LocationsQuery { q: q.into() }));
    let (status, list) = read(of("여의도").await.unwrap()).await;
    assert_eq!((status, &list[0]["name"]), (200, &json!("Yeouido")));
    assert_eq!(read(of("y").await.unwrap()).await.0, 400);
}

#[tokio::test]
async fn the_old_briefings_chat_stays_readable_and_takes_nothing_new() {
    let f = fixture();
    let rows = || async { list(State(f.s.clone())).await.unwrap().0 };
    assert_eq!(
        rows().await,
        json!([]),
        "a profile without old briefs has no such chat"
    );
    f.old_brief();
    let row = &rows().await[0];
    assert_eq!(
        (&row["id"], &row["briefing"]),
        (&json!(RESERVED_THREAD), &json!(true))
    );
    assert_eq!(row["messages"], json!([]));
    let id = || Path(RESERVED_THREAD.to_owned());
    let view = detail(State(f.s.clone()), id()).await.unwrap().0;
    assert_eq!(view["messages"][0]["markdown"], "Arca 3.2 shipped.");
    assert_eq!(
        view["messages"][0]["briefing"]["sources"][0]["id"],
        "feed-1#1"
    );

    let send = serde_json::from_value(json!({"text":"hi","messageId":"m-1"})).unwrap();
    let sent = turns::send(State(f.s.clone()), id(), None, Json(send)).await;
    assert_eq!(sent.unwrap().status(), StatusCode::BAD_REQUEST);
    let stopped = turns::stop(State(f.s.clone()), id()).await.unwrap();
    assert_eq!(stopped.status(), StatusCode::BAD_REQUEST);
    let rename = serde_json::from_value(json!({"action":"rename","title":"x"})).unwrap();
    let managed = threads::manage(State(f.s.clone()), id(), Json(rename)).await;
    assert_eq!(managed.unwrap().status(), StatusCode::BAD_REQUEST);
    assert_eq!(
        delete(State(f.s.clone()), id()).await.unwrap().0,
        Value::Null
    );
    assert_eq!(rows().await.as_array().unwrap().len(), 1);

    assert_eq!(f.clear(7).await.0, 409);
    let (status, state) = f.clear(0).await;
    assert_eq!((status, &state["oldMessages"]), (200, &json!(0)));
    assert_eq!(
        state["settingsAudit"][0]["fields"],
        json!(["historyCleared"])
    );
    assert_eq!(rows().await, json!([]));
    let told = f.told.0.lock().unwrap();
    assert_eq!((told[0].0.as_str(), told[0].2), (RESERVED_THREAD, false));
}
