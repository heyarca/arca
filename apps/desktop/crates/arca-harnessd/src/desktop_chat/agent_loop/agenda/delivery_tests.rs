use super::super::fixture::{Fixture, codex, until};
use crate::desktop_chat::{App, Failure, idle, turns};
use axum::{
    Json,
    extract::{Path, State},
    response::Response,
};
use serde_json::json;
use std::time::Duration;

async fn send(
    s: App,
    main: String,
    mid: String,
    phone: bool,
    text: &str,
) -> Result<Response, Failure> {
    let body = json!({"text":text, "messageId":mid,"selection":{"provider":"codex","model":"gpt-6.2-sol"}});
    turns::send(
        State(s),
        Path(main),
        phone.then_some(axum::Extension(idle::FromPhone)),
        Json(serde_json::from_value(body).unwrap()),
    )
    .await
}

const QUESTION: &str = "내일 오후 회의 있어?";
type Sending = tokio::task::JoinHandle<Result<Response, Failure>>;
async fn waiting() -> (Fixture, String, String, Sending) {
    let f = Fixture::new(json!([codex()]));
    let main = f.main("codex").await;
    f.rules(json!([
        {"via":"call","when":"Classify only","hold":"release","reply":r#"{"read":true,"start":1,"end":1}"#},
        {"via":"thread","when":QUESTION,"reply":"Checking."},
        {"via":"thread","when":"Thanks","reply":"Welcome."}
    ]));
    let mid = uuid::Uuid::new_v4().to_string();
    let first = tokio::spawn(send(
        f.s.clone(),
        main.clone(),
        mid.clone(),
        false,
        QUESTION,
    ));
    until("the classifier to be waiting", || {
        f.dir.path().join("entered-release").exists()
    })
    .await;
    assert!(f.commands("message.dispatch").is_empty());
    (f, main, mid, first)
}

#[tokio::test]
async fn closing_the_window_during_classification_stores_exactly_once_even_on_retry() {
    let (f, main, mid, first) = waiting().await;
    first.abort();
    assert!(first.await.unwrap_err().is_cancelled());
    f.touch("release");
    f.idle().await;
    assert_eq!(f.commands("message.dispatch").len(), 1);
    let f = f.restart().await;
    assert!(
        send(f.s.clone(), main.clone(), mid.clone(), false, QUESTION)
            .await
            .unwrap()
            .status()
            .is_success()
    );
    let view = f.view(&main).await;
    assert_eq!(
        view["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["id"] == mid)
            .count(),
        1
    );
    assert_eq!(f.commands("message.dispatch").len(), 1);
}

#[tokio::test]
async fn closing_the_window_while_queued_preserves_both_sends_in_order() {
    let (f, main, mid, first) = waiting().await;
    let next = uuid::Uuid::new_v4().to_string();
    let mut second = Box::pin(send(f.s.clone(), main, next.clone(), false, "Thanks"));
    assert!(futures_util::poll!(&mut second).is_pending());
    drop(second);
    f.touch("release");
    first.await.unwrap().unwrap();
    f.idle().await;
    let sent = f.commands("message.dispatch");
    assert_eq!(sent.len(), 2);
    assert_eq!(sent[0]["messageId"], mid);
    assert_eq!(sent[1]["messageId"], next);
}

#[tokio::test]
async fn stop_interrupts_a_running_message_even_when_its_retry_is_queued() {
    let f = Fixture::new(json!([codex()]));
    let main = f.main("codex").await;
    f.rules(json!([{"via":"thread","when":"Thanks","hold":"done","reply":"Welcome."}]));
    let mid = f.say(&main, "Thanks", false).await;
    f.begun("Thanks").await;
    let guard = f.s.briefing.conversation.sending.lock().await;
    let mut retry = Box::pin(send(f.s.clone(), main.clone(), mid, false, "Thanks"));
    assert!(futures_util::poll!(&mut retry).is_pending());
    turns::stop(State(f.s.clone()), Path(main)).await.unwrap();
    assert_eq!(retry.await.unwrap_err().0, "send cancelled");
    assert_eq!(f.commands("run.interrupt").len(), 1);
    drop(guard);
    f.touch("done");
    f.idle().await;
}

#[tokio::test]
async fn renderer_reload_reads_the_stored_message_after_the_classifier_finishes() {
    let (f, main, mid, first) = waiting().await;
    first.abort();
    let mut view = Box::pin(f.view(&main));
    assert!(
        tokio::time::timeout(std::time::Duration::from_millis(100), &mut view)
            .await
            .is_err()
    );
    f.touch("release");
    assert!(
        view.await["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["id"] == mid)
    );
    f.idle().await;
    assert_eq!(f.commands("message.dispatch").len(), 1);
}

#[tokio::test]
async fn local_stop_succeeds_even_if_the_snapshot_fails_or_stalls() {
    for snapshot in ["fail", "release-snapshot"] {
        let (f, main, _, first) = waiting().await;
        f.set("snapshot", json!(snapshot));
        let result = tokio::time::timeout(
            Duration::from_millis(2500),
            turns::stop(State(f.s.clone()), Path(main)),
        )
        .await;
        f.touch("release-snapshot");
        f.touch("release");
        assert!(f.dir.path().join("entered-snapshot").exists());
        assert!(result.unwrap().unwrap().status().is_success());
        assert_eq!(first.await.unwrap().unwrap_err().0, "send cancelled");
        f.idle().await;
        assert!(f.commands("message.dispatch").is_empty());
        assert!(f.commands("run.interrupt").is_empty());
    }
}

#[tokio::test]
async fn stop_during_dispatch_interrupts_only_the_matching_run_after_acceptance() {
    let f = Fixture::new(json!([codex()]));
    let main = f.main("codex").await;
    f.rules(json!([{"via":"thread","when":"Thanks","hold":"done","reply":"Welcome."}]));
    f.set("holdDispatch", json!({"when":"Thanks","file":"go"}));
    let mid = uuid::Uuid::new_v4().to_string();
    let sent = tokio::spawn(send(
        f.s.clone(),
        main.clone(),
        mid.clone(),
        false,
        "Thanks",
    ));
    until("the held dispatch", || {
        f.dir.path().join("entered-go").exists()
    })
    .await;
    turns::stop(State(f.s.clone()), Path(main.clone()))
        .await
        .unwrap();
    assert!(f.commands("run.interrupt").is_empty());
    f.touch("go");
    sent.await.unwrap().unwrap();
    let snapshot = f.s.detail(&main).await.unwrap();
    let run = snapshot["runs"]
        .as_array()
        .unwrap()
        .iter()
        .find(|r| r["userMessageId"] == mid)
        .unwrap();
    assert_eq!(run["status"], "interrupted");
    let stops = f.commands("run.interrupt");
    assert_eq!(stops.len(), 1);
    assert_eq!(stops[0]["runId"], run["id"]);
    f.touch("done");
    f.idle().await;
}

async fn stop_while_sending_over_an_active_reply(mode: &str) {
    let f = Fixture::new(json!([codex()]));
    let main = f.main("codex").await;
    f.rules(json!([
        {"via":"thread","when":"First","hold":"done","reply":"First reply."},
        {"via":"thread","when":"Second","reply":"Second reply."}
    ]));
    let first = f.say(&main, "First", false).await;
    f.begun("First").await;
    let snapshot = f.s.detail(&main).await.unwrap();
    let active = crate::desktop_chat::active_run(&snapshot).unwrap();
    assert_eq!(active["userMessageId"], first);
    let mut body = json!({"text":"Second","messageId":uuid::Uuid::new_v4().to_string()});
    // Old clients omit the mode, which defaults to start_immediately.
    if mode == "steer_active" {
        body["dispatchMode"] = json!({"type":mode,"targetRunId":active["id"]});
    } else if mode == "queue_after_active" {
        body["dispatchMode"] = json!({"type":mode});
    }
    f.set("holdDispatch", json!({"when":"Second","file":"go"}));
    let sent = tokio::spawn(turns::send(
        State(f.s.clone()),
        Path(main.clone()),
        None,
        Json(serde_json::from_value(body).unwrap()),
    ));
    until("the second dispatch", || {
        f.dir.path().join("entered-go").exists()
    })
    .await;
    let second = &f.commands("message.dispatch")[1];
    assert_eq!(second["deliveryIntent"] == "auto", mode == "steer_active");
    assert_eq!(
        second["dispatchMode"]["type"],
        if mode == "steer_active" {
            "queue_after_active"
        } else {
            mode
        }
    );
    turns::stop(State(f.s.clone()), Path(main.clone()))
        .await
        .unwrap();
    let stops = f.commands("run.interrupt");
    assert_eq!(stops.len(), 1);
    assert_eq!(stops[0]["runId"], active["id"]);
    f.touch("go");
    assert!(sent.await.unwrap().unwrap().status().is_success());
    f.touch("done");
    f.idle().await;
    assert_eq!(f.commands("run.interrupt").len(), 1);
}

#[tokio::test]
async fn stop_during_steer_dispatch_interrupts_the_active_reply() {
    stop_while_sending_over_an_active_reply("steer_active").await;
}

#[tokio::test]
async fn stop_during_queue_dispatch_interrupts_the_active_reply() {
    stop_while_sending_over_an_active_reply("queue_after_active").await;
}

#[tokio::test]
async fn stop_during_default_dispatch_interrupts_the_active_reply() {
    stop_while_sending_over_an_active_reply("start_immediately").await;
}

#[tokio::test]
async fn stopping_a_retry_of_a_finished_message_leaves_the_next_run_alone() {
    let f = Fixture::new(json!([codex()]));
    let main = f.main("codex").await;
    f.rules(json!([
        {"via":"thread","when":"First","reply":"Done."},
        {"via":"thread","when":"Later","hold":"done","reply":"Welcome."}
    ]));
    let first = f.say(&main, "First", false).await;
    f.idle().await;
    f.say(&main, "Later", false).await;
    f.begun("Later").await;
    let guard = f.s.briefing.conversation.sending.lock().await;
    let mut retry = Box::pin(send(f.s.clone(), main.clone(), first, false, "First"));
    assert!(futures_util::poll!(&mut retry).is_pending());
    turns::stop(State(f.s.clone()), Path(main)).await.unwrap();
    assert_eq!(retry.await.unwrap_err().0, "send cancelled");
    assert!(f.commands("run.interrupt").is_empty());
    drop(guard);
    f.touch("done");
    f.idle().await;
}

#[tokio::test]
async fn stop_during_classification_never_dispatches_after_release() {
    let (f, main, _, first) = waiting().await;
    assert!(
        turns::stop(State(f.s.clone()), Path(main))
            .await
            .unwrap()
            .status()
            .is_success()
    );
    assert_eq!(first.await.unwrap().unwrap_err().0, "send cancelled");
    f.touch("release");
    f.idle().await;
    assert!(f.commands("message.dispatch").is_empty());
}

#[tokio::test]
async fn neither_desktop_nor_phone_overtakes_a_waiting_message() {
    for phone in [false, true] {
        let (f, main, mid, first) = waiting().await;
        let next = uuid::Uuid::new_v4().to_string();
        let mut second = Box::pin(send(f.s.clone(), main, next.clone(), phone, "Thanks"));
        assert!(
            tokio::time::timeout(std::time::Duration::from_millis(150), &mut second)
                .await
                .is_err()
        );
        assert!(f.commands("message.dispatch").is_empty());
        f.touch("release");
        assert!(first.await.unwrap().unwrap().status().is_success());
        assert!(second.await.unwrap().status().is_success());
        f.idle().await;
        let sent = f.commands("message.dispatch");
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0]["messageId"], mid);
        assert_eq!(sent[1]["messageId"], next);
    }
}

#[tokio::test]
async fn stop_during_a_resumed_calendar_read_never_sends_the_confirmation() {
    let f = Fixture::new(json!([codex()]));
    let main = f.main("codex").await;
    f.rules(json!([{"when":"Show my calendar","reply":format!("I need your calendar.\n{}", super::CONNECT_BLOCK)}]));
    f.say(&main, "Show my calendar", false).await;
    f.idle().await;
    let view = f.view(&main).await;
    let key = view["messages"].as_array().unwrap().last().unwrap()["connectKey"]
        .as_str()
        .unwrap();
    let reading = super::calendars::held_connection(&f.s, key).await;
    let resume = tokio::spawn(send(
        f.s.clone(),
        main.clone(),
        key.into(),
        false,
        "Please go on.",
    ));
    tokio::time::timeout(Duration::from_secs(3), reading.notified())
        .await
        .unwrap();
    turns::stop(State(f.s.clone()), Path(main)).await.unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(1), resume)
            .await
            .unwrap()
            .unwrap()
            .unwrap_err()
            .0,
        "send cancelled"
    );
    f.idle().await;
    assert_eq!(f.commands("message.dispatch").len(), 1);
}

