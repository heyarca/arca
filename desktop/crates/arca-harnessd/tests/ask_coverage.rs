//! Real daemon HTTP/SSE, scripted provider. The peer deliberately answers only three asks.
use reqwest::Client;
use serde_json::{Value, json};
use std::{path::Path, process::Stdio, time::Duration};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

async fn scenario(steer: bool, cap: bool) {
    let profile = tempfile::tempdir().unwrap();
    let peer = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/ask-engine.py");
    let engine = profile.path().join("provider");
    std::os::unix::fs::symlink(peer, &engine).unwrap();
    std::fs::write(profile.path().join("ARCA_TOOLLESS"), "2").unwrap();
    if cap {
        std::fs::write(profile.path().join("cap"), "").unwrap();
    }
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_arca-harnessd"))
        .arg("--desktop-chat")
        .arg(profile.path())
        .arg(engine)
        .arg("test")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let bearer = "ab".repeat(32);
    child
        .stdin
        .take()
        .unwrap()
        .write_all(bearer.as_bytes())
        .await
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let ready = lines.next_line().await.unwrap().unwrap();
    let port = ready.strip_prefix("listening ").unwrap();
    let thread = "a".repeat(64);
    let url = format!("http://127.0.0.1:{port}/v3/chat/threads/{thread}");
    let http = Client::builder()
        .no_proxy()
        .timeout(Duration::from_secs(30))
        .build()
        .unwrap();
    let send = |body: Value| {
        http.post(format!("{url}/messages"))
            .bearer_auth(&bearer)
            .json(&body)
    };
    let mid = uuid::Uuid::new_v4().to_string();
    let first =
        send(json!({"messageId":mid,"text":"Name maple; Name cedar; Name birch; Name willow"}))
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap();
    if steer {
        send(
            json!({"messageId":uuid::Uuid::new_v4().to_string(),"text":"Also include pine",
                     "dispatchMode":{"type":"steer_active","targetRunId":format!("run-{mid}")}}),
        )
        .send()
        .await
        .unwrap()
        .error_for_status()
        .unwrap();
    }
    let events = first.text().await.unwrap();
    assert!(events.contains("event: done"), "{events}");
    let view: Value = http
        .get(&url)
        .bearer_auth(&bearer)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let receipt = &view["messages"][0]["asks"];
    assert_eq!(receipt.as_array().unwrap().len(), if steer { 5 } else { 4 });
    for (i, ask) in receipt.as_array().unwrap().iter().enumerate() {
        assert_eq!(
            ask["status"],
            if cap && i == 3 { "needsYou" } else { "done" },
            "{view}"
        );
    }
    let log = std::fs::read_to_string(profile.path().join("nudges")).unwrap();
    let nudges: Vec<Value> = log
        .lines()
        .map(|s| serde_json::from_str(s).unwrap())
        .collect();
    assert_eq!(nudges.len(), if cap { 2 } else { 1 });
    assert!(nudges[0]["text"].as_str().unwrap().contains("Name willow"));
    assert!(!nudges[0]["text"].as_str().unwrap().contains("Name maple"));
    assert_eq!(
        view["messages"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|m| m["role"] == "user")
            .count(),
        if steer { 2 } else { 1 }
    );
    child.kill().await.unwrap();
}

#[tokio::test]
async fn four_asks_three_answers_dispatches_only_the_missing_item() {
    scenario(false, false).await
}
#[tokio::test]
async fn active_steer_joins_the_original_checklist() {
    scenario(true, false).await
}
#[tokio::test]
async fn stops_after_two_continuations_and_keeps_unanswered_ask_visible() {
    scenario(false, true).await
}
