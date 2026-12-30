use super::*;
use crate::desktop_chat::idle::FromPhone;
use axum::http::{Method, StatusCode};
use std::os::unix::fs::symlink;

const KEY: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
const SUMMARY: &str = "The mock team reviewed a draft.";
const TITLE: &str = "Recorded review";
const ROUGH_DRAFT: &str = "# Rough notes\nDiscuss the draft.";
const CREATED: i64 = 1_701_000_001_234;

fn payload() -> Value {
    json!({
        "sourceKey":KEY,"title":TITLE,"createdAt":CREATED,"durationMs":1500,
        "summary":SUMMARY,"topics":[{"title":"Fixture topic","body":"One unique keyword"}],
        "decisions":["Ask for a review."],"roughDraft":ROUGH_DRAFT,
        "segments":[{"startMs":100,"endMs":600,"channel":null,"text":"Unique transcript."}],
    })
}

struct TestProfile {
    _home: tempfile::TempDir,
    app: MeetingsApp,
}

impl TestProfile {
    fn new() -> Self {
        let home = tempfile::tempdir().unwrap();
        let root = home.path().canonicalize().unwrap();
        let app =
            super::super::tests::service_with(&root, share::Share::new(Arc::new(share::Offline)));
        Self { _home: home, app }
    }

    async fn serve(&self, phone: bool) -> Server {
        let mut router = super::super::router(self.app.chat.clone()).unwrap().merge(
            super::super::super::meeting_media::router(&self.app.chat.state),
        );
        if phone {
            router = router.layer(Extension(FromPhone));
        }
        let token = "7".repeat(64);
        let secret = CallerSecret::new(token.clone());
        let uid = UserId(self.app.chat.owner.clone());
        let router = crate::tcp::authenticated_router(
            router,
            Arc::new(CallerAuthenticator::new(uid.clone(), secret.clone())),
            ServiceIdentity {
                issuer: "https://fixture.invalid".into(),
                user_id: uid,
            },
            secret,
        );
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/v3/meetings", listener.local_addr().unwrap());
        let task = tokio::spawn(async move { axum::serve(listener, router).await.unwrap() });
        Server {
            base,
            client: reqwest::Client::new(),
            token,
            task,
        }
    }
}