#[tokio::test]
async fn stop_just_before_dispatch_wins_even_before_the_cancel_signal_is_polled() {
    let f = Fixture::new(json!([codex()]));
    let main = f.main("codex").await;
    let slot = turns::PendingSend::register(&f.s, "last", false);
    let retry = turns::PendingSend::register(&f.s, "last", false);
    turns::stop(State(f.s.clone()), Path(main)).await.unwrap();
    assert_eq!(slot.claim(&f.s, true).unwrap_err().0, "send cancelled");
    assert_eq!(retry.claim(&f.s, true).unwrap_err().0, "send cancelled");
}

#[tokio::test]
async fn stop_cancels_only_the_latest_local_send_in_the_fifo() {
    let (f, main, mid, first) = waiting().await;
    let mut second = Box::pin(send(
        f.s.clone(),
        main.clone(),
        uuid::Uuid::new_v4().to_string(),
        false,
        "Thanks",
    ));
    assert!(
        tokio::time::timeout(Duration::from_millis(100), &mut second)
            .await
            .is_err()
    );
    turns::stop(State(f.s.clone()), Path(main)).await.unwrap();
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(1), second)
            .await
            .unwrap()
            .unwrap_err()
            .0,
        "send cancelled"
    );
    f.touch("release");
    assert!(first.await.unwrap().unwrap().status().is_success());
    f.idle().await;
    let sent = f.commands("message.dispatch");
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0]["messageId"], mid);
}

