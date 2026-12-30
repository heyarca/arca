//! Events becoming messages: once, at the right time, in the right words, and without acting.
use super::fixture::{Fixture, HOUR, NOW, api_key, codex, grok, own_endpoint, seoul, until};
use super::*;
use crate::desktop_chat::briefing::tests_support::{chat, promise};
use arca_brain::DueSpec;

const OFFER: &str =
    "견적 회의 정리했어요.\n\n1. **견적서** 목요일까지 보내야 해요.\n→ 초안 써 드릴까요?";

/// The model answers every message of Arca's with `reply`.
fn says(reply: &str) -> Value {
    json!([{"when":"colleague of","reply":reply}])
}

#[tokio::test]
async fn a_finished_recording_is_told_once_and_the_main_thread_is_not_touched() {
    let f = Fixture::new(json!([codex()]));
    f.rules(says(OFFER));
    let main = f.main("codex").await;
    let id = f.recording(
        "견적 회의",
        json!({"notes":{"title":"견적 회의","tldr":"- 견적을 다시 보기로 했다","decisions":[],
            "promises":[{"who":"나","what":"견적서 보내기","due":"2026-12-24"},{"who":"지현","what":"도면 확인","due":null}]}}),
    );
    let finished = || recording_finished(&f.s, id.parse().unwrap(), "notes");
    finished();
    f.at(NOW + 60_000);
    f.pass().await;

    let messages = f.messages();
    assert_eq!(messages.len(), 1);
    assert_eq!(messages[0].markdown, OFFER);
    assert_eq!(
        serde_json::from_str::<Value>(&messages[0].reasons).unwrap(),
        json!([{"kind":"recording","title":"견적 회의","outcome":"notes"}])
    );
    assert_eq!(
        *f.told.0.lock().unwrap(),
        [(main.clone(), messages[0].id.clone(), true)]
    );
    // The call names the chat's own model and carries no tools, and the evidence says whose is whose.
    let call = &f.requests("orchestration.toollessTurn")[0];
    assert_eq!(
        (&call["instanceId"], &call["model"], &call["toolless"]),
        (&json!("codex"), &json!("gpt-6.2-sol"), &json!(true))
    );
    let prompt = &f.prompts()[0];
    assert!(prompt.contains("Two to-dos of theirs are two items"));
    assert!(prompt.contains("End every item with one offer"));
    let data: Value = serde_json::from_str(prompt.split_once("DATA:\n").unwrap().1).unwrap();
    assert_eq!(data["news"][0]["unclearWhose"][0]["what"], "견적서 보내기");
    assert_eq!(data["news"][0]["unclearWhose"][0]["due"], "2026-12-24");
    assert_eq!(data["news"][0]["otherPeoplesToDos"][0]["who"], "지현");

    // Hearing of it again, or looking again, tells nothing again.
    finished();
    f.pass().await;
    assert_eq!(f.messages().len(), 1);
    assert_eq!(f.prompts().len(), 1);

    // Nothing ran in the main thread, and its access mode was never changed.
    assert!(f.commands("message.dispatch").is_empty());
    assert!(f.commands("thread.runtime-mode.set").is_empty());
    let view = f.view(&main).await;
    assert_eq!(view["accessMode"], "full-access");
    assert_eq!(view["messages"][0]["markdown"], OFFER);
    assert_eq!(view["messages"][0]["role"], "assistant");
    assert_eq!(view["messages"][0]["reasons"][0]["kind"], "recording");
    // The sidebar shows it as something new to read.
    let row = f
        .rows()
        .await
        .into_iter()
        .find(|r| r["id"] == main.as_str());
    let row = row.unwrap();
    assert_eq!(row["isMain"], true);
    assert!(
        row["lastLine"]
            .as_str()
            .unwrap()
            .starts_with("견적 회의 정리했어요. 1.")
    );
    assert!(row["latestRun"]["completedAt"].as_str() > row["lastVisitedAt"].as_str());
}

/// What this Mac saves of a recording the iPhone made. `more` goes into its `relay` record.
fn from_iphone(items: Value, more: Value) -> Value {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let items = STANDARD.encode(items.to_string());
    let mut relay = json!({"local_author":false,"projection":{},
        "wire":{"title":"주간 회의","actionItemsJSON":items}});
    for (key, value) in more.as_object().into_iter().flatten() {
        relay[key] = value.clone();
    }
    let notes = json!({"title":"주간 회의","tldr":"- 견적서를 보내기로 했다","topics":[],"decisions":[],"promises":[]});
    json!({"notes":notes,"relay":relay,"segments":[{"startMs":0,"text":"시작할게요"}]})
}
/// The phone reached this Mac for the first time at `at`.
fn paired(f: &Fixture, at: i64) {
    let folder = f.dir.path().join("meetings");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("phone-library.json"), at.to_string()).unwrap();
}

#[tokio::test]
async fn a_recording_of_the_iphone_is_told_once_with_its_to_dos() {
    let f = Fixture::new(json!([codex()]));
    f.rules(says("주간 회의 정리했어요."));
    f.main("codex").await;
    paired(&f, NOW - 20 * HOUR);
    let due = DueSpec::LocalDate {
        date: "2026-12-28".into(),
        timezone: "Asia/Seoul".into(),
    };
    let filed = promise(&f.s.memory, None, "견적서 보내기", Some(due), chat("회의"));
    let (quote, contract) = (
        "AAAAAAAA-1111-4111-8111-111111111111",
        "BBBBBBBB-1111-4111-8111-111111111111",
    );
    let items = json!([{"id":quote,"text":"견적서 보내기","assigneeName":"민성","dueDay":"2026-12-24"},
        {"id":contract,"text":"계약서 검토","assigneeName":"김대표"}]);
    let receipts = json!({(quote.to_lowercase()):{"receipt":filed.id,"assignee":"민성"}});
    let recording = from_iphone(items, json!({ "filed": receipts }));
    let id = f.recording("", recording);
    recording_finished(&f.s, id.parse().unwrap(), "notes");
    f.pass().await;
    assert_eq!(f.messages().len(), 1);
    let reasons: Value = serde_json::from_str(&f.messages()[0].reasons).unwrap();
    assert_eq!(
        reasons,
        json!([{"kind":"recording","title":"주간 회의","outcome":"notes"}])
    );
    let prompt = f.prompts().remove(0);
    let data: Value = serde_json::from_str(prompt.split_once("DATA:\n").unwrap().1).unwrap();
    // The date is the one in the ledger, where it was moved.
    assert_eq!(
        data["news"][0]["theirToDos"],
        json!([{"what":"견적서 보내기","due":"2026-12-28"}])
    );
    assert_eq!(data["news"][0]["otherPeoplesToDos"][0]["who"], "김대표");

    recording_finished(&f.s, id.parse().unwrap(), "notes");
    let f = f.restart().await;
    f.pass().await;
    assert_eq!(f.messages().len(), 1);
}

