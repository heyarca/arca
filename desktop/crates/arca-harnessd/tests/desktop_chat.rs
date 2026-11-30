// Exercise the packaged daemon entry point with no engine reachable. Existing
// thread metadata and the empty profile must both work before the first task.
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

#[tokio::test]
async fn authenticated_history_does_not_launch_an_engine() {
    let profile = tempfile::tempdir().unwrap();
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_arca-harnessd"))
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
    child.kill().await.unwrap();
}