#[tokio::test]
async fn mac_stop_interrupts_the_reply_while_the_phone_classifies() {
    let f = Fixture::new(json!([codex()]));
    let main = f.main("codex").await;
    f.rules(json!([
        {"via":"thread","when":"Thanks","hold":"done","reply":"Welcome."},
        {"via":"call","when":"Classify only","hold":"release","reply":r#"{"read":true,"start":1,"end":1}"#}
    ]));
    f.say(&main, "Thanks", false).await;
    f.begun("Thanks").await;
    let mid = uuid::Uuid::new_v4().to_string();
    let phone = tokio::spawn(send(f.s.clone(), main.clone(), mid.clone(), true, QUESTION));
    until("the phone classifier", || {
        f.dir.path().join("entered-release").exists()
    })
    .await;
    turns::stop(State(f.s.clone()), Path(main)).await.unwrap();
    assert_eq!(f.commands("run.interrupt").len(), 1);
    f.touch("release");
    f.touch("done");
    assert!(phone.await.unwrap().unwrap().status().is_success());
    f.idle().await;
    assert_eq!(f.commands("message.dispatch")[1]["messageId"], mid);
}

#[tokio::test]
async fn held_engine_returns_a_pending_snapshot_after_five_seconds() {
    let f = Fixture::new(json!([codex()]));
    let main = f.main("codex").await;
    f.set("holdDispatch", json!({"when":"Thanks","file":"go"}));
    let mid = uuid::Uuid::new_v4().to_string();
    let first = tokio::spawn(send(
        f.s.clone(),
        main.clone(),
        mid.clone(),
        false,
        "Thanks",
    ));
    until("the held dispatch", || {
        f.dir.path().join("entered-go").exists()
    })
    .await;
    let result = tokio::time::timeout(Duration::from_secs(6), f.view(&main)).await;
    f.touch("go");
    let view = result.unwrap();
    assert_eq!(view["sendPending"], true);
    assert!(
        !view["messages"]
            .as_array()
            .unwrap()
            .iter()
            .any(|m| m["id"] == mid)
    );
    first.await.unwrap().unwrap();
    f.idle().await;
    let saved = f.view(&main).await;
    assert!(saved["sendPending"].is_null());
    assert_eq!(
        saved["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["id"] == mid)
            .count(),
        1
    );
}