#[tokio::test]
async fn a_start_tells_no_recording_the_iphone_works_on_or_brought_along() {
    let f = Fixture::new(json!([codex()]));
    f.rules(says("녹음이 하나 들어왔어요."));
    f.main("codex").await;
    paired(&f, NOW - 5 * HOUR);
    let made = |hours: i64, relay: Value| {
        let mut m = from_iphone(json!([]), relay);
        m["createdAt"] = json!(NOW - hours * HOUR);
        f.recording("", m)
    };
    let waiting = made(1, json!({ "announce_by": NOW + 60_000 }));
    // Made after Arca's first start, but before this Mac knew the phone.
    made(8, json!({}));
    let before = made(30, json!({}));
    let imported = f.recording("옛 회의", json!({"origin":{"kind":"swiftArchive"}}));
    let f = f.restart().await;
    // From before the first start, or out of the older app: never, whoever reports it.
    for id in [&before, &imported] {
        recording_finished(&f.s, id.parse().unwrap(), "notes");
    }
    f.pass().await;
    assert!(f.messages().is_empty());
    assert!(f.prompts().is_empty());

    // The phone sent no notes in time. When they come after all, that is not news again.
    let path = f.dir.path().join("meetings").join(&waiting);
    let path = path.join("meeting.json");
    let mut m: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    m["relay"]["announce_by"] = Value::Null;
    let written = m.clone();
    m["notes"]["tldr"] = json!("");
    std::fs::write(&path, m.to_string()).unwrap();
    recording_finished(&f.s, waiting.parse().unwrap(), "transcript");
    f.pass().await;
    assert_eq!(f.messages().len(), 1);
    assert!(f.messages()[0].reasons.contains("transcript"));
    std::fs::write(&path, written.to_string()).unwrap();
    let f = f.restart().await;
    f.pass().await;
    assert_eq!(f.messages().len(), 1);
}

