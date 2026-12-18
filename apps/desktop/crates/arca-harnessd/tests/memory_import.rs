// "Bring in my memory" against the real daemon binary with a throwaway HOME of synthetic files: the
// routes authenticate, scan counts what is there, an import indexes it with credentials blanked and
// private files untouched, a second import changes nothing, and Memory search finds the documents.
use serde_json::{Value, json};
use std::process::Stdio;
use std::time::Duration;
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};

fn put(root: &std::path::Path, rel: &str, body: &str) {
    let p = root.join(rel);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, body).unwrap();
}

#[tokio::test]
async fn the_import_routes_scan_index_dedupe_and_search_a_synthetic_home() {
    let dir = tempfile::tempdir().unwrap();
    let (home, state) = (dir.path().join("home"), dir.path().join("state"));
    std::fs::create_dir_all(&home).unwrap();
    std::fs::create_dir_all(&state).unwrap();
    let note =
        "Pilot launch notes. Hana Kim leads the Pilot project and we decided to launch on Monday.";
    put(
        &home,
        "Vault/People/Hana Kim.md",
        &format!("{note}\npassword: hunter2hunter2"),
    );
    put(
        &home,
        "Vault/.env",
        "SECRET_KEY=must-never-be-imported-1234567890",
    );
    put(
        &home,
        "Vault/Passwords.md",
        &format!("{note} bank password must not be read"),
    );
    put(
        &home,
        ".arca/connections.json",
        &json!({"obsidianPath": home.join("Vault")}).to_string(),
    );
    put(
        &home,
        ".claude/CLAUDE.md",
        "Always answer in Korean and keep decisions first for the Pilot work.",
    );
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_arca-harnessd"))
        .env("HOME", &home)
        .arg("--desktop-chat")
        .arg(&state)
        .arg(dir.path().join("no-engine"))
        .arg("local")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .unwrap();
    let bearer = "cd".repeat(32);
    let mut input = child.stdin.take().unwrap();
    input.write_all(bearer.as_bytes()).await.unwrap();
    drop(input);
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let ready = tokio::time::timeout(Duration::from_secs(10), lines.next_line())
        .await
        .expect("the daemon never answered")
        .unwrap()
        .expect("the daemon exited at start");
    let port: u16 = ready.strip_prefix("listening ").unwrap().parse().unwrap();
    let base = format!("http://127.0.0.1:{port}");
    let http = reqwest::Client::builder().no_proxy().build().unwrap();
    let get = |path: String| {
        let (http, bearer, base) = (http.clone(), bearer.clone(), base.clone());
        async move {
            http.get(format!("{base}{path}"))
                .bearer_auth(bearer)
                .send()
                .await
                .unwrap()
        }
    };
    let post = |path: &'static str, body: Value| {
        let (http, bearer, base) = (http.clone(), bearer.clone(), base.clone());
        async move {
            http.post(format!("{base}{path}"))
                .bearer_auth(bearer)
                .json(&body)
                .send()
                .await
                .unwrap()
        }
    };

    assert_eq!(
        http.get(format!("{base}/v3/memory/import"))
            .send()
            .await
            .unwrap()
            .status(),
        401
    );
    assert_eq!(
        get("/v3/memory/import/scan?source=%2E%2E%2Fetc".into())
            .await
            .status(),
        400
    );
    assert_eq!(
        post("/v3/memory/import", json!({"sources": []}))
            .await
            .status(),
        400
    );
    assert_eq!(
        post("/v3/memory/import", json!({"sources": ["../x"]}))
            .await
            .status(),
        400
    );

    let obsidian: Value = get("/v3/memory/import/scan?source=obsidian".into())
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(
        (obsidian["state"].as_str(), obsidian["count"].as_u64()),
        (Some("ready"), Some(1)),
        "{obsidian}"
    );
    let agents: Value = get("/v3/memory/import/scan?source=agents".into())
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(agents["count"], 1, "{agents}");
    let drive: Value = get("/v3/memory/import/scan?source=drive".into())
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(drive["state"], "empty");
    let slack: Value = get("/v3/memory/import/scan?source=slack".into())
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(
        slack["state"], "unavailable",
        "no Composio key on this home, so no dead Connect button"
    );
    assert_eq!(
        post("/v3/memory/import/slack/connect", json!({}))
            .await
            .status(),
        404
    );

    let finished = || async {
        for _ in 0..100 {
            let s: Value = get("/v3/memory/import".into()).await.json().await.unwrap();
            if matches!(s["state"].as_str(), Some("done" | "paused" | "canceled")) {
                return s;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        panic!("the import never finished");
    };
    post(
        "/v3/memory/import",
        json!({"sources": ["obsidian", "agents"]}),
    )
    .await
    .error_for_status()
    .unwrap();
    let first = finished().await;
    assert_eq!(
        (first["indexed"].as_u64(), first["unreadable"].as_u64()),
        (Some(2), Some(0)),
        "{first}"
    );
    // No engine here, so reading for people pauses with "ai" and the documents are already searchable.
    assert_eq!(first["error"], "ai", "{first}");
    let found: Value = get("/v3/memory/documents?q=Pilot%20launch".into())
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(found["documents"][0]["title"], "Hana Kim", "{found}");
    assert!(
        found["documents"][0]["snippet"]
            .as_str()
            .unwrap()
            .contains("password: [redacted]")
    );
    for private in ["hunter2", "must-never", "Passwords"] {
        let none: Value = get(format!("/v3/memory/documents?q={private}"))
            .await
            .json()
            .await
            .unwrap();
        assert_eq!(none["documents"], json!([]), "{private}");
    }
    post("/v3/memory/import", json!({}))
        .await
        .error_for_status()
        .unwrap();
    let again = finished().await;
    assert_eq!(
        (again["indexed"].as_u64(), again["skipped"].as_u64()),
        (Some(0), Some(2)),
        "{again}"
    );
    child.kill().await.unwrap();
}