struct Server {
    base: String,
    client: reqwest::Client,
    token: String,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Server {
    fn request(&self, method: Method, path: &str) -> reqwest::RequestBuilder {
        self.client
            .request(method, format!("{}{path}", self.base))
            .bearer_auth(&self.token)
    }

    async fn get(&self, path: &str) -> Value {
        self.request(Method::GET, path)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap()
    }

    async fn post(&self, path: &str, payload: Value) -> Value {
        self.request(Method::POST, path)
            .json(&payload)
            .send()
            .await
            .unwrap()
            .error_for_status()
            .unwrap()
            .json()
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn swift_copy_plays_edits_searches_and_stays_local_after_restart_and_delete() {
    let profile = TestProfile::new();
    let s = &profile.app;
    let stage = Uuid::new_v4();
    let staging = s
        .chat
        .state
        .join("legacy-meeting-stage")
        .join(stage.to_string());
    fs::create_dir_all(&staging).unwrap();
    let wav = arca_audio::transcribe::encode_wav(&vec![100; 24_000]).unwrap();
    let staged_wav = staging.join("import.wav");
    fs::write(&staged_wav, &wav).unwrap();
    write(
        &s.dir.join("preferences.json"),
        &Preferences {
            audio_retention_days: 1,
            ..Default::default()
        },
    )
    .unwrap();
    let server = profile.serve(false).await;
    let mut original = payload();
    original["audioStage"] = json!(stage);
    let (left, right) = tokio::join!(
        server.post("/import-swift", original.clone()),
        server.post("/import-swift", original.clone())
    );
    let id = Uuid::parse_str(left["id"].as_str().unwrap()).unwrap();
    assert_eq!(right["id"], json!(id));
    assert_ne!(left["alreadyImported"], right["alreadyImported"]);
    assert_eq!(left.as_object().unwrap().len(), 2);
    assert_eq!(right.as_object().unwrap().len(), 2);
    assert_eq!(fs::read(&staged_wav).unwrap(), wav);
    fs::remove_file(staged_wav).unwrap();

    let row_path = format!("/{id}");
    let detail = server.get(&row_path).await;
    let row = &detail["meeting"];
    assert_eq!(row["phase"], "complete");
    assert_eq!(row["createdAt"], CREATED);
    assert_eq!(row["durationMs"], 1500);
    assert!(row.get("origin").is_none());
    assert_eq!(detail["localOnly"], true);
    assert_eq!(detail["canCorrectNotes"], true);
    assert_eq!(detail["drawing"], false);
    assert_eq!(row["thread"], Value::Null);
    assert_eq!(row["model"], Value::Null);
    assert_eq!(row["segments"], original["segments"]);
    let text = server.get(&format!("{row_path}/recording-text")).await;
    assert_eq!(
        text["notes"],
        json!({"title":TITLE,"tldr":SUMMARY,"topics":original["topics"],"decisions":original["decisions"],"promises":[]})
    );
    for search in ["/library?q=unique", "/library?q=review"] {
        let found = server.get(search).await;
        assert_eq!(found.as_array().unwrap().len(), 1);
        assert_eq!(found[0]["id"], json!(id));
    }
    let audio = server.get(&format!("{row_path}/audio")).await;
    assert_eq!(audio["durationSeconds"], 1.5);
    let response = server
        .request(Method::GET, &format!("{row_path}/audio.wav"))
        .header("Range", "bytes=44-47")
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::PARTIAL_CONTENT);
    assert_eq!(response.bytes().await.unwrap().as_ref(), &wav[44..48]);

    let draft_path = format!("{row_path}/draft");
    let draft = server.get(&draft_path).await;
    assert_eq!(draft["text"], ROUGH_DRAFT);
    assert_eq!(draft["includeInNotes"], false);
    let edited_draft = server
        .post(&draft_path, json!({"text":"An owner-edited draft."}))
        .await;
    assert_eq!(edited_draft["text"], "An owner-edited draft.");
    let applied = server.post(&format!("{row_path}/notes/apply"), json!({
        "revision":detail["actionRevision"],
        "edits":{"summary":[{"op":"replace","pos":arca_hashline::tag(1, SUMMARY),"lines":["Owner edited the summary."]}]},
    })).await;
    assert_eq!(applied["changed"], true);

    drop(server);
    let server = profile.serve(false).await;
    assert_eq!(server.get(&draft_path).await["text"], edited_draft["text"]);
    assert_eq!(
        server.get(&row_path).await["meeting"]["notes"]["tldr"],
        "Owner edited the summary."
    );
    assert_eq!(
        server.post("/import-swift", original.clone()).await,
        json!({"id":id, "alreadyImported":true})
    );
    assert_eq!(server.get(&draft_path).await["text"], edited_draft["text"]);
    assert_eq!(server.get("/storage").await["eligibleMeetings"], 0);
    assert_eq!(fs::read(s.folder(id).join("import.wav")).unwrap(), wav);
    assert_eq!(
        server
            .post("/sync", json!({"op":"list","shareAuthorityV1":true}))
            .await["rows"],
        json!([])
    );
    for op in ["get", "put"] {
        assert_eq!(
            server
                .post("/sync", json!({"op":op,"uid":id,"shareAuthorityV1":true}))
                .await["conflict"],
            true
        );
    }
    let share = server.get(&format!("{row_path}/share")).await;
    assert_eq!(share["autoSend"], false);
    assert_eq!(share["canConnect"], false);
    assert!(!server.request(Method::POST, &format!("{row_path}/share")).json(&json!({"subject":"Test","summary":"Do not send","recipients":["someone@example.invalid"],"send":true})).send().await.unwrap().status().is_success());
    assert_eq!(server.get(&format!("{row_path}/exclude")).await, true);
    let conn = rusqlite::Connection::open_with_flags(
        s.chat.state.join("brain.sqlite3"),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY,
    )
    .unwrap();
    let events: u32 = conn
        .query_row("SELECT COUNT(*) FROM events", [], |row| row.get(0))
        .unwrap();
    assert_eq!(events, 0);
    assert!(!s.folder(id).join("share.json").exists());
    assert!(
        !s.folder(id).join("diagram.json").exists()
            || !server.get(&row_path).await["drawing"].as_bool().unwrap()
    );

    server
        .post(&format!("{row_path}/delete"), json!(null))
        .await;
    drop(server);
    let server = profile.serve(false).await;
    assert_eq!(
        server.post("/import-swift", original).await,
        json!({"id":id, "alreadyImported":true})
    );
    assert_eq!(server.get("/library").await, json!([]));
    assert!(!s.folder(id).exists());
    assert!(recording_tools::is_deleted(s, id).unwrap());
}

#[tokio::test]
async fn swift_speaker_groups_and_turn_labels_survive_reopen_and_can_be_renamed() {
    let profile = TestProfile::new();
    let server = profile.serve(false).await;
    let mut input = payload();
    let turn = |start, text, key, name| {
        json!({"startMs":start,"endMs":start+200,"channel":"mixed","text":text,
               "speaker":{"key":key,"name":name}})
    };
    input["segments"] = json!([
        turn(100, "Same words", "key:voice-1", "Rae"),
        turn(100, "Same words", "key:voice-2", "Rae"),
        turn(400, "Same voice again", "key:voice-1", "Earlier label"),
        json!({"startMs":800,"endMs":1000,"channel":"mixed","text":"Unattributed"}),
    ]);
    let result = server.post("/import-swift", input.clone()).await;
    let id = Uuid::parse_str(result["id"].as_str().unwrap()).unwrap();
    let path = format!("/{id}");
    let first = server.get(&path).await;
    let view = &first["speakers"];
    let turns = &view["turns"];
    assert_eq!(turns[0]["name"], "Rae");
    assert_eq!(turns[1]["name"], "Rae");
    assert_eq!(turns[2]["name"], "Earlier label");
    assert_eq!(turns[3]["id"], "source:mixed");
    assert_eq!(turns[0]["id"], turns[2]["id"]);
    assert_ne!(turns[0]["id"], turns[1]["id"]);
    assert_eq!(first["localOnly"], true);
    assert!(profile.app.folder(id).join(speakers::FILE_NAME).is_file());
    assert_eq!(
        first["meeting"]["segments"],
        server.get(&format!("{path}/recording-text")).await["segments"]
    );
    assert_eq!(first["meeting"]["segments"][2]["speaker"], "Earlier label");
    assert!(first["meeting"]["segments"][3].get("speaker").is_none());

    drop(server);
    let server = profile.serve(false).await;
    assert_eq!(server.get(&path).await["speakers"], *view);
    let renamed = server
        .post(
            &format!("{path}/speakers/rename"),
            json!({"revision":view["revision"],"speakerId":turns[0]["id"],"name":"Renamed"}),
        )
        .await;
    assert_eq!(renamed["turns"][0]["name"], "Renamed");
    assert_eq!(renamed["turns"][1], turns[1]);
    assert_eq!(renamed["turns"][2]["name"], "Renamed");
    assert_eq!(
        server.post("/import-swift", input).await,
        json!({"id":id,"alreadyImported":true})
    );
    assert_eq!(server.get(&path).await["speakers"], renamed);
    assert_eq!(
        server
            .post("/sync", json!({"op":"list","shareAuthorityV1":true}))
            .await["rows"],
        json!([])
    );
}

#[tokio::test]
async fn swift_import_requires_local_authentication_and_bounded_typed_input() {
    let profile = TestProfile::new();
    let server = profile.serve(false).await;
    let reply = server
        .client
        .post(format!("{}/import-swift", server.base))
        .json(&payload())
        .send()
        .await
        .unwrap();
    assert_eq!(reply.status(), StatusCode::UNAUTHORIZED);
    let phone = profile.serve(true).await;
    let reply = phone
        .request(Method::POST, "/import-swift")
        .json(&payload())
        .send()
        .await
        .unwrap();
    assert_eq!(reply.status(), StatusCode::SERVICE_UNAVAILABLE);
    let mut bad_key = payload();
    bad_key["sourceKey"] = json!(KEY.to_uppercase());
    let mut path = payload();
    path["audioPath"] = json!("/not/part/of/the/contract");
    let mut speaker_with_email = payload();
    speaker_with_email["segments"][0]["speaker"] =
        json!({"key":"key:voice-1","name":"Rae","email":"rae@example.test"});
    let mut large_draft = payload();
    large_draft["roughDraft"] = json!("x".repeat(draft::MAX_BYTES + 1));
    let mut large_json = payload();
    large_json["summary"] = json!("x".repeat(JSON_LIMIT));
    for (data, code) in [
        (bad_key, 503),
        (path, 422),
        (speaker_with_email, 422),
        (large_draft, 503),
        (large_json, 413),
    ] {
        let reply = server
            .request(Method::POST, "/import-swift")
            .json(&data)
            .send()
            .await
            .unwrap();
        assert_eq!(reply.status(), code);
    }
    assert_eq!(server.get("/library").await, json!([]));
    let mut notes_only = payload();
    notes_only["segments"] = json!([]);
    let result = server.post("/import-swift", notes_only).await;
    let path = format!("/{}", result["id"].as_str().unwrap());
    assert_eq!(server.get(&path).await["canCorrectNotes"], true);
    assert_eq!(server.get(&format!("{path}/audio")).await, Value::Null);
}

#[test]
fn swift_stage_refuses_links_other_scopes_invalid_wav_and_oversized_files() {
    let profile = TestProfile::new();
    let s = &profile.app;
    let outside = TestProfile::new();
    let stage = Uuid::new_v4();
    let mut body = payload();
    body["audioStage"] = json!(stage);
    let copy = || save(s, serde_json::from_value(body.clone()).unwrap());
    let external_root = outside.app.chat.state.join("legacy-meeting-stage");
    let external_stage = external_root.join(stage.to_string());
    fs::create_dir_all(&external_stage).unwrap();
    let external = external_stage.join("import.wav");
    let wav = arca_audio::transcribe::encode_wav(&[17; 32]).unwrap();
    fs::write(&external, &wav).unwrap();
    assert!(copy().is_err());
    let stage_root = s.chat.state.join("legacy-meeting-stage");
    symlink(&external_root, &stage_root).unwrap();
    assert!(copy().is_err());
    fs::remove_file(&stage_root).unwrap();
    fs::create_dir(&stage_root).unwrap();
    let local_stage = stage_root.join(stage.to_string());
    symlink(&external_stage, &local_stage).unwrap();
    assert!(copy().is_err());
    fs::remove_file(&local_stage).unwrap();
    fs::create_dir(&local_stage).unwrap();
    let local = local_stage.join("import.wav");
    symlink(&external, &local).unwrap();
    assert!(copy().is_err());
    fs::remove_file(&local).unwrap();
    fs::hard_link(&external, &local).unwrap();
    assert!(copy().is_err());
    fs::remove_file(&local).unwrap();
    fs::write(&local, b"not a WAV").unwrap();
    assert!(copy().is_err());
    fs::OpenOptions::new()
        .write(true)
        .open(&local)
        .unwrap()
        .set_len(AUDIO_LIMIT + 1)
        .unwrap();
    assert!(copy().is_err());
    assert_eq!(fs::read(&external).unwrap(), wav);
    assert!(fs::read_dir(&s.dir).unwrap().next().is_none());
}

#[tokio::test]
async fn connections_require_local_secret_and_reject_phone_relay() {
    let profile = TestProfile::new();
    let local = profile.serve(false).await;
    let phone = profile.serve(true).await;
    for route in ["connect", "check", "disconnect"] {
        for (server, authorized, expected) in [
            (&local, false, StatusCode::UNAUTHORIZED),
            (&phone, true, StatusCode::SERVICE_UNAVAILABLE),
        ] {
            let url = format!(
                "{}/connections/{route}",
                server.base.trim_end_matches("/meetings")
            );
            let mut req = server
                .client
                .post(url)
                .json(&json!({"toolkit":"GOOGLECALENDAR","attempt":"fake"}));
            if authorized {
                req = req.bearer_auth(&server.token);
            }
            assert_eq!(req.send().await.unwrap().status(), expected, "{route}");
        }
    }
}
