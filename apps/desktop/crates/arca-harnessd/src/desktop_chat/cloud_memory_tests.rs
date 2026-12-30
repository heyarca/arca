use super::*;
use crate::desktop_chat::briefing::{
    Briefing,
    tests_support::{chat, memory_in, promise},
};
use std::sync::{
    Mutex as Lock,
    atomic::{AtomicBool, Ordering},
};

fn client(
    path: &Path,
    account: &str,
    base: &str,
    token: impl Fn() -> Option<String> + Send + Sync + 'static,
) -> Client {
    Arc::new(Cloud {
        profile: path.into(),
        account: account.into(),
        base: base.into(),
        briefing: Briefing::for_tests(path, memory_in(path), account),
        token: Box::new(token),
        http: reqwest::Client::new(),
        writer: Mutex::new(()),
        wake: Default::default(),
    })
}
async fn start(c: &Client) {
    let _ = enable(State(c.clone()), Json(Enable { takeover: false }))
        .await
        .unwrap();
    c.tick().await.unwrap();
}
fn current(c: &Client, id: &str) -> arca_brain::Promise {
    c.briefing
        .memory
        .store
        .list_promises(None)
        .unwrap()
        .into_iter()
        .find(|p| p.id == id)
        .unwrap()
}

#[cfg(feature = "memory-e2e")]
#[tokio::test]
async fn mac_and_phone_round_trip_with_the_memory_routes_and_postgres() {
    use std::{
        io::{BufRead, BufReader, Write},
        process::{Command, Stdio},
    };
    let mut child = Command::new("node")
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../web"))
        .args([
            "--experimental-test-module-mocks",
            "--experimental-strip-types",
            "--import",
            "./scripts/test-alias.mjs",
            "scripts/memory-mac.mjs",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let hello: Value = serde_json::from_str(&lines.next().unwrap().unwrap()).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let token = hello["token"].as_str().unwrap().to_owned();
    let c = client(
        dir.path(),
        hello["owner"].as_str().unwrap(),
        hello["base"].as_str().unwrap(),
        move || Some(token.clone()),
    );
    let p = promise(
        &c.briefing.memory,
        None,
        "Bring a blue folder",
        None,
        chat("Trip"),
    );
    start(&c).await;
    let stdin = child.stdin.as_mut().unwrap();
    writeln!(stdin, "answer").unwrap();
    assert_eq!(lines.next().unwrap().unwrap(), "answered");
    c.tick().await.unwrap();
    assert_eq!(current(&c, &p.id).status, arca_brain::PromiseStatus::Done);
    c.tick().await.unwrap();
    writeln!(stdin, "check").unwrap();
    assert_eq!(lines.next().unwrap().unwrap(), "checked");
    assert!(child.wait().unwrap().success());
}

#[derive(Default)]
struct Fake {
    rows: Records,
    bodies: Vec<Value>,
    answers: Vec<Value>,
    fail: Option<(u16, &'static str)>,
    lose_batch: Option<usize>,
    sign_out: bool,
    signed_out: Arc<AtomicBool>,
    reads: usize,
    batches: Vec<usize>,
    down: bool,
}
type Server = Arc<Lock<Fake>>;
async fn handle(State(server): State<Server>, req: axum::extract::Request) -> Response {
    assert_eq!(req.headers()["x-arca-device"], "fixture");
    assert_eq!(req.headers()["x-arca-expected-owner"], "owner");
    let (parts, body) = req.into_parts();
    let bytes = axum::body::to_bytes(body, MIB).await.unwrap();
    let mut f = server.lock().unwrap();
    let v: Value = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    f.bodies.push(v.clone());
    if f.down {
        return StatusCode::SERVICE_UNAVAILABLE.into_response();
    }
    if let Some((code, error)) = f.fail.take() {
        return (
            StatusCode::from_u16(code).unwrap(),
            Json(json!({"error":error})),
        )
            .into_response();
    }
    let data = match parts.uri.path() {
        "/records" => {
            f.reads += 1;
            let after = if parts.uri.query().unwrap().contains("after=0&") {
                0
            } else {
                200
            };
            let records: Vec<_> = f.rows.values().skip(after).take(200).collect();
            json!({"records":records,"more":f.rows.len()>after+200,"change":after+records.len()})
        }
        "/sync" => {
            let rows = v["records"].as_array().unwrap();
            assert!(rows.len() <= 200);
            f.batches.push(rows.len());
            for row in rows {
                let key = format!(
                    "{}:{}",
                    row["kind"].as_str().unwrap(),
                    row["id"].as_str().unwrap()
                );
                if let Some(prev) = f.rows.get(&key) {
                    assert!(row["revision"].as_i64() > prev["revision"].as_i64());
                }
                f.rows.insert(key, row.clone());
            }
            if f.lose_batch == Some(f.batches.len()) {
                return (StatusCode::OK, "{").into_response();
            }
            if f.sign_out {
                f.signed_out.store(true, Ordering::SeqCst);
            }
            f.answers
                .retain(|a| !v["acked"].as_array().unwrap().contains(&a["id"]));
            json!({"stored":rows.len(),"stale":0,"answers":f.answers})
        }
        _ => json!({"on":true,"writer":"this","epoch":"fake-epoch"}),
    };
    Json(data).into_response()
}
fn restart(path: &Path, base: &str, server: &Server) -> Client {
    let out = server.lock().unwrap().signed_out.clone();
    client(path, "owner", base, move || {
        (!out.load(Ordering::SeqCst)).then(|| "fixture".into())
    })
}
fn bind_email(memory: &brain::Memory, promise: &arca_brain::Promise, email: &str) {
    memory
        .store
        .add_alias(
            &brain::commit("email", email),
            &promise.promisor_id,
            arca_brain::NewAlias {
                kind: AliasKind::Email,
                namespace: "local".into(),
                lookup_key: email.into(),
                verified: false,
                valid_from: 0,
                valid_to: None,
            },
            &promise.source_event_id,
        )
        .unwrap();
}

async fn fixture() -> (tempfile::TempDir, Client, Server) {
    let dir = tempfile::tempdir().unwrap();
    let f = Server::default();
    let app = Router::new().fallback(handle).with_state(f.clone());
    let socket = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", socket.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(socket, app).await.unwrap() });
    let c = restart(dir.path(), &base, &f);
    (dir, c, f)
}

#[tokio::test]
async fn only_accepted_edits_rename_merge_and_delete_survive_a_lost_reply_or_checkpoint() {
    let (dir, c, f) = fixture().await;
    let m = &c.briefing.memory;
    let p = promise(m, Some("Ari"), "Write draft", None, chat("Draft"));
    let surviving = promise(m, None, "Book room", None, chat("Trip"));
    let key = format!("promise:{}", p.id);
    let person = format!("person:{}", p.promisor_id);
    assert!(!c.enabled());
    c.tick().await.unwrap();
    assert!(f.lock().unwrap().bodies.is_empty());
    start(&c).await;
    assert_eq!(
        f.lock().unwrap().rows[&key]["body"]["action"],
        "Write draft"
    );
    let old = c.load().hashes;
    m.store
        .correct_promise_action(&brain::commit("edit", "draft"), &p.id, "Send draft")
        .unwrap();
    f.lock().unwrap().lose_batch = Some(2);
    assert_eq!(c.tick().await, Err(Issue::Offline));
    assert_eq!(c.load().hashes, old);
    assert_eq!(f.lock().unwrap().rows[&key]["body"]["action"], "Send draft");
    c.tick().await.unwrap();
    assert_eq!(&f.lock().unwrap().batches[1..], &[1, 0]);
    rusqlite::Connection::open(dir.path().join("brain.sqlite3"))
        .unwrap()
        .execute(
            "UPDATE entities SET display_name='Ari Lee' WHERE id=?",
            [&p.promisor_id],
        )
        .unwrap();
    std::fs::remove_file(c.file()).unwrap();
    c.tick().await.unwrap();
    // The standalone contact was created independently of the promise's source.
    let contact = f.lock().unwrap().rows[&person].clone();
    assert_eq!(contact["body"], json!({"name":"Ari Lee","aliases":[]}));
    assert_ne!(contact["deleted"], true);
    let duplicate = m
        .store
        .create_entity(
            &brain::commit("contact", "duplicate"),
            EntityKind::Person,
            "Somebody Else",
        )
        .unwrap()
        .value
        .id;
    m.store
        .revoke_event(&brain::commit("revoke", "draft"), &p.source_event_id)
        .unwrap();
    m.store
        .merge_entities(
            &brain::commit("merge", "recipient"),
            &p.beneficiary_id,
            &duplicate,
            &surviving.source_event_id,
        )
        .unwrap();
    let assert_cloud_rows = || {
        let f = f.lock().unwrap();
        assert_eq!(f.rows[&person], contact);
        assert_eq!(
            f.rows[&format!("person:{}", p.beneficiary_id)]["deleted"],
            true
        );
        assert_eq!(f.rows[&key]["deleted"], true);
        assert_eq!(
            f.rows[&format!("promise:{}", surviving.id)]["body"]["beneficiary"],
            duplicate
        );
    };
    {
        let mut f = f.lock().unwrap();
        f.lose_batch = Some(f.batches.len() + 1);
    }
    assert_eq!(c.tick().await, Err(Issue::Offline));
    assert_cloud_rows();
    c.tick().await.unwrap();
    assert_cloud_rows();
    std::fs::write(c.file(), "{").unwrap();
    c.tick().await.unwrap();
    assert_cloud_rows();
    assert_eq!(f.lock().unwrap().reads, 5);
}

#[tokio::test]
async fn restart_between_batches_and_another_account_starts_off() {
    let (dir, c, f) = fixture().await;
    for i in 0..205 {
        let name = format!("Contact {i}");
        c.briefing
            .memory
            .store
            .create_entity(&brain::commit("contact", &name), EntityKind::Person, &name)
            .unwrap();
    }
    f.lock().unwrap().lose_batch = Some(2);
    let _ = enable(State(c.clone()), Json(Enable { takeover: false }))
        .await
        .unwrap();
    assert_eq!(c.tick().await, Err(Issue::Offline));
    assert_eq!(c.load().hashes.len(), 200);
    let base = c.base.clone();
    drop(c);
    let other = client(dir.path(), "other", &base, || Some("fixture".into()));
    other.tick().await.unwrap();
    assert!(!other.enabled());
    assert!(other.load().hashes.is_empty());
    drop(other);
    let c = restart(dir.path(), &base, &f);
    c.tick().await.unwrap();
    assert!(c.load().hashes.len() >= 205);
    assert_eq!(f.lock().unwrap().batches[2], 0);
}

#[tokio::test]
async fn conflicts_stop_offline_retries_and_sign_out_drops_the_reply() {
    let (_dir, c, f) = fixture().await;
    let p = promise(&c.briefing.memory, None, "Buy milk", None, chat("Home"));
    start(&c).await;
    for (code, error, issue) in [
        (409, "otherMac", Issue::OtherMac),
        (409, "epoch", Issue::Off),
        (409, "off", Issue::Off),
        (413, "full", Issue::Full),
    ] {
        f.lock().unwrap().fail = Some((code, error));
        assert_eq!(c.tick().await, Err(issue));
        assert!(!c.enabled());
        assert_eq!(status(State(c.clone())).await.0["reason"], json!(issue));
        start(&c).await;
    }
    let mut r = Rhythm::default();
    assert!(r.due(0));
    r.finish(0, Ok(()));
    assert!(!r.due(599) && r.due(600));
    r.change(1);
    assert!(!r.due(30) && r.due(31));
    r.change(295);
    assert!(!r.due(300) && r.due(301));
    for delay in [60, 120, 240, 480, 960, 1920, 3600, 3600] {
        f.lock().unwrap().fail = Some((503, "unavailable"));
        let result = c.tick().await;
        assert_eq!(result, Err(Issue::Offline));
        r.finish(0, result);
        r.change(1);
        assert!(!r.due(delay - 1) && r.due(delay));
        assert!(c.enabled());
    }
    f.lock()
        .unwrap()
        .answers
        .push(json!({"id":"first","promiseId":p.id,"action":"done"}));
    f.lock().unwrap().sign_out = true;
    assert_eq!(c.tick().await, Err(Issue::SignedOut));
    let count = f.lock().unwrap().bodies.len();
    assert_eq!(c.tick().await, Err(Issue::SignedOut));
    assert_eq!(f.lock().unwrap().bodies.len(), count);
    assert_eq!(current(&c, &p.id).status, arca_brain::PromiseStatus::Open);
    f.lock().unwrap().sign_out = false;
    f.lock().unwrap().signed_out.store(false, Ordering::SeqCst);
    c.tick().await.unwrap();
    assert_eq!(current(&c, &p.id).status, arca_brain::PromiseStatus::Done);
    let _ = disable(State(c.clone()), Json(Delete { everything: false }))
        .await
        .unwrap();
    assert!(!c.enabled());
    assert_eq!(f.lock().unwrap().bodies.last().unwrap()["confirm"], "copy");
    assert_eq!(current(&c, &p.id).status, arca_brain::PromiseStatus::Done);
}

#[tokio::test]
async fn a_replayed_answer_after_another_snooze_and_a_refusal_are_acknowledged() {
    let (_dir, c, f) = fixture().await;
    let p = promise(
        &c.briefing.memory,
        None,
        "Order lunch",
        None,
        chat("Kitchen"),
    );
    start(&c).await;
    let now = brain::now_ms();
    let answer =
        |id: &str, until: i64| json!({"id":id,"action":"snooze","until":until,"promiseId":p.id});
    for a in [
        answer("a", now + 60000),
        answer("b", now + 90000),
        answer("a", now + 60000),
        json!({"id":"c","promiseId":"missing","action":"drop"}),
    ] {
        f.lock().unwrap().answers.push(a);
        c.tick().await.unwrap();
        c.tick().await.unwrap();
        assert!(f.lock().unwrap().answers.is_empty());
    }
    assert_eq!(current(&c, &p.id).snooze_until, Some(now + 90000));
    assert!(c.load().acked.is_empty());
}

#[tokio::test]
async fn the_copy_names_the_owner_and_nobody_with_their_name() {
    let (dir, c, f) = fixture().await;
    let folder = dir.path().join("meetings");
    std::fs::create_dir_all(&folder).unwrap();
    save(
        &folder.join("preferences.json"),
        &json!({"ownerName":"Dana Lee"}),
    )
    .unwrap();
    let m = &c.briefing.memory;
    // `promise` owes everything to somebody else.
    let own = promise(m, None, "Send it", None, chat("A"));
    let twin = promise(m, Some("Dana Lee"), "Call back", None, chat("A"));
    let theirs = promise(m, Some("Mira"), "Reply", None, chat("A"));
    let word = promise(
        m,
        Some("Me"),
        "Said by somebody",
        None,
        json!({"meetingId":"gone"}),
    );
    start(&c).await;
    let f = f.lock().unwrap();
    let from = |p: &arca_brain::Promise| {
        f.rows
            .get(&format!("promise:{}", p.id))
            .map(|r| r["body"]["promisor"].clone())
    };
    assert_eq!(from(&own), Some(json!("me")));
    assert_eq!(from(&twin), Some(json!("me")));
    assert_eq!(from(&theirs), Some(json!(theirs.promisor_id)));
    assert_eq!(from(&word), None);
    assert_eq!(f.rows["person:me"]["body"]["name"], "Me");
    assert!(!f.rows.contains_key(&format!("person:{}", m.owner)));
    let to = &f.rows[&format!("promise:{}", own.id)]["body"]["beneficiary"];
    assert_eq!(to, &json!(own.beneficiary_id));
}

#[tokio::test]
async fn a_recording_that_cannot_be_read_right_now_is_not_a_deleted_one() {
    let (dir, c, f) = fixture().await;
    let id = uuid::Uuid::new_v4().to_string();
    let folder = dir.path().join("meetings").join(&id);
    std::fs::create_dir_all(&folder).unwrap();
    let from = json!({"meetingId":id});
    let p = promise(&c.briefing.memory, Some("Mira"), "Send agenda", None, from);
    bind_email(&c.briefing.memory, &p, "mira@example.test");
    let saved = json!({"createdAt":1_000,"phase":"complete","notes":{"title":"Harbor","tldr":"x"},
        "participants":[{"name":"Mira","personId":p.promisor_id,"email":"mira@example.test"}],"segments":[]});
    let file = folder.join("meeting.json");
    save(&file, &saved).unwrap();
    start(&c).await;
    let keys = [
        format!("promise:{}", p.id),
        format!("encounter:{id}"),
        format!("person:{}", p.promisor_id),
    ];
    let deleted = || {
        let f = f.lock().unwrap();
        keys.each_ref().map(|k| f.rows[k]["deleted"] == true)
    };
    std::fs::write(&file, "{").unwrap();
    let other = promise(&c.briefing.memory, None, "Buy milk", None, chat("Home"));
    c.tick().await.unwrap();
    assert_eq!(deleted(), [false; 3]);
    let key = format!("promise:{}", other.id);
    assert!(f.lock().unwrap().rows[&key]["body"].is_object());
    save(&file, &saved).unwrap();
    c.tick().await.unwrap();
    assert_eq!(deleted(), [false; 3]);
    std::fs::remove_dir_all(&folder).unwrap();
    c.tick().await.unwrap();
    assert_eq!(deleted(), [true; 3]);
}

#[tokio::test]
async fn turning_it_off_offline_is_finished_later_and_keeps_the_last_answer() {
    let (_dir, c, f) = fixture().await;
    let p = promise(&c.briefing.memory, None, "Buy milk", None, chat("Home"));
    start(&c).await;
    let answer = json!({"id":"last","promiseId":p.id,"action":"done"});
    f.lock().unwrap().answers.push(answer);
    let off = |everything| disable(State(c.clone()), Json(Delete { everything }));
    f.lock().unwrap().down = true;
    let reply = off(true).await.unwrap().0;
    assert_eq!(reply, json!({"on":false,"erasing":true,"reason":"offline"}));
    // Asking for less does not take back what was asked first.
    let _ = off(false).await.unwrap();
    assert!(!c.enabled() && c.working());
    assert_eq!(c.tick().await, Err(Issue::Offline));
    let on = enable(State(c.clone()), Json(Enable { takeover: false })).await;
    assert_eq!(on.err(), Some(Issue::Offline));
    assert_eq!(status(State(c.clone())).await.0["erasing"], true);
    f.lock().unwrap().down = false;
    c.tick().await.unwrap();
    assert!(!c.working());
    assert_eq!(status(State(c.clone())).await.0["erasing"], false);
    assert_eq!(
        f.lock().unwrap().bodies.last().unwrap()["confirm"],
        "delete"
    );
    assert_eq!(current(&c, &p.id).status, arca_brain::PromiseStatus::Done);
}

#[tokio::test]
async fn device_only_retracts_single_source_records_and_no_request_contains_raw_material() {
    use arca_brain::{ClaimEvidenceInput, NewClaim, Provenance};
    let (dir, c, f) = fixture().await;
    let m = &c.briefing.memory;
    let id = uuid::Uuid::new_v4().to_string();
    let folder = dir.path().join("meetings").join(&id);
    std::fs::create_dir_all(&folder).unwrap();
    let p = promise(
        m,
        Some("Mira"),
        "Send agenda",
        None,
        json!({"meetingId":id}),
    );
    bind_email(m, &p, "mira@example.test");
    let second = promise(m, None, "Visit library", None, chat("private thread"));
    let save_meeting =
        |on| {
            save(&folder.join("meeting.json"),&json!({
      "createdAt":brain::now_ms(),"deviceOnly":on,"phase":"complete",
      "participants":[{"name":"Mira","personId":p.promisor_id,"email":"mira@example.test"}],
      "segments":[{"text":"A sentence from a transcript."}],
      "notes":{"title":"Quiet harbor","tldr":"A summary for Min"},
      "thread":"private thread","path":"/Users/min/track.wav"
    })).unwrap()
        };
    save_meeting(false);
    let proof = |event: &str| ClaimEvidenceInput {
        event_id: event.into(),
        span: SourceSpan::Record,
        polarity: EvidencePolarity::Supports,
        extractor_version: "test".into(),
    };
    let claim = |slot: &str, subject: &str, value: &str| {
        m.store
            .add_claim(
                &brain::commit("claim", slot),
                subject,
                NewClaim {
                    slot_key: slot.into(),
                    predicate: ClaimPredicate::Role,
                    object_entity_id: None,
                    value: Some(json!(value)),
                    valid_from: Some(1),
                    confidence: 1.0,
                    provenance: Provenance::User,
                    source_event_id: p.source_event_id.clone(),
                    evidence: vec![proof(&p.source_event_id)],
                },
            )
            .unwrap()
            .value
            .id
    };
    let only = claim("single", &p.promisor_id, "Editor");
    let both = claim("shared", &m.owner, "Writer");
    m.store
        .attach_claim_evidence(
            &brain::commit("evidence", "shared"),
            &both,
            proof(&second.source_event_id),
        )
        .unwrap();
    // Said in a chat: it does not rest on the recording, whatever that one is called.
    let cross = promise(m, None, "Discuss Quiet harbor", None, chat("Chat"));
    let addressed = [
        "Send to mira@example.test",
        "Read /Users/min/track.wav today",
        "Compare A / B by 12/24",
    ]
    .map(|what| promise(m, None, what, None, chat("Chat")).id);
    start(&c).await;
    let keys = [
        format!("person:{}", p.promisor_id),
        format!("claim:{only}"),
        format!("promise:{}", p.id),
        format!("encounter:{id}"),
    ];
    {
        let f = f.lock().unwrap();
        for k in &keys {
            assert!(f.rows[k]["body"].is_object(), "{k}");
        }
        assert_eq!(f.rows[&keys[0]]["body"]["role"], "Editor");
        assert_eq!(f.rows[&keys[3]]["body"]["people"], json!([p.promisor_id]));
        assert_eq!(f.rows[&keys[2]]["body"]["source"]["title"], "Quiet harbor");
        let what = addressed
            .each_ref()
            .map(|id| f.rows[&format!("promise:{id}")]["body"]["action"].clone());
        assert_eq!(
            what,
            ["Send to …", "Read … today", "Compare A / B by 12/24"]
        );
    }
    save_meeting(true);
    c.tick().await.unwrap();
    let f = f.lock().unwrap();
    for k in &keys {
        assert_eq!(f.rows[k]["deleted"], true, "{k}");
    }
    assert_eq!(f.rows[&format!("claim:{both}")]["body"]["text"], "Writer");
    assert_eq!(
        f.rows[&format!("promise:{}", cross.id)]["body"]["action"],
        "Discuss Quiet harbor"
    );
    for body in &f.bodies {
        for secret in [
            "A sentence from a transcript.",
            "A summary for Min",
            "/Users/min/track.wav",
            "mira@example.test",
            "private thread",
        ] {
            assert!(!body.to_string().contains(secret));
        }
    }
}

#[tokio::test]
async fn a_real_extraction_keeps_only_the_citation_and_short_public_fields() {
    let (_dir, c, f) = fixture().await;
    let m = &c.briefing.memory;
    let quote = "I will bring the folder.";
    let user = format!("June Lee from Oak is the editor.\n{quote}\nOther private words.");
    let (event, body) = m
        .ingest_turn("private-thread", "m1", &user, "Agreed.", 1000)
        .unwrap();
    let x = brain::parse_extraction(
        &json!({"people":[{"name":"June Lee","org":"Oak","role":"Editor"}],
        "promises":[{"from":"me","to":"June Lee","action":"Bring folder","quote":quote}]})
        .to_string(),
    )
    .unwrap();
    m.apply(&event, &body, x).unwrap();
    let p = m.store.list_promises(None).unwrap().pop().unwrap();
    m.store
        .add_alias(
            &brain::commit("alias", "June"),
            &p.beneficiary_id,
            arca_brain::NewAlias {
                kind: AliasKind::Name,
                namespace: "local".into(),
                lookup_key: "J Lee".into(),
                verified: false,
                valid_from: 1,
                valid_to: None,
            },
            &event,
        )
        .unwrap();
    let review = promise(m, Some("Sam"), "Uncertain ownership", None, chat("Plans"));
    m.store
        .open_review(
            &brain::commit("review", &review.id),
            "promise_owner",
            &review.id,
            "ask",
        )
        .unwrap();
    start(&c).await;
    let f = f.lock().unwrap();
    assert_eq!(
        f.rows[&format!("person:{}", p.beneficiary_id)]["body"],
        json!({"name":"June Lee","org":"Oak","role":"Editor","aliases":["J Lee"]})
    );
    assert_eq!(f.rows[&format!("promise:{}", p.id)]["body"]["quote"], quote);
    assert!(!f.rows.contains_key(&format!("promise:{}", review.id)));
    for body in &f.bodies {
        assert!(!body.to_string().contains("Other private words"));
        assert!(!body.to_string().contains("private-thread"));
    }
    assert_eq!(text(&"😀".repeat(130), 200).unwrap().chars().count(), 100);
    for (raw, sent) in [
        ("dana@example.co.kr로 보내기", Some("…로 보내기")),
        ("(~/Desktop/plan.md) 읽기", Some("(… 읽기")),
        ("https://example.test/x?key=1 확인", Some("… 확인")),
        ("C:\\Users\\me 정리", Some("… 정리")),
        ("@준호에게 1/2 초안", Some("@준호에게 1/2 초안")),
        ("mira@example.test", None),
    ] {
        assert_eq!(text(raw, 200).as_deref(), sent, "{raw}");
    }
}

#[tokio::test]
async fn device_only_recording_decisions_stay_local_and_prior_copies_are_retracted() {
    use crate::desktop_chat::meetings::tests::save_test_decision;

    let (dir, c, f) = fixture().await;
    let private_text = "Keep the zircon prototype.";
    let public_text = "Use glass for the panel.";
    save_test_decision(dir.path(), private_text, true);
    let public = save_test_decision(dir.path(), public_text, false);
    let decisions = || c.briefing.memory.index_json().unwrap()["decisions"].clone();
    let key_for = |value: &str| {
        let decisions = decisions();
        let row = decisions
            .as_array()
            .unwrap()
            .iter()
            .find(|row| row["value"] == value)
            .unwrap();
        format!("claim:{}", row["id"].as_str().unwrap())
    };
    let private_key = key_for(private_text);
    let public_key = key_for(public_text);

    start(&c).await;
    {
        let f = f.lock().unwrap();
        assert!(!f.rows.contains_key(&private_key));
        assert_eq!(f.rows[&public_key]["body"]["text"], public_text);
    }

    let file = dir
        .path()
        .join("meetings")
        .join(public.to_string())
        .join("meeting.json");
    let mut meeting: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    meeting["deviceOnly"] = json!(true);
    save(&file, &meeting).unwrap();
    c.tick().await.unwrap();

    assert_eq!(decisions().as_array().unwrap().len(), 2);
    let f = f.lock().unwrap();
    assert_eq!(f.rows[&public_key]["deleted"], true);
    assert!(f.rows[&public_key]["body"].is_null());
    assert!(!f.rows.contains_key(&private_key));
    assert!(
        f.bodies
            .iter()
            .all(|body| !body.to_string().contains(private_text))
    );
}