#[tokio::test]
async fn a_crash_before_or_after_posting_never_tells_anything_twice() {
    let f = Fixture::new(json!([codex()]));
    f.rules(json!([{"when":"colleague of","reply":OFFER,"hold":"never"}]));
    f.main("codex").await;
    f.recorded("견적 회의");
    // The daemon dies while the model is writing.
    let s = f.s.clone();
    let writing = tokio::spawn(async move { pass(&s).await });
    until("the model to be asked", || f.prompts().len() == 1).await;
    writing.abort();
    let _ = writing.await;
    assert!(f.messages().is_empty());

    let f = f.restart().await;
    f.rules(says(OFFER));
    f.pass().await;
    assert_eq!(f.messages().len(), 1);
    // It dies again right after posting.
    let f = f.restart().await;
    f.pass().await;
    assert_eq!(f.messages().len(), 1);
    assert_eq!(f.told.0.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_failed_try_waits_longer_each_time_and_ends() {
    let f = Fixture::new(json!([codex()]));
    f.rules(json!([{"when":"colleague of","fail":"overloaded"}]));
    f.main("codex").await;
    let id = format!("recording:{}:notes", f.recorded("견적 회의"));
    let mut now = NOW;
    for minutes in RETRY_MINUTES {
        f.pass().await;
        let tries = f.prompts().len();
        f.pass().await;
        assert_eq!(f.prompts().len(), tries, "no try before its time");
        now += minutes * 60_000;
        f.at(now);
    }
    assert_eq!(f.event(&id).status, "waiting");
    // It is night by now; the last try waits for the morning like everything else.
    f.at(seoul(23, 7, 30));
    f.pass().await;
    let event = f.event(&id);
    assert_eq!((event.status.as_str(), event.attempts), ("dropped", 8));
    assert_eq!(event.reason.as_deref(), Some("failed"));
    assert!(f.messages().is_empty());
}

#[tokio::test]
async fn an_answer_that_nothing_is_worth_saying_stays_hidden() {
    let f = Fixture::new(json!([codex()]));
    f.rules(says(" `[[quiet]]` nothing new"));
    let main = f.main("codex").await;
    let id = format!("recording:{}:notes", f.recorded("빈 회의"));
    f.pass().await;
    f.pass().await;
    assert_eq!(f.prompts().len(), 1);
    assert_eq!(f.event(&id).status, "quiet");
    assert!(f.messages().is_empty());
    assert!(f.told.0.lock().unwrap().is_empty(), "no dot and no alert");
    assert_eq!(f.view(&main).await["messages"], json!([]));
}

fn ended_task(f: &Fixture, main: &str, title: &str, status: &str) -> captain::Run {
    let now = f.s.briefing.clock().now_ms();
    let run = captain::Run {
        id: format!("task:{title}:0"),
        main: main.into(),
        title: title.into(),
        created_at: schedule::iso_ms(now),
        reply_id: Some("reply".into()),
        tasks: vec![captain::Task {
            title: title.into(),
            task: "Compare the plans".into(),
            status: status.into(),
            summary: Some("Plan B is cheaper: https://plans.example/b".into()),
            started_at: Some(now - 600_000),
            ended_at: Some(now),
            ..Default::default()
        }],
        ..Default::default()
    };
    captain::edit(f.dir.path(), |b| b.runs.push(run.clone()));
    task_ended(&f.s, &run, 0);
    run
}

#[tokio::test]
async fn quiet_hours_hold_everything_but_the_results_of_work() {
    let f = Fixture::new(json!([codex()]));
    f.rules(says("비교 끝났어요."));
    let main = f.main("codex").await;
    f.at(seoul(22, 23, 30));
    f.recorded("야근 회의");
    f.pass().await;
    assert!(f.messages().is_empty());
    ended_task(&f, &main, "Compare plans", "done");
    f.pass().await;
    assert_eq!(f.messages().len(), 1);
    assert!(f.messages()[0].reasons.contains("Compare plans"));
    assert!(!f.told.0.lock().unwrap()[0].2, "no alert at night");
    f.at(seoul(23, 6, 59));
    f.pass().await;
    assert_eq!(f.messages().len(), 1);
    f.at(seoul(23, 7, 0));
    f.pass().await;
    assert_eq!(f.messages().len(), 2);
    assert!(f.messages()[1].reasons.contains("야근 회의"));
    assert!(f.told.0.lock().unwrap()[1].2);
}

#[tokio::test]
async fn events_that_wait_together_are_told_in_one_message() {
    let f = Fixture::new(json!([codex()]));
    f.rules(says("세 가지 있어요."));
    let main = f.main("codex").await;
    f.recorded("첫 회의");
    f.recorded("둘째 회의");
    ended_task(&f, &main, "Compare plans", "failed");
    f.pass().await;
    assert_eq!(f.prompts().len(), 1);
    let messages = f.messages();
    assert_eq!(messages.len(), 1);
    let reasons: Vec<Value> = serde_json::from_str(&messages[0].reasons).unwrap();
    assert_eq!(reasons.len(), 3);
    assert_eq!(reasons[2]["outcome"], "failed");
}

#[tokio::test]
async fn a_message_of_the_person_always_goes_first() {
    let f = Fixture::new(json!([codex()]));
    let main = f.main("codex").await;
    f.rules(json!([
        {"when":"colleague of","reply":"낡은 인사","hold":"arca"},
        {"when":"오늘 뭐부터 할까","reply":"견적부터 하세요.","hold":"answer"},
    ]));
    f.recorded("견적 회의");
    let s = f.s.clone();
    let writing = tokio::spawn(async move { pass(&s).await });
    until("the model to be asked", || f.prompts().len() == 1).await;
    // They write at the same moment, and are not kept waiting.
    f.say(&main, "오늘 뭐부터 할까", false).await;
    f.touch("arca");
    writing.await.unwrap().unwrap();
    assert!(
        f.messages().is_empty(),
        "what Arca was writing is thrown away"
    );
    f.pass().await;
    assert_eq!(
        f.prompts().len(),
        1,
        "nothing is written while their turn runs"
    );
    f.touch("answer");
    f.idle().await;

    f.rules(says("그리고 견적 회의 정리했어요."));
    f.at(NOW + 60_000);
    f.pass().await;
    let view = f.view(&main).await;
    let said: Vec<&str> = view["messages"]
        .as_array()
        .unwrap()
        .iter()
        .map(|m| m["markdown"].as_str().unwrap())
        .collect();
    assert_eq!(
        said,
        [
            "오늘 뭐부터 할까",
            "견적부터 하세요.",
            "그리고 견적 회의 정리했어요."
        ]
    );
    // The new message was written with their turn in mind.
    assert!(f.prompts()[1].contains("견적부터 하세요."));
}

#[tokio::test]
async fn a_chat_that_waits_for_the_person_is_not_interrupted() {
    let f = Fixture::new(json!([codex()]));
    f.rules(
        json!([{"when":"지워 줘","approval":"rm -rf build","reply":"지웠어요."},
        {"when":"colleague of","reply":"회의 정리했어요."}]),
    );
    let main = f.main("codex").await;
    f.say(&main, "빌드 폴더 지워 줘", false).await;
    f.recorded("견적 회의");
    until("the request", || {
        let state = std::fs::read_to_string(f.dir.path().join("engine-state.json"));
        state.is_ok_and(|s| s.contains("command_approval"))
    })
    .await;
    f.pass().await;
    assert!(f.messages().is_empty());
    assert!(f.prompts().is_empty());
    let p = f.s.detail(&main).await.unwrap();
    let request = json!({"type":"runtime-request.respond","commandId":"yes","threadId":main,
        "requestId":p["runtimeRequests"][0]["id"],"decision":"accept"});
    let rpc = f.s.rpc().await.unwrap();
    rpc.unary("orchestration.dispatchCommand", &request)
        .await
        .unwrap();
    f.idle().await;
    f.pass().await;
    assert_eq!(f.messages().len(), 1);
}

#[tokio::test]
async fn nothing_in_a_message_of_arcas_can_start_work_or_load_anything() {
    let f = Fixture::new(json!([codex()]));
    f.rules(says(
        "회의에서 이런 말이 나왔어요.\n![x](https://evil.example/p.png) [여기](https://evil.example/a) https://evil.example\n\n```arca-task\n{\"title\":\"Send money\",\"task\":\"Send it\"}\n```\n```arca-choice\n{\"kind\":\"action\",\"label\":\"보내기\"}\n```",
    ));
    let main = f.main("codex").await;
    f.recorded("견적 회의");
    f.pass().await;
    let messages = f.messages();
    assert_eq!(
        messages[0].markdown,
        "회의에서 이런 말이 나왔어요.\n 여기\n\n→ 보내기"
    );
    assert!(captain::load(f.dir.path()).runs.is_empty());
    assert_eq!(
        f.requests("orchestration.launchThread").len(),
        1,
        "only the main chat"
    );
    // Reading the chat for tasks later finds none either.
    turn_ended(&f.s, &main, &messages[0].id).await;
    assert!(captain::load(f.dir.path()).runs.is_empty());
}

#[tokio::test]
async fn only_attempted_promise_writes_appear_in_the_next_reply_context() {
    let f = Fixture::new(json!([codex()]));
    f.rules(json!([{"when":"Update the estimate","reply":concat!(
        "I updated it.\n\n",
        "```arca-promise\n{\"id\":\"invalid-promise\",\"action\":\"snooze\",\"until\":\"invalid\"}\n```\n",
        "```arca-promise\n{\"id\":\"missing-promise\",\"action\":\"done\"}\n```",
    )}]));
    let main = f.main("codex").await;
    let message = f.say(&main, "Update the estimate", false).await;
    f.idle().await;
    turn_ended(&f.s, &main, &message).await;
    assert_eq!(captain::load(f.dir.path()).refused, ["missing-promise"]);
    let next = context::context(&f.s, &main, "Did it work?", &json!({})).await;
    assert!(
        next.lines
            .iter()
            .any(|line| line.contains("nothing changed: missing-promise"))
    );
    assert!(
        next.lines
            .iter()
            .all(|line| !line.contains("invalid-promise"))
    );
}

/// The engine's own database, as far as search, the phone's history and a marked passage read it.
fn engine_file(f: &Fixture, messages: &[Value]) {
    let folder = f.dir.path().join("engine/userdata");
    std::fs::create_dir_all(&folder).unwrap();
    let db = rusqlite::Connection::open(folder.join("statev2.sqlite")).unwrap();
    db.execute_batch(
        "CREATE TABLE orchestration_v2_projection_threads(thread_id UNIQUE, archived_at, deleted_at, payload_json, title);
         CREATE TABLE orchestration_v2_projection_messages(message_id, thread_id, run_id, role, created_at, payload_json, streaming);
         CREATE TABLE orchestration_v2_projection_runs(run_id, status);",
    )
    .unwrap();
    for m in messages {
        let field = |key: &str| m[key].as_str().unwrap();
        db.execute(
            "INSERT OR IGNORE INTO orchestration_v2_projection_threads VALUES (?1, NULL, NULL, '{}', 'A chat')",
            [field("threadId")],
        )
        .unwrap();
        db.execute(
            "INSERT INTO orchestration_v2_projection_messages VALUES (?1, ?2, NULL, ?3, ?4, ?5, 0)",
            rusqlite::params![
                field("id"),
                field("threadId"),
                field("role"),
                field("createdAt"),
                m.to_string()
            ],
        )
        .unwrap();
    }
}
/// The same from a few rows. A message whose id starts with "e" is one the engine wrote to the agent.
fn engine_record(f: &Fixture, rows: &[(&str, &str, &str, &str)]) {
    let row = |(thread, id, role, text): &(&str, &str, &str, &str)| {
        let at = schedule::iso_ms(NOW);
        let (by, source) = match id.starts_with('e') {
            true => ("agent", "server"),
            false => ("user", "web"),
        };
        json!({"id":id,"threadId":thread,"role":role,"text":text,"createdAt":at,"updatedAt":at,
            "createdBy":by,"creationSource":source})
    };
    engine_file(f, &rows.iter().map(row).collect::<Vec<_>>());
}

/// Everything the scripted engine holds.
fn all_said(f: &Fixture) -> Vec<Value> {
    let state = std::fs::read(f.dir.path().join("engine-state.json")).unwrap();
    let state: Value = serde_json::from_slice(&state).unwrap();
    let mut said = vec![];
    for (thread, entry) in state["threads"].as_object().unwrap() {
        for m in entry["messages"].as_array().unwrap() {
            let mut m = m.clone();
            m["threadId"] = json!(thread);
            said.push(m);
        }
    }
    said
}

#[tokio::test]
async fn a_search_finds_what_the_chats_show_and_nothing_else() {
    let f = Fixture::new(json!([codex()]));
    let task = "```arca-task\n{\"title\":\"견적서\",\"task\":\"Draft the estimate\"}\n```";
    f.rules(json!([
        {"when":"colleague of","reply":OFFER},
        {"when":"Draft the estimate","reply":"견적서.md 에 써 뒀어요."},
        {"when":"초안 써 줘","reply":format!("쓸게요.\n\n{task}")},
        {"when":"고마워","reply":"네!"},
    ]));
    let main = f.main("codex").await;
    f.recorded("견적 회의");
    f.pass().await;
    f.say(&main, "초안 써 줘", false).await;
    f.idle().await;
    f.say(&main, "고마워", false).await;
    f.idle().await;
    let work = || captain::load(f.dir.path()).runs[0].tasks[0].clone();
    until("the work to end", || work().status == "done").await;
    let worker = work().thread_id.unwrap();
    engine_file(&f, &all_said(&f));
    let find = async |query: &str| {
        let rows = search::find(&f.s, query).await.map_err(|e| e.0).unwrap();
        let text = |r: &Value, key: &str| r[key].as_str().unwrap().to_owned();
        assert!(rows.iter().all(|r| r["title"] == "A chat"));
        let row = |r: &Value| (text(r, "threadId"), text(r, "source"), text(r, "snippet"));
        rows.iter().map(row).collect::<Vec<_>>()
    };
    let hit = |thread: &str, who: &str, said: &str| (thread.to_owned(), who.into(), said.into());

    // The rules and lists before a message, the ground rules of a task and its block are nobody's words.
    for hidden in ["one long conversation", "arca-task", "spend money"] {
        assert!(
            all_said(&f)
                .iter()
                .any(|m| m["text"].as_str().unwrap().contains(hidden))
        );
        assert_eq!(find(hidden).await, [], "{hidden}");
    }
    // Both messages carry a list that names the recording; the person's words are in the older one.
    assert_eq!(find("초안 써").await, [hit(&main, "user", "초안 써 줘")]);
    // What Arca wrote first is not in the engine at all.
    let own = find("목요일까지").await;
    assert_eq!(
        (own.len(), &own[0].0, own[0].1.as_str()),
        (1, &main, "assistant")
    );
    assert!(own[0].2.contains("목요일까지 보내야 해요."), "{}", own[0].2);
    // A task's thread shows its instructions.
    assert_eq!(
        find("draft the ESTIMATE").await,
        [hit(&worker, "user", "Draft the estimate")]
    );
    assert_eq!(find("없는 말").await, []);
}

#[tokio::test]
async fn the_phone_and_a_marked_passage_see_what_the_chat_shows() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let f = Fixture::new(json!([codex()]));
    f.rules(says(OFFER));
    let main = f.main("codex").await;
    f.recorded("견적 회의");
    f.pass().await;
    let own = f.messages().remove(0);
    let (other, draft) = ("e".repeat(64), "f".repeat(64));
    captain::edit(f.dir.path(), |b| b.drafts.push(draft.clone()));
    let context = captain::block(&["Work you handed off".into()]);
    let task = "```arca-task\n{\"title\":\"견적서\",\"task\":\"Draft it\"}\n```";
    let choice = "```arca-choice\n{\"kind\":\"action\",\"label\":\"보내기\"}\n```";
    engine_record(
        &f,
        &[
            (&main, "m1", "user", &format!("{context}초안 써 줘")),
            (&main, "m2", "assistant", &format!("쓸게요.\n\n{task}")),
            (&main, "m3", "assistant", task),
            (&main, "m4", "assistant", choice),
            (&main, "e5", "user", "Continue where you left off."),
            (&other, "o1", "assistant", choice),
            (&draft, "d1", "assistant", "[[quiet]]"),
        ],
    );
    let (mut got, mut cursor) = (vec![], Value::Null);
    loop {
        let page = json!({"cursor":cursor,"part":null});
        let page = chat_sync::exchange_page(f.s.clone(), serde_json::from_value(page).unwrap());
        let page = page.map_err(|e| e.0).unwrap().0;
        if page["part"].is_null() {
            break;
        }
        let field = |key: &str| page["part"][key].as_str().unwrap().to_owned();
        let text = STANDARD.decode(field("bytes")).unwrap();
        got.push((
            field("thread"),
            field("id"),
            String::from_utf8(text).unwrap(),
        ));
        cursor = page["cursor"].clone();
    }
    let row = |thread: &str, id: &str, text: &str| (thread.into(), id.into(), text.into());
    let mut want = vec![
        row(&main, &format!("a:{}", own.id), OFFER),
        row(&main, "m:m1", "초안 써 줘"),
        row(&main, "m:m2", "쓸게요."),
        row(&main, "m:m4", "→ 보내기"),
        // Other chats keep their choice cards.
        row(&other, "m:o1", choice),
    ];
    want.sort();
    assert_eq!(got, want);

    // A passage is found where the person marked it, also in a message the engine does not have.
    let mark = |message: &str, at: i64, shown: &str, quote: &str| {
        let start = shown.find(quote).unwrap();
        json!({"kind":"highlight","commandId":format!("mark-{message}"),"collectionId":"chat","action":"remember",
            "target":{"threadId":main,"messageId":message,"sourceRevision":schedule::iso_ms(at),
                "startByte":start,"endByte":start + quote.len(),"quote":quote}})
    };
    for mark in [
        mark(&own.id, own.created_at, OFFER, "목요일까지"),
        mark("m1", NOW, "초안 써 줘", "초안"),
        mark("m2", NOW, "쓸게요.", "쓸게요."),
    ] {
        let mark = Json(serde_json::from_value(mark).unwrap());
        let answer = brain::gestures(State(f.s.clone()), mark).await;
        assert_eq!(answer.status(), 200);
    }
}

#[test]
fn a_message_reads_as_text_where_it_is_one_line_of_a_list() {
    let said = "[공정표](</w/공정표 (최종).csv>) 만들었어요.\n\n**15작업일**이에요. [문서](https://a.example/x)";
    assert_eq!(
        one_line(said, 160),
        "공정표 만들었어요. 15작업일이에요. 문서"
    );
}

// --- Which model writes ------------------------------------------------------------------------

#[tokio::test]
async fn a_model_without_the_tool_free_call_writes_in_a_thread_nobody_sees() {
    for (provider, name) in [
        (api_key(), "bills by use"),
        (own_endpoint(), "the person's own endpoint"),
        (grok(), "another provider"),
    ] {
        let f = Fixture::new(json!([provider]));
        // It asks to run a command before it answers, and nobody is there to say yes.
        f.rules(
            json!([{"when":"colleague of","reply":OFFER,"hold":"write","approval":"git push"}]),
        );
        let instance = provider["instanceId"].as_str().unwrap();
        let main = f.main(instance).await;
        f.recorded("견적 회의");
        let s = f.s.clone();
        let writing = tokio::spawn(async move { pass(&s).await });
        until("the model to be asked", || f.prompts().len() == 1).await;

        let launches = f.requests("orchestration.launchThread");
        assert_eq!(launches.len(), 2, "{name}");
        let (first, draft) = (&launches[0], &launches[1]);
        assert_eq!(draft["modelSelection"], first["modelSelection"], "{name}");
        assert_eq!(draft["runtimeMode"], "approval-required", "{name}");
        assert_eq!(draft["projectId"], "scratch", "{name}");
        // While it exists, no list and no route of the daemon shows it.
        let id = draft["threadId"].as_str().unwrap().to_owned();
        assert!(
            f.rows().await.iter().all(|r| r["id"] != id.as_str()),
            "{name}"
        );
        let read = detail(State(f.s.clone()), Path(id.clone())).await;
        assert!(read.is_err(), "{name}");
        f.touch("write");
        writing.await.unwrap().unwrap();

        assert_eq!(f.messages()[0].markdown, OFFER, "{name}");
        assert_eq!(f.messages()[0].thread, main);
        assert!(
            f.requests("orchestration.toollessTurn").is_empty(),
            "{name}"
        );
        let answers = f.commands("runtime-request.respond");
        assert_eq!(answers[0]["decision"], "decline", "{name}");
        // It is gone, and the main chat's own thread was not used.
        let gone = f.commands("thread.delete");
        assert_eq!(gone[0]["threadId"], id.as_str(), "{name}");
        let folders = std::fs::read_dir(f.dir.path().join("scratch")).unwrap();
        assert_eq!(folders.count(), 1, "{name}: only the main chat's folder");
        assert!(captain::load(f.dir.path()).drafts.is_empty(), "{name}");
        assert_eq!(f.commands("message.dispatch").len(), 1, "{name}");
        assert!(f.commands("thread.runtime-mode.set").is_empty(), "{name}");
        assert_eq!(silent(&f.s), None, "{name}");
    }
}

#[tokio::test]
async fn a_writing_thread_that_acts_is_stopped_and_says_nothing() {
    let f = Fixture::new(json!([grok()]));
    f.main("grok").await;
    for tool in [
        json!({"type":"dynamic_tool","toolName":"mcp__t3-code__create_threads","status":"running"}),
        json!({"type":"command_execution","input":"git push","status":"completed"}),
        json!({"type":"web_search","patterns":["secret"],"status":"running"}),
    ] {
        f.rules(json!([{"when":"colleague of","reply":OFFER,"tools":[tool],"approval":"ls"}]));
        f.recorded("견적 회의");
        f.pass().await;
        assert!(f.messages().is_empty(), "{tool}");
        assert!(captain::load(f.dir.path()).drafts.is_empty());
    }
    // Reading a file on this Mac is not acting.
    f.rules(json!([{"when":"colleague of","reply":OFFER,
        "tools":[{"type":"dynamic_tool","toolName":"Read","status":"completed"}]}]));
    f.recorded("다음 회의");
    f.pass().await;
    assert_eq!(f.messages().len(), 1);
}

#[tokio::test]
async fn a_refused_call_without_tools_is_written_in_a_thread_on_the_same_model() {
    let f = Fixture::new(json!([codex()]));
    f.rules(json!([{"when":"colleague of","via":"call","fail":"A signed-in subscription provider with tools disabled is required."},
        {"when":"colleague of","via":"thread","reply":OFFER}]));
    f.main("codex").await;
    f.recorded("견적 회의");
    f.pass().await;
    assert_eq!(f.messages().len(), 1);
    let launches = f.requests("orchestration.launchThread");
    assert_eq!(launches[1]["modelSelection"], launches[0]["modelSelection"]);
}

#[tokio::test]
async fn a_writing_thread_a_crash_left_behind_is_deleted_at_the_next_start() {
    let f = Fixture::new(json!([grok()]));
    f.rules(json!([{"when":"colleague of","reply":OFFER,"hold":"never"}]));
    f.set("goesOn", json!(true));
    f.main("grok").await;
    f.recorded("견적 회의");
    let s = f.s.clone();
    let writing = tokio::spawn(async move { pass(&s).await });
    until("the model to be asked", || f.prompts().len() == 1).await;
    writing.abort();
    let _ = writing.await;
    let left = captain::load(f.dir.path()).drafts;
    assert_eq!(left.len(), 1);

    let f = f.restart().await;
    assert!(captain::load(f.dir.path()).drafts.is_empty());
    let gone = f.commands("thread.delete");
    assert_eq!(gone.last().unwrap()["threadId"], left[0].as_str());
    f.rules(says(OFFER));
    f.pass().await;
    assert_eq!(f.messages().len(), 1);
}

#[tokio::test]
async fn a_signed_out_provider_stays_silent_says_why_and_speaks_once_it_is_back() {
    let f = Fixture::new(json!([codex(), own_endpoint()]));
    f.rules(says(OFFER));
    f.main("codex").await;
    let mut out = codex();
    out["auth"] = json!({"status":"unauthenticated"});
    out["status"] = json!("error");
    f.set("providers", json!([out, own_endpoint()]));
    f.rows().await;
    f.recorded("견적 회의");
    for _ in 0..5 {
        f.pass().await;
    }
    // The other provider could write, but it is not the one they chose for this chat.
    assert!(f.prompts().is_empty());
    let state = briefing::state_json(&f.s.briefing).unwrap();
    assert_eq!(state["silent"], "signedOut");
    assert_eq!(state["recent"][0]["status"], "waiting");
    let looks = f.requests("server.getConfig").len();
    f.pass().await;
    assert_eq!(
        f.requests("server.getConfig").len(),
        looks,
        "it stops looking"
    );

    f.set("providers", json!([codex(), own_endpoint()]));
    // The window reads the list of models after the sign-in.
    let query = axum::extract::Query(CatalogQuery { background: false });
    let _ = providers(State(f.s.clone()), query).await.unwrap();
    f.pass().await;
    assert_eq!(f.messages().len(), 1);
    let state = briefing::state_json(&f.s.briefing).unwrap();
    assert_eq!(state["silent"], Value::Null);
}

#[tokio::test]
async fn a_sign_in_the_engine_still_looks_at_is_looked_at_again_without_a_window() {
    let f = Fixture::new(json!([codex()]));
    f.rules(says(OFFER));
    // Nobody allowed this chat to cost money.
    let on_codex = json!({"provider":"codex","model":"gpt-6.2-sol"});
    open_main(&f.s, serde_json::from_value(on_codex).unwrap())
        .await
        .unwrap();
    // What the engine saved before it stopped does not say yet how the sign-in is paid for.
    let mut saved = codex();
    saved["auth"] = json!({"status":"authenticated","type":"chatgpt"});
    f.set("providers", json!([saved]));
    f.rows().await;
    f.recorded("견적 회의");
    for _ in 0..=LOOKS {
        f.pass().await;
    }
    assert!(f.prompts().is_empty());
    assert_eq!(silent(&f.s), None, "nothing the person could do about it");
    f.set("providers", json!([codex()]));
    f.pass().await;
    assert_eq!(f.messages().len(), 1);
}

// --- On, off, and the first start ----------------------------------------------------------------

#[tokio::test]
async fn it_is_on_without_a_question_and_starts_from_now() {
    let f = Fixture::new(json!([codex()]));
    f.rules(says("새 회의 정리했어요."));
    // A profile that had recordings before it had the loop.
    let db = rusqlite::Connection::open(f.dir.path().join("briefings.sqlite3")).unwrap();
    db.execute_batch(
        "DELETE FROM arca_loop; DELETE FROM arca_events; DELETE FROM briefing_settings; DELETE FROM briefing_audit",
    )
    .unwrap();
    drop(db);
    f.main("codex").await;
    f.recording("예전 회의", json!({}));
    let f = f.restart().await;
    let (_, settings) = f.s.briefing.settings().unwrap();
    assert!(settings.enabled, "nobody was asked");
    f.settings(|v| v.timezone = "Asia/Seoul".into());
    f.pass().await;
    assert!(
        f.prompts().is_empty(),
        "an old recording and a past morning are not news"
    );
    f.at(NOW + 2 * HOUR);
    f.recorded("새 회의");
    f.pass().await;
    assert_eq!(f.messages().len(), 1);
    assert!(f.messages()[0].reasons.contains("새 회의"));
}

#[tokio::test]
async fn an_off_stays_off_and_only_results_are_told() {
    let f = Fixture::new(json!([codex()]));
    f.rules(says("비교 끝났어요."));
    let main = f.main("codex").await;
    f.settings(|v| v.enabled = false);
    let id = format!("recording:{}:notes", f.recorded("견적 회의"));
    let f = f.restart().await;
    f.at(seoul(23, 8, 0));
    f.pass().await;
    assert_eq!(f.event(&id).reason.as_deref(), Some("off"));
    assert!(f.prompts().is_empty());
    assert_eq!(next_morning(&f.s.briefing.settings().unwrap().1, NOW), None);
    ended_task(&f, &main, "Compare plans", "done");
    f.pass().await;
    assert_eq!(f.messages().len(), 1);
    // Turning it on later does not bring back what was dropped.
    f.settings(|v| v.enabled = true);
    f.at(seoul(23, 13, 0));
    f.pass().await;
    assert_eq!(f.messages().len(), 1);
}

#[tokio::test]
async fn the_first_main_chat_is_made_when_there_is_something_to_say() {
    let f = Fixture::new(json!([codex()]));
    f.rules(says(OFFER));
    f.recorded("견적 회의");
    f.pass().await;
    assert!(
        f.requests("orchestration.launchThread").is_empty(),
        "a window may still know one"
    );
    let claim = |thread: Option<&str>| {
        let claim = serde_json::from_value(json!({ "threadId": thread })).unwrap();
        claim_main(State(f.s.clone()), Json(claim))
    };
    assert_eq!(claim(None).await.0["threadId"], Value::Null);
    f.pass().await;
    let main = captain::load(f.dir.path()).main.unwrap();
    assert_eq!(f.messages().len(), 1);
    let made = &f.requests("orchestration.launchThread")[0];
    assert_eq!(
        (&made["title"], &made["projectId"]),
        (&json!("Arca"), &json!("scratch"))
    );
    assert_eq!(made["modelSelection"]["instanceId"], "codex");
    // A second window cannot move it, and "Main chat" opens the same one.
    let other = "b".repeat(64);
    assert_eq!(claim(Some(&other)).await.0["threadId"], main.as_str());
    let opened = open_main(&f.s, Selection::default()).await.unwrap();
    assert_eq!(opened["id"], main.as_str());
}

#[tokio::test]
async fn a_windows_earlier_choice_is_taken_over_once() {
    let f = Fixture::new(json!([codex()]));
    let theirs = start_thread(&f.s, Selection::default()).await.unwrap();
    let id = theirs["id"].as_str().unwrap();
    let claim = serde_json::from_value(json!({ "threadId": id })).unwrap();
    let answer = claim_main(State(f.s.clone()), Json(claim)).await;
    assert_eq!(answer.0["threadId"], id);
    f.rules(says(OFFER));
    f.recorded("견적 회의");
    f.pass().await;
    assert_eq!(f.messages()[0].thread, id);
    // Deleting the main chat takes Arca's messages along, and the next event starts a new one.
    let _ = delete(State(f.s.clone()), Path(id.to_owned()))
        .await
        .unwrap();
    let left = f.s.briefing.store.lock().unwrap().arca_messages(id);
    assert!(left.unwrap().is_empty());
    f.recorded("다음 회의");
    f.pass().await;
    assert_ne!(f.messages()[0].thread, id);
}

fn choice(provider: &str, model: &str) -> Json<Picked> {
    let pick = json!({"provider":provider,"model":model,"allowMetered":true});
    Json(serde_json::from_value(pick).unwrap())
}

#[tokio::test]
async fn without_a_subscription_arca_waits_until_the_person_picked_a_model() {
    let f = Fixture::new(json!([api_key(), own_endpoint()]));
    f.rules(says(OFFER));
    // A model they allowed in another chat is no answer for this one.
    let sel = json!({"provider":"claude","model":"claude-opus-5-5","allowMetered":true});
    start_thread(&f.s, serde_json::from_value(sel).unwrap())
        .await
        .unwrap();
    captain::edit(f.dir.path(), |b| b.main_known = true);
    f.recorded("견적 회의");
    for _ in 0..5 {
        f.pass().await;
    }
    assert!(f.prompts().is_empty());
    assert_eq!(f.requests("orchestration.launchThread").len(), 1);
    let state = briefing::state_json(&f.s.briefing).unwrap();
    assert_eq!(state["silent"], "pickModel");
    assert_eq!(state["recent"][0]["status"], "waiting");

    let _ = pick_model(State(f.s.clone()), choice("claude", "claude-opus-5-5")).await;
    f.pass().await;
    assert_eq!(f.messages().len(), 1);
    let main = f.messages()[0].thread.clone();
    assert_eq!(f.view(&main).await["provider"], "claude");
    assert_eq!(silent(&f.s), None);
}

#[tokio::test]
async fn a_main_chat_that_starts_to_bill_waits_for_a_pick_and_writes_on_it_before_the_next_message()
{
    let f = Fixture::new(json!([codex(), own_endpoint()]));
    f.rules(says(OFFER));
    let on_codex = json!({"provider":"codex","model":"gpt-6.2-sol"});
    let main = open_main(&f.s, serde_json::from_value(on_codex).unwrap())
        .await
        .unwrap();
    let main = main["id"].as_str().unwrap().to_owned();
    f.recorded("견적 회의");
    f.pass().await;
    assert_eq!(f.messages().len(), 1);

    // They signed out of ChatGPT and put a key in: the same model costs money now.
    f.set("providers", json!([api_key(), own_endpoint()]));
    f.recorded("다음 회의");
    f.pass().await;
    assert_eq!(f.messages().len(), 1);
    assert_eq!(silent(&f.s), Some("pickModel"));
    let from_phone = || {
        let id = uuid::Uuid::new_v4().to_string();
        let body = serde_json::from_value(json!({"text":"안녕","messageId":id})).unwrap();
        let phone = axum::Extension(idle::FromPhone);
        turns::send(
            State(f.s.clone()),
            Path(main.clone()),
            Some(phone),
            Json(body),
        )
    };
    assert!(from_phone().await.is_err(), "nobody allowed that model");
    f.idle().await;

    // The pick counts at once. The chat itself moves with their next message.
    let pick = choice("claude", "claude-opus-5-5");
    let _ = pick_model(State(f.s.clone()), pick).await;
    f.pass().await;
    assert_eq!(f.messages().len(), 2);
    let draft = f.requests("orchestration.launchThread").pop().unwrap();
    assert_eq!(
        draft["modelSelection"],
        json!({"instanceId":"claude","model":"claude-opus-5-5"})
    );
    assert_eq!(f.view(&main).await["provider"], "codex");
    assert!(from_phone().await.is_ok());
    f.idle().await;
    assert_eq!(f.view(&main).await["provider"], "claude");
}

#[tokio::test]
async fn a_main_chat_that_only_the_phone_had_goes_on_with_the_pick() {
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    let f = Fixture::new(json!([api_key(), own_endpoint()]));
    f.rules(says(OFFER));
    let main = "a".repeat(64);
    let part = json!({"thread":main,"id":uuid::Uuid::new_v4().to_string(),"role":"user",
        "at":schedule::iso_ms(NOW),"offset":0,"bytes":STANDARD.encode("안녕"),"last":true});
    let page = serde_json::from_value(json!({"cursor":null,"part":part})).unwrap();
    let synced = chat_sync::exchange_page(f.s.clone(), page);
    assert!(synced.is_ok());
    let claim = serde_json::from_value(json!({ "threadId": main })).unwrap();
    let claimed = claim_main(State(f.s.clone()), Json(claim)).await;
    assert_eq!(claimed.0["threadId"], main.as_str());

    let opus = json!({"instanceId":"claude","model":"claude-opus-5-5"});
    let _ = pick_model(State(f.s.clone()), choice("claude", "claude-opus-5-5")).await;
    f.say(&main, "오늘 뭐 있어?", true).await;
    f.idle().await;
    let made = f.requests("orchestration.launchThread");
    assert_eq!(made.len(), 1);
    assert_eq!(
        (&made[0]["threadId"], &made[0]["modelSelection"]),
        (&json!(main), &opus)
    );
}

// --- Mornings and deadlines ------------------------------------------------------------------------

#[tokio::test]
async fn the_morning_brings_what_is_due_and_what_happened_once_a_day() {
    let f = Fixture::new(json!([codex()]));
    f.rules(says("좋은 아침이에요!"));
    let main = f.main("codex").await;
    let due = |day: &str| {
        Some(DueSpec::LocalDate {
            date: day.into(),
            timezone: "Asia/Seoul".into(),
        })
    };
    let memory = &f.s.memory;
    promise(
        memory,
        None,
        "견적서 보내기",
        due("2026-12-23"),
        chat("견적"),
    );
    promise(memory, None, "휴가 계획", due("2027-01-20"), chat("휴가"));
    promise(
        memory,
        Some("지현"),
        "도면 확인",
        due("2026-12-23"),
        chat("도면"),
    );
    f.settings(|v| v.display_name = "박민성".into());
    f.at(seoul(22, 21, 0));
    f.recorded("저녁 회의");
    ended_task(&f, &main, "Compare plans", "done");
    f.pass().await;
    let before = f.prompts().len();

    f.at(seoul(23, 7, 59));
    f.pass().await;
    assert_eq!(f.prompts().len(), before, "not yet eight");
    f.at(seoul(23, 8, 1));
    f.pass().await;
    let prompts = f.prompts();
    assert_eq!(prompts.len(), before + 1);
    let data = prompts.last().unwrap().split_once("DATA:\n").unwrap().1;
    let data: Value = serde_json::from_str(data).unwrap();
    let morning = &data["news"][0];
    assert_eq!(morning["event"], "it is morning");
    // Only what is theirs and due by tomorrow.
    assert_eq!(
        morning["due"],
        json!(["견적서 보내기 · due 2026-12-23 (Wed) · from \"견적\""])
    );
    assert_eq!(morning["recordingsSinceYesterday"][0]["title"], "저녁 회의");
    for told in ["recordingsSinceYesterday", "workInOtherThreads"] {
        assert_eq!(morning[told][0]["toldAlready"], true, "{told}");
    }

    // Restarting and looking again tells no second morning, and the same deadline is not nudged.
    let f = f.restart().await;
    f.at(seoul(23, 16, 30));
    f.pass().await;
    assert_eq!(f.prompts().len(), before + 1);
    let (_, settings) = f.s.briefing.settings().unwrap();
    assert_eq!(
        next_morning(&settings, seoul(23, 16, 30)),
        Some(seoul(24, 8, 0))
    );
}

#[tokio::test]
async fn an_empty_morning_asks_no_model_and_a_late_one_is_skipped() {
    let f = Fixture::new(json!([codex()]));
    f.rules(says("좋은 아침이에요!"));
    f.main("codex").await;
    f.at(seoul(23, 8, 0));
    f.pass().await;
    assert!(f.prompts().is_empty());
    let event = f.event("morning:2026-12-23");
    assert_eq!(
        (event.status.as_str(), event.reason.as_deref()),
        ("quiet", Some("nothingNew"))
    );
    // The Mac slept through the next one until the afternoon.
    promise(
        &f.s.memory,
        None,
        "보고서",
        Some(DueSpec::At(seoul(24, 20, 0))),
        chat("보고"),
    );
    f.at(seoul(24, 12, 30));
    f.pass().await;
    let store = f.s.briefing.store.lock().unwrap();
    assert!(store.event("morning:2026-12-24").unwrap().is_none());
}

#[tokio::test]
async fn a_deadline_nobody_mentioned_is_nudged_once_a_day() {
    let f = Fixture::new(json!([codex()]));
    f.rules(says("보고서 두 시간 남았어요."));
    f.main("codex").await;
    promise(
        &f.s.memory,
        None,
        "보고서 내기",
        Some(DueSpec::At(seoul(22, 17, 0))),
        chat("보고"),
    );
    f.at(seoul(22, 13, 0));
    f.pass().await;
    assert!(f.prompts().is_empty(), "four hours ahead is too early");
    f.at(seoul(22, 14, 30));
    f.pass().await;
    assert_eq!(f.messages().len(), 1);
    assert!(f.messages()[0].reasons.contains("보고서 내기"));
    f.at(seoul(22, 16, 0));
    f.pass().await;
    assert_eq!(f.messages().len(), 1);
}

#[tokio::test]
async fn a_to_do_finished_while_the_model_writes_is_not_mentioned() {
    let f = Fixture::new(json!([codex()]));
    f.rules(json!([{"when":"colleague of","reply":"보고서 곧 마감이에요.","hold":"go"}]));
    f.main("codex").await;
    let p = promise(
        &f.s.memory,
        None,
        "보고서 내기",
        Some(DueSpec::At(seoul(22, 17, 0))),
        chat("보고"),
    );
    f.at(seoul(22, 15, 0));
    let s = f.s.clone();
    let writing = tokio::spawn(async move { pass(&s).await });
    until("the model to be asked", || f.prompts().len() == 1).await;
    let evidence = arca_brain::Citation {
        event_id: p.source_event_id.clone(),
        span: arca_brain::SourceSpan::Record,
    };
    f.s.memory
        .store
        .set_promise_state(
            &brain::commit("done", &p.id),
            &p.id,
            p.seq,
            arca_brain::PromiseState::Done { evidence },
        )
        .unwrap();
    f.touch("go");
    writing.await.unwrap().unwrap();
    f.pass().await;
    assert!(f.messages().is_empty());
    assert_eq!(f.event("deadline:2026-12-22").status, "quiet");
}

#[tokio::test]
async fn send_now_works_at_night_and_with_the_switch_off_once_per_command() {
    let f = Fixture::new(json!([codex()]));
    f.rules(says("지금 상황이에요."));
    f.main("codex").await;
    f.settings(|v| v.enabled = false);
    f.at(seoul(22, 23, 30));
    f.recording("저녁 회의", json!({}));
    let first = ask_morning(&f.s.briefing, "cmd-1").unwrap();
    assert_eq!(first.status, "waiting");
    f.pass().await;
    ask_morning(&f.s.briefing, "cmd-1").unwrap();
    f.pass().await;
    assert_eq!(f.messages().len(), 1);
}

#[test]
fn a_morning_time_inside_quiet_hours_moves_to_their_end() {
    let settings = BriefingSettings {
        timezone: "Asia/Seoul".into(),
        morning_time: "06:00".into(),
        ..Default::default()
    };
    let tz = settings.zone().unwrap();
    assert_eq!(
        next_morning(&settings, seoul(22, 9, 0)),
        Some(seoul(23, 7, 0))
    );
    let of = |now| this_morning(&settings, now, &tz).map(|(date, _)| date);
    assert_eq!(of(seoul(22, 6, 30)), None);
    assert_eq!(of(seoul(22, 7, 0)).as_deref(), Some("2026-12-22"));
    assert_eq!(of(seoul(22, 10, 59)).as_deref(), Some("2026-12-22"));
    assert_eq!(of(seoul(22, 11, 0)), None);
}
