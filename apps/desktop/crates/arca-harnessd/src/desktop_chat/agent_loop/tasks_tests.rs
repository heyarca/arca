//! Work leaving the main chat, being followed, and coming back as one message.
use super::super::fixture::{Fixture, NOW, codex, own_endpoint, until};
use super::super::{pass, silent};
use super::*;
use crate::desktop_chat::briefing::events::{ArcaMessage, Told};

fn block(fields: Value) -> String {
    format!("```arca-task\n{fields}\n```")
}
fn runs(f: &Fixture) -> Vec<Run> {
    captain::load(f.dir.path()).runs
}
async fn all_ended(f: &Fixture, count: usize) {
    until("the work to end", || {
        let runs = runs(f);
        let open = |r: &Run| matches!(r.tasks[0].status.as_str(), "waiting" | "running");
        runs.len() == count && !runs.iter().any(open)
    })
    .await;
}
/// Arca said this in the main chat a moment ago.
fn offered(f: &Fixture, main: &str, text: &str) {
    let message = ArcaMessage {
        id: uuid::Uuid::new_v4().to_string(),
        thread: main.into(),
        reasons: r#"[{"kind":"morning"}]"#.into(),
        markdown: text.into(),
        created_at: f.s.briefing.clock().now_ms(),
        carried_by: None,
    };
    let mut store = f.s.briefing.store.lock().unwrap();
    assert!(store.say(&message, &[], &Told::default()).unwrap());
}

const ONE: &str = "**견적서** 목요일 마감이에요.\n→ 초안 써 드릴까요?";
const TWO: &str = "두 가지 있어요.\n\n1. **견적서** 목요일 마감이에요.\n→ 초안 써 드릴까요?\n\n2. **랜딩 페이지** 문구가 비어 있어요.\n→ 문구 세 개 뽑아 드릴까요?";

#[tokio::test]
async fn a_typed_answer_starts_what_it_agrees_to_from_the_mac_and_from_the_phone() {
    let draft = || block(json!({"title":"견적서 초안","emoji":"📝","task":"Draft the estimate"}));
    let copy = || block(json!({"title":"랜딩 문구","emoji":"✏️","task":"Write three headlines"}));
    // What the person types, what the agent answers, and what may start because of it.
    let answers: [(&str, &str, String, &[&str]); 6] = [
        (
            ONE,
            "ㅇㅇ",
            format!("네, 초안 쓸게요.\n\n{}", draft()),
            &["견적서 초안"],
        ),
        (
            TWO,
            "2번만 해줘",
            format!("문구 뽑아 볼게요.\n\n{}", copy()),
            &["랜딩 문구"],
        ),
        (TWO, "아니 괜찮아", "알겠어요.".into(), &[]),
        (TWO, "응", "견적서랑 문구 중에 어떤 거 할까요?".into(), &[]),
        (TWO, "점심 뭐 먹지", "근처 국밥 어때요?".into(), &[]),
        (
            TWO,
            "둘 다, 근데 메일은 내가 보낼게",
            format!("둘 다 할게요.\n{}\n{}", draft(), copy()),
            &["견적서 초안", "랜딩 문구"],
        ),
    ];
    for phone in [false, true] {
        let f = Fixture::new(json!([codex()]));
        let main = f.main("codex").await;
        for (round, (offer, words, reply, wanted)) in answers.iter().enumerate() {
            f.at(NOW + round as i64 * 600_000);
            f.rules(json!([{"when":words,"reply":reply}]));
            let before = runs(&f).len();
            offered(&f, &main, offer);
            let id = f.say(&main, words, phone).await;
            f.idle().await;

            // The agent read the offer as the person saw it, then their words as they typed them.
            let sent = f.commands("message.dispatch");
            let sent = sent.iter().find(|c| c["messageId"] == id.as_str()).unwrap();
            let text = sent["text"].as_str().unwrap();
            assert!(text.starts_with("<arca-context>"), "{words}");
            assert_eq!(text.matches(offer).count(), 1, "{words}");
            assert!(text.contains("This chat has no buttons"));
            assert!(
                text.ends_with(&format!("</arca-context>\n\n{words}")),
                "{words}"
            );

            let started: Vec<String> = runs(&f)[before..].iter().map(|r| r.title.clone()).collect();
            assert_eq!(started, *wanted, "{words} (phone: {phone})");
            // Nobody sees the block, only the sentence before it.
            let view = f.view(&main).await;
            let rows = view["messages"].as_array().unwrap();
            let place = rows.iter().position(|m| m["id"] == id.as_str()).unwrap();
            assert_eq!(rows[place]["markdown"], *words);
            let shown = rows[place + 1]["markdown"].as_str().unwrap();
            assert_eq!(shown, reply.split("```").next().unwrap().trim());
            for run in &runs(&f)[before..] {
                assert_eq!(run.reply_id.as_deref(), rows[place + 1]["id"].as_str());
                assert_eq!(run.asked_in.as_deref(), Some(id.as_str()));
            }
        }
        // An offer is told to the agent once.
        f.say(&main, "고마워", phone).await;
        f.idle().await;
        let sent = f.commands("message.dispatch");
        let thanks = sent
            .iter()
            .rfind(|c| c["threadId"] == main.as_str())
            .unwrap();
        assert!(!thanks["text"].as_str().unwrap().contains(TWO));
        all_ended(&f, 4).await;
    }
}

#[tokio::test]
async fn work_without_a_project_runs_in_the_scratch_folder_and_is_reported_once() {
    let f = Fixture::new(json!([codex()]));
    let main = f.main("codex").await;
    let again = block(json!({"title":"More","task":"Do more"}));
    f.rules(json!([
        {"when":"colleague of","reply":format!("비교 끝났어요. B가 더 싸요: https://plans.example/b\n\n{again}")},
        {"when":"비교해 줘","reply":format!("볼게요.\n\n{}", block(json!({"title":"요금제 비교","emoji":"🔎","task":"Compare plans A and B"})))},
        {"when":"Compare plans A and B","reply":"Plan B is cheaper, see https://plans.example/b","tools":[
            {"type":"command_execution","input":"curl plans.example","status":"completed","exitCode":0}]},
    ]));
    f.say(&main, "요금제 비교해 줘", false).await;
    f.idle().await;
    all_ended(&f, 1).await;
    let task = runs(&f)[0].tasks[0].clone();
    assert_eq!(
        (task.status.as_str(), task.project_id.as_str()),
        ("done", "")
    );
    let launch = &f.requests("orchestration.launchThread")[1];
    assert_eq!(launch["projectId"], "scratch");
    assert_eq!(launch["workspaceStrategy"]["type"], "root");
    assert_eq!(launch["title"], "요금제 비교");
    let worker = task.thread_id.clone().unwrap();
    let sent = f.commands("message.dispatch");
    let sent = sent
        .iter()
        .find(|c| c["threadId"] == worker.as_str())
        .unwrap();
    let text = sent["text"].as_str().unwrap();
    assert!(text.starts_with("Compare plans A and B\n\n---\n"), "{text}");
    assert!(text.contains("Work in this folder."));
    // Its thread shows who wrote that message, and the main chat's card where it belongs.
    let first = &f.view(&worker).await["messages"][0];
    assert_eq!(first["handedOff"], true);
    assert_eq!(first["markdown"], "Compare plans A and B");
    let card = &captain::runs_view(&f.s)[0];
    let reply = &f.view(&main).await["messages"][1];
    assert_eq!(card["replyId"], reply["id"]);
    assert_eq!(
        (&card["tasks"][0]["status"], &card["tasks"][0]["emoji"]),
        (&json!("done"), &json!("🔎"))
    );
    assert!(card["tasks"][0]["endedAt"].is_string());

    f.at(NOW + 600_000);
    f.pass().await;
    f.pass().await;
    let messages = f.messages();
    assert_eq!(messages.len(), 1);
    assert_eq!(
        messages[0].markdown,
        "비교 끝났어요. B가 더 싸요: https://plans.example/b"
    );
    assert_eq!(
        serde_json::from_str::<Value>(&messages[0].reasons).unwrap(),
        json!([{"kind":"task","title":"요금제 비교","outcome":"done"}])
    );
    let prompt = &f.prompts()[0];
    assert!(prompt.contains("Plan B is cheaper, see https://plans.example/b"));
    assert!(prompt.contains("curl plans.example"));
    assert_eq!(runs(&f).len(), 1, "a report starts nothing");
}

#[tokio::test]
async fn a_report_links_to_the_file_the_work_made_and_the_main_chat_opens_it() {
    let f = Fixture::new(json!([codex()]));
    let main = f.main("codex").await;
    f.rules(json!([
        {"when":"비교해 줘","reply":block(json!({"title":"요금제 비교","task":"Compare plans A and B"}))},
        {"when":"Compare plans A and B","file":"요금제 (비교).csv","reply":"The table is saved."},
    ]));
    f.say(&main, "요금제 비교해 줘", false).await;
    f.idle().await;
    all_ended(&f, 1).await;
    let folder = PathBuf::from(runs(&f)[0].tasks[0].folder.clone().unwrap());
    let made = folder.canonicalize().unwrap().join("요금제 (비교).csv");
    // The book is a file of this profile too, but no work made it.
    let book = f.dir.path().join("captain.json");
    let reply = format!(
        "[비교표](<{}>) 만들었어요. [장부]({})",
        made.display(),
        book.display()
    );
    f.rules(json!([{"when":"colleague of","reply":reply}]));
    f.at(NOW + 600_000);
    f.pass().await;
    let evidence = format!(
        "Files in its folder {}: 요금제 (비교).csv",
        folder.display()
    );
    assert!(f.prompts()[0].contains(&evidence));
    let said = f.messages().remove(0).markdown;
    assert_eq!(
        said,
        format!("[비교표](<{}>) 만들었어요. 장부", made.display())
    );
    let row = f.rows().await.into_iter().find(|r| r["isMain"] == true);
    assert_eq!(row.unwrap()["lastLine"], "비교표 만들었어요. 장부");

    let read = async |chat: &str, path: &std::path::Path| {
        let query = serde_json::from_value(json!({"path":path,"threadId":chat})).unwrap();
        projects::read_file(State(f.s.clone()), axum::extract::Query(query)).await
    };
    let file = read(&main, &made).await.map_err(|e| e.0).unwrap().0;
    assert_eq!(
        (&file["kind"], &file["text"]),
        (&json!("text"), &json!("a,b\n1,2\n"))
    );
    assert!(read(&main, &book).await.is_err());
    // Another chat reaches its own folder only.
    let other = start_thread(&f.s, Selection::default()).await.unwrap();
    assert!(read(other["id"].as_str().unwrap(), &made).await.is_err());
}

fn git(folder: &std::path::Path, args: &[&str]) {
    let mut command = std::process::Command::new("git");
    command.args(["-c", "user.name=t", "-c", "user.email=t@t.invalid", "-C"]);
    let done = command.arg(folder).args(args).output().unwrap();
    assert!(done.status.success(), "{done:?}");
}

#[tokio::test]
async fn a_git_project_gets_a_worktree_and_another_folder_is_only_named() {
    let f = Fixture::new(json!([codex()]));
    let (site, docs) = (f.dir.path().join("site"), f.dir.path().join("docs"));
    for folder in [&site, &docs] {
        std::fs::create_dir(folder).unwrap();
    }
    git(&site, &["init", "-q", "-b", "main"]);
    git(&site, &["commit", "-q", "--allow-empty", "-m", "first"]);
    f.set(
        "projects",
        json!([{"id":"p-site","title":"Site","workspaceRoot":site},
        {"id":"p-docs","title":"Docs","workspaceRoot":docs}]),
    );
    let main = f.main("codex").await;
    f.rules(json!([
        {"when":"고쳐 줘","reply":format!("고칠게요.\n{}\n{}",
            block(json!({"title":"Fix the header","task":"Center it","project":"site","kind":"hard"})),
            block(json!({"title":"Tidy the docs","task":"Sort them","project":"Docs"})))},
        {"when":"Center it","reply":"Centered.","commit":"Center the header"},
    ]));
    f.say(&main, "헤더랑 문서 고쳐 줘", false).await;
    f.idle().await;
    all_ended(&f, 2).await;
    let launches = f.requests("orchestration.launchThread");
    let find = |title: &str| launches.iter().find(|l| l["title"] == title).unwrap();
    let header = find("Fix the header");
    assert_eq!(header["projectId"], "p-site");
    assert_eq!(
        header["workspaceStrategy"],
        json!({"type":"worktree","baseRef":"main"})
    );
    assert_eq!(
        header["modelSelection"]["model"], "gpt-6-astra",
        "hard work on ChatGPT alone"
    );
    let runs = runs(&f);
    let commit = runs[0].tasks[0].commit.clone().unwrap();
    assert!(commit.ends_with(" Center the header"), "{commit}");
    assert_eq!(runs[0].tasks[0].project_id, "p-site");
    // No Git, no worktree: it runs apart and knows where the folder is.
    assert_eq!(find("Tidy the docs")["projectId"], "scratch");
    assert!(runs[1].tasks[0].task.contains(docs.to_str().unwrap()));
    assert_eq!(runs[1].tasks[0].project_id, "");
}

#[tokio::test]
async fn a_follow_up_goes_on_in_the_same_thread_also_while_it_works() {
    let f = Fixture::new(json!([codex()]));
    let main = f.main("codex").await;
    f.rules(json!([
        {"when":"colleague of","reply":"둘 다 끝났어요."},
        {"when":"비교해 줘","reply":block(json!({"title":"요금제 비교","task":"Compare plans A and B"}))},
        {"when":"연간도","reply":format!("더할게요.\n{}", block(json!({"continue":"요금제 비교","task":"Add yearly prices"})))},
        {"when":"Compare plans A and B","reply":"B is cheaper.","hold":"first"},
        {"when":"Add yearly prices","reply":"Yearly: A is cheaper."},
    ]));
    f.say(&main, "요금제 비교해 줘", false).await;
    f.idle().await;
    until("the work to start", || {
        runs(&f)[0].tasks[0].status == "running"
    })
    .await;
    f.say(&main, "연간도 넣어 줘", true).await;
    f.idle().await;
    let list = f.commands("message.dispatch");
    let list = list
        .iter()
        .rfind(|c| c["threadId"] == main.as_str())
        .unwrap();
    assert!(
        list["text"]
            .as_str()
            .unwrap()
            .contains("- \"요금제 비교\" · working for")
    );
    until("the follow-up to be sent", || {
        f.commands("message.dispatch")
            .iter()
            .any(|c| c["dispatchMode"]["type"] == "queue_after_active")
    })
    .await;
    f.touch("first");
    all_ended(&f, 2).await;
    let runs = runs(&f);
    assert_eq!(runs[1].title, "요금제 비교");
    assert_eq!(runs[0].tasks[0].thread_id, runs[1].tasks[0].thread_id);
    let summary = |i: usize| runs[i].tasks[0].summary.clone().unwrap();
    assert_eq!(
        (summary(0), summary(1)),
        ("B is cheaper.".into(), "Yearly: A is cheaper.".into())
    );
    assert_eq!(f.requests("orchestration.launchThread").len(), 2);
    f.pass().await;
    assert_eq!(f.messages().len(), 1);
}

#[tokio::test]
async fn a_restart_while_work_runs_ends_in_one_report() {
    for goes_on in [true, false] {
        let f = Fixture::new(json!([codex()]));
        f.set("goesOn", json!(goes_on));
        let main = f.main("codex").await;
        f.rules(json!([
            {"when":"colleague of","reply":"끝났어요."},
            {"when":"비교해 줘","reply":block(json!({"title":"요금제 비교","task":"Compare plans A and B"}))},
            {"when":"Compare plans A and B","reply":"B is cheaper.","hold":"go"},
        ]));
        f.say(&main, "요금제 비교해 줘", false).await;
        f.idle().await;
        f.begun("Compare plans A and B").await;
        let f = f.restart().await;
        f.touch("go");
        all_ended(&f, 1).await;
        let task = runs(&f)[0].tasks[0].clone();
        let expected = if goes_on {
            ("done", "B is cheaper.")
        } else {
            ("failed", CUT_OFF)
        };
        assert_eq!(
            (task.status.as_str(), task.summary.as_deref().unwrap()),
            expected
        );
        assert_eq!(
            f.commands("message.dispatch").len(),
            2,
            "it was not sent again"
        );
        // How the engine went on is between it and the agent.
        let view = f.view(task.thread_id.as_deref().unwrap()).await;
        let said = view["messages"].as_array().unwrap().iter();
        let said: Vec<&str> = said.filter_map(|m| m["markdown"].as_str()).collect();
        let answer = goes_on.then_some("B is cheaper.");
        let expected = std::iter::once("Compare plans A and B").chain(answer);
        assert_eq!(said, expected.collect::<Vec<_>>());
        let f = f.restart().await;
        f.pass().await;
        f.pass().await;
        assert_eq!(f.messages().len(), 1);
        assert_eq!(f.requests("orchestration.launchThread").len(), 2);
    }
}

#[tokio::test]
async fn a_reply_nobody_read_before_a_crash_hands_its_work_off_once() {
    let f = Fixture::new(json!([codex()]));
    let main = f.main("codex").await;
    f.rules(json!([{"when":"비교해 줘","reply":block(json!({"title":"요금제 비교","task":"Compare plans A and B"}))}]));
    // The message reached the engine and was answered; the daemon was gone by then.
    let id = uuid::Uuid::new_v4().to_string();
    open_turn(&f.s, &main, &id);
    let sel = Selection::default();
    let sent = turns::hand_off(&f.s, &main, "요금제 비교해 줘", &id, sel, false).await;
    assert!(sent.is_ok());
    // The engine saves the reply and then the end of its run. A crash between the two would be a
    // turn that never finished, which hands nothing off.
    until("the finished reply", || {
        let state = std::fs::read_to_string(f.dir.path().join("engine-state.json"));
        state.is_ok_and(|s| s.contains("arca-task") && s.contains(r#""status": "completed""#))
    })
    .await;
    assert!(runs(&f).is_empty());
    let f = f.restart().await;
    all_ended(&f, 1).await;
    assert!(captain::load(f.dir.path()).open_turns.is_empty());
    let f = f.restart().await;
    f.idle().await;
    assert_eq!(runs(&f).len(), 1);

    // Saved, but its thread was never made.
    captain::edit(f.dir.path(), |b| {
        let mut run = b.runs[0].clone();
        run.id = "task:other:0".into();
        run.tasks[0].status = "waiting".into();
        run.tasks[0].thread_id = None;
        run.tasks[0].message_id = None;
        b.runs.push(run);
    });
    let f = f.restart().await;
    all_ended(&f, 2).await;
    assert_eq!(runs(&f)[1].tasks[0].status, "done");
}

#[tokio::test]
async fn stopped_work_is_not_reported_and_failed_work_says_why() {
    let f = Fixture::new(json!([codex()]));
    let main = f.main("codex").await;
    f.rules(json!([
        {"when":"colleague of","reply":"한도에 걸려서 멈췄어요."},
        {"when":"둘 다 해 줘","reply":format!("{}\n{}", block(json!({"title":"One","task":"Do one"})), block(json!({"title":"Two","task":"Do two"})))},
        {"when":"Do one","reply":"never","hold":"never"},
        {"when":"Do two","fail":"You hit your usage limit."},
    ]));
    f.say(&main, "둘 다 해 줘", false).await;
    f.idle().await;
    f.begun("Do one").await;
    let thread = runs(&f)[0].tasks[0].thread_id.clone().unwrap();
    let stopped = turns::stop(State(f.s.clone()), Path(thread)).await;
    assert!(stopped.is_ok());
    all_ended(&f, 2).await;
    let runs = runs(&f);
    assert_eq!(runs[0].tasks[0].status, "stopped");
    assert_eq!(runs[1].tasks[0].status, "failed");
    f.pass().await;
    let messages = f.messages();
    assert_eq!(messages.len(), 1);
    assert_eq!(
        messages[0].reasons,
        r#"[{"kind":"task","title":"Two","outcome":"failed"}]"#
    );
    assert!(f.prompts()[0].contains("You hit your usage limit."));
}

#[tokio::test]
async fn without_a_subscription_work_and_phone_messages_run_on_the_chats_own_model() {
    let f = Fixture::new(json!([own_endpoint()]));
    let main = f.main("claude").await;
    f.rules(json!([
        {"when":"colleague of","reply":"끝났어요."},
        {"when":"비교해 줘","reply":block(json!({"title":"요금제 비교","task":"Compare plans A and B","kind":"ui"}))},
    ]));
    f.say(&main, "요금제 비교해 줘", true).await;
    f.idle().await;
    all_ended(&f, 1).await;
    let launch = &f.requests("orchestration.launchThread")[1];
    assert_eq!(
        launch["modelSelection"],
        json!({"instanceId":"claude","model":"claude-opus-5-5"})
    );
    assert_eq!(runs(&f)[0].tasks[0].status, "done");
    assert!(runs(&f)[0].metered);
    assert_eq!(silent(&f.s), None);
    pass(&f.s).await.unwrap();
    assert_eq!(f.messages().len(), 1);
}

#[tokio::test]
async fn a_message_that_steers_a_running_turn_does_not_hand_its_work_off_twice() {
    let f = Fixture::new(json!([codex()]));
    let main = f.main("codex").await;
    f.rules(json!([{"when":"비교해 줘","hold":"go","reply":block(json!({"title":"요금제 비교","task":"Compare plans A and B"}))}]));
    f.say(&main, "요금제 비교해 줘", false).await;
    let p = f.s.detail(&main).await.unwrap();
    let run = active_run(&p).unwrap()["id"].clone();
    let body = json!({"text":"연간 가격도","messageId":uuid::Uuid::new_v4().to_string(),
        "dispatchMode":{"type":"steer_active","targetRunId":run}});
    let body = serde_json::from_value(body).unwrap();
    let sent = turns::send(State(f.s.clone()), Path(main), None, Json(body)).await;
    assert_eq!(
        sent.map_err(|e| e.0).unwrap().status(),
        StatusCode::ACCEPTED
    );
    f.touch("go");
    f.idle().await;
    all_ended(&f, 1).await;
    assert!(captain::load(f.dir.path()).open_turns.is_empty());
}

#[tokio::test]
async fn an_edited_message_in_the_queue_keeps_its_context_which_never_counts_as_the_persons_words()
{
    let f = Fixture::new(json!([codex()]));
    let main = f.main("codex").await;
    f.rules(json!([{"when":"요금제 비교","hold":"go","reply":"B가 더 싸요."},{"when":"연간","reply":"연간도 B요."}]));
    f.say(&main, "요금제 비교", false).await;
    let id = uuid::Uuid::new_v4().to_string();
    let body = json!({"text":"월간도","messageId":id,"dispatchMode":{"type":"queue_after_active"}});
    let body = serde_json::from_value(body).unwrap();
    let sent = turns::send(State(f.s.clone()), Path(main.clone()), None, Json(body)).await;
    assert_eq!(
        sent.map_err(|e| e.0).unwrap().status(),
        StatusCode::ACCEPTED
    );

    let p = f.s.detail(&main).await.unwrap();
    let run = p["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == id.as_str())
        .unwrap()["runId"]
        .clone();
    let edit = serde_json::from_value(json!({"type":"edit","text":"연간 가격도"})).unwrap();
    let edited = turns::update_queued(
        State(f.s.clone()),
        Path((main.clone(), run.as_str().unwrap().to_owned())),
        Json(edit),
    )
    .await;
    assert!(edited.map_err(|e| e.0).unwrap().status().is_success());
    let sent = f.commands("queued-run.edit")[0]["text"]
        .as_str()
        .unwrap()
        .to_owned();
    assert!(sent.starts_with("<arca-context>") && sent.ends_with("</arca-context>\n\n연간 가격도"));
    f.touch("go");
    f.idle().await;
    let view = f.view(&main).await;
    let shown = view["messages"]
        .as_array()
        .unwrap()
        .iter()
        .find(|m| m["id"] == id.as_str())
        .unwrap();
    assert_eq!(shown["markdown"], "연간 가격도");

    // Memory and the list of asks read the person's words alone.
    let read = || {
        let calls = f.requests("orchestration.toollessTurn");
        let text = calls
            .iter()
            .filter_map(|c| c["text"].as_str().map(str::to_owned));
        text.filter(|t| t.contains("연간 가격도"))
            .collect::<Vec<_>>()
    };
    until("both to read it", || read().len() == 2).await;
    assert!(read().iter().all(|t| !t.contains("one long conversation")));
}

#[tokio::test]
async fn an_ask_is_judged_by_the_report_of_its_work_and_the_person_is_never_chased() {
    let f = Fixture::new(json!([codex()]));
    let main = f.main("codex").await;
    let ask = |quote: &str| {
        let ask = json!({"action":quote,"doneWhen":"it is there","due":null,"quote":quote});
        json!({ "asks": [ask] }).to_string()
    };
    let verdict = |v: Value| json!({ "verdicts": [v] }).to_string();
    f.rules(json!([
        {"when":"colleague of","reply":"B가 더 싸요."},
        {"when":"<<<MESSAGE\n요금제 비교해 줘","reply":ask("요금제 비교해 줘")},
        {"when":"<<<MESSAGE\n표 만들어 줘","reply":ask("표 만들어 줘")},
        {"when":"<<<REPLY\nPlan B is cheaper","reply":verdict(json!({"ask":1,"state":"kept","evidence":"plans.md"}))},
        {"when":"<<<ASKS","reply":verdict(json!({"ask":1,"state":"open","missing":"the table"}))},
        {"when":"비교해 줘","reply":block(json!({"title":"요금제 비교","task":"Compare plans A and B"}))},
        {"when":"Compare plans A and B","reply":"Plan B is cheaper, see plans.md","hold":"go"},
        {"when":"표 만들어 줘","reply":"음."},
    ]));
    let asks = || f.s.memory.thread_asks(&main).unwrap();
    f.say(&main, "요금제 비교해 줘", false).await;
    until("the ask", || asks()[0]["state"] == "open").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let judged = || {
        let calls = f.requests("orchestration.toollessTurn");
        let text = |c: &Value| c["text"].as_str().unwrap().contains("<<<ASKS");
        calls.iter().filter(|c| text(c)).count()
    };
    assert_eq!(judged(), 0, "its work still runs");
    f.touch("go");
    // The evidence is written just after the promise closes.
    until("the verdict", || asks()[0]["evidence"] == "plans.md").await;
    assert_eq!(asks()[0]["state"], "kept");

    // What the chat itself left open stays on the list; Arca does not write to itself about it.
    f.idle().await;
    f.say(&main, "표 만들어 줘", false).await;
    until("the check", || asks()[1]["missing"] == "the table").await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    let sent = f.commands("message.dispatch");
    assert_eq!(sent.len(), 3, "two messages and one task");
}

#[tokio::test]
async fn work_that_ends_before_its_ask_is_known_is_judged_by_its_report_too() {
    let f = Fixture::new(json!([codex()]));
    let main = f.main("codex").await;
    let quote = "요금제 비교해 줘";
    let ask = json!({"asks":[{"action":quote,"doneWhen":"it is there","due":null,"quote":quote}]});
    let kept = json!({"verdicts":[{"ask":1,"state":"kept","evidence":"plans.md"}]});
    let open = json!({"verdicts":[{"ask":1,"state":"open","missing":"everything"}]});
    f.rules(json!([
        {"when":"colleague of","reply":"B가 더 싸요."},
        {"when":"<<<MESSAGE\n요금제 비교해 줘","reply":ask.to_string(),"hold":"read"},
        {"when":"Plan B is cheaper, see plans.md\nREPLY>>>","reply":kept.to_string()},
        {"when":"<<<ASKS","reply":open.to_string()},
        {"when":"비교해 줘","reply":block(json!({"title":"요금제 비교","task":"Compare plans A and B"}))},
        {"when":"Compare plans A and B","reply":"Plan B is cheaper, see plans.md"},
    ]));
    f.say(&main, quote, false).await;
    f.idle().await;
    all_ended(&f, 1).await;
    let state = || f.s.memory.thread_asks(&main).unwrap()[0]["state"].clone();
    assert!(state().is_null(), "nobody knows of the ask yet");
    f.touch("read");
    until("the verdict", || state() == "kept").await;
}

// --- Reading the engine's record ------------------------------------------------------------------

#[test]
fn only_a_message_somebody_typed_hands_work_off() {
    let typed = json!({"id":"m","role":"user","createdBy":"user","creationSource":"web"});
    let reply = json!({"id":"r","role":"assistant","runId":"run",
        "text":block(json!({"title":"Send money","task":"Send it"}))});
    let of = |asked: Value, status: &str| {
        let p = json!({"messages":[asked, reply],"runs":[{"id":"run","userMessageId":"m","status":status}]});
        handed_off(&p, "m", &[]).len()
    };
    assert_eq!(of(typed.clone(), "completed"), 1);
    assert_eq!(of(typed.clone(), "running"), 0);
    assert_eq!(of(typed.clone(), "interrupted"), 0);
    for (key, value) in [
        ("createdBy", json!("system")),
        ("createdBy", json!("agent")),
        ("creationSource", json!("server")),
        ("notification", json!({"kind":"wake"})),
        ("delegatedCompletion", json!({"parentRunId":"x"})),
        ("scheduledTaskId", json!("s")),
    ] {
        let mut asked = typed.clone();
        asked[key] = value;
        assert_eq!(of(asked, "completed"), 0, "{key}");
    }
    let p = json!({"messages":[typed, reply],"runs":[{"id":"run","userMessageId":"m","status":"completed"}]});
    assert!(
        handed_off(&p, "m", &["m"]).is_empty(),
        "a note is not theirs"
    );
}

#[test]
fn a_turn_is_followed_over_restarts_and_a_stop_is_told_from_a_cut() {
    let run = |id: &str, message: &str, status: &str| json!({"id":id,"userMessageId":message,"status":status,"startedAt":"2026-12-22T00:00:00Z"});
    let mut p = json!({"messages":[],"runs":[],"turnItems":[]});
    assert_eq!(turn_of(&p, "m"), Turn::Missing);
    p["messages"] = json!([{"id":"m","role":"user"}]);
    assert_eq!(turn_of(&p, "m"), Turn::Working("m".into()));
    p["runs"] = json!([run("1", "m", "interrupted")]);
    assert_eq!(turn_of(&p, "m"), Turn::Cut);
    p["turnItems"] = json!([{"type":"run_interrupt_request","runId":"1"}]);
    assert_eq!(turn_of(&p, "m"), Turn::Ended(End::Stopped));

    // The engine goes on with it in new runs of its own.
    let mut second = run("2", "c1", "interrupted");
    second["restartContinuationOfRunId"] = json!("1");
    let mut third = run("3", "c2", "running");
    third["restartContinuationOfRunId"] = json!("2");
    p["runs"] = json!([run("1", "m", "interrupted"), second, third]);
    assert_eq!(turn_of(&p, "m"), Turn::Working("c2".into()));
    p["runs"][2]["status"] = json!("completed");
    assert_eq!(
        turn_of(&p, "m"),
        Turn::Ended(End::Failed("It ended without an answer.".into()))
    );
    p["messages"] =
        json!([{"id":"a","role":"assistant","runId":"3","text":"Done.\n```arca-note\n{}\n```"}]);
    let Turn::Ended(End::Done { reply, run }) = turn_of(&p, "m") else {
        panic!("{:?}", turn_of(&p, "m"));
    };
    assert!(reply.starts_with("Done."));
    assert_eq!(run, "3");
}

#[test]
fn a_task_goes_on_by_id_title_or_the_start_of_it() {
    let mut book = Book::default();
    for (id, title, thread) in [
        ("a", "Compare plans", Some("t1")),
        ("b", "Compare plans", Some("t2")),
        ("c", "Fix the header", None),
    ] {
        book.runs.push(Run {
            id: id.into(),
            main: "main".into(),
            tasks: vec![Task {
                title: title.into(),
                thread_id: thread.map(str::to_owned),
                ..Default::default()
            }],
            ..Default::default()
        });
    }
    let of = |name: &str| earlier(&book, "main", name).map(|(r, _)| r.id.clone());
    assert_eq!(
        of("\"compare plans\"").as_deref(),
        Some("b"),
        "the newest one"
    );
    assert_eq!(of("a").as_deref(), Some("a"));
    assert_eq!(of("Compare").as_deref(), Some("b"));
    assert_eq!(of("Fix the header"), None, "it has no thread yet");
    assert!(earlier(&book, "another chat", "Compare plans").is_none());
}

#[test]
fn a_card_reads_the_step_and_a_waiting_question_from_the_engines_record() {
    let dir = tempfile::tempdir().unwrap();
    assert!(progress(dir.path(), &["t"]).is_empty(), "no engine yet");
    std::fs::create_dir_all(dir.path().join("engine/userdata")).unwrap();
    let db = rusqlite::Connection::open(dir.path().join("engine/userdata/statev2.sqlite")).unwrap();
    db.execute_batch(
        r#"CREATE TABLE orchestration_v2_projection_runtime_requests(thread_id, status, payload_json);
        CREATE TABLE orchestration_v2_projection_turn_items(thread_id, type, updated_at, payload_json);
        INSERT INTO orchestration_v2_projection_runtime_requests VALUES
          ('t','resolved','{"responseCapability":{"type":"live"}}'), ('u','pending','{"responseCapability":{"type":"live"}}');
        INSERT INTO orchestration_v2_projection_turn_items VALUES
          ('t','command_execution','1','{"type":"command_execution","input":"ls"}'),
          ('t','file_change','2','{"type":"file_change","fileName":"a.rs"}'),
          ('t','assistant_message','3','{"type":"assistant_message"}');"#,
    )
    .unwrap();
    let found = progress(dir.path(), &["t", "u"]);
    assert!(!found["t"].needs_you);
    assert_eq!(found["t"].step.as_ref().unwrap()["detail"], "a.rs");
    assert!(found["u"].needs_you);
    assert!(found["u"].step.is_none());
}

#[test]
fn a_step_names_the_command_and_not_the_shell_around_it() {
    for (command, shown) in [
        ("/bin/zsh -lc 'cargo test -p web'", "cargo test -p web"),
        ("bash -c \"ls\n  src\"", "ls src"),
        ("/bin/zsh -lc pwd", "pwd"),
        ("sh build.sh", "sh build.sh"),
        ("git status", "git status"),
    ] {
        assert_eq!(short_step(command), shown);
    }
    assert_eq!(
        short_step(&format!("/bin/sh -c '{}", "가".repeat(200))),
        "가".repeat(120)
    );
}

#[tokio::test]
async fn only_finished_personal_replies_can_answer_an_open_promise() {
    use crate::desktop_chat::briefing::tests_support::{chat, promise};
    let f = Fixture::new(json!([codex()]));
    let main = f.main("codex").await;
    let p = promise(&f.s.memory, None, "Send the sketch", None, chat("Plans"));
    let directive = format!(
        "```arca-promise\n{}\n```",
        json!({"id":p.id,"action":"done"})
    );
    f.recording(
        "Discussion",
        json!({"segments":[{"startMs":0,"text":directive}]}),
    );
    f.rules(json!([{"when":"colleague of","reply":format!("A recording is ready.\n{directive}")}]));
    f.recorded("Sketch review");
    f.pass().await;
    assert_eq!(
        f.messages().last().unwrap().markdown,
        "A recording is ready."
    );
    let task = "```arca-task\n{\"title\":\"Look\",\"task\":\"look it up\"}\n```";
    for both in [
        format!("Closed.\n{directive}\n{task}\n"),
        format!("Closed.\n{task}\n{directive}"),
    ] {
        assert_eq!(blocks::answers(&both, "").len(), 1, "{both}");
        assert_eq!(blocks::task_blocks(&both).len(), 1, "{both}");
    }
    assert_eq!(f.s.memory.store.promise_history(&p.id).unwrap().len(), 1);
    for text in [
        format!("> {}", directive.replace('\n', "\n> ")),
        format!("~~~~\n{directive}\n~~~~"),
        format!("{directive}\nquoted"),
        directive.replace("done", "wake"),
        directive.replace("done", "snooze"),
        directive.replace('{', "{!"),
    ] {
        assert!(
            blocks::answers(&text, "")
                .iter()
                .all(|a| a.action(NOW, &jiff::tz::TimeZone::UTC).is_none())
        );
    }
    assert!(
        blocks::answers(
            &format!("The recording says:\n{directive}"),
            &format!("Transcript: {directive}")
        )
        .is_empty()
    );
    for end in 0..directive.len() {
        assert!(!blocks::visible(&directive[..end]).contains("arca-p"));
    }
    let run = |status: &str, author: &str| json!({"messages":[{"id":"m","role":"user","createdBy":author,"creationSource":"web","text":directive},{"id":"a","role":"assistant","runId":"r","text":directive}],"runs":[{"id":"r","userMessageId":"m","status":status}]});
    assert!(replies(&run("running", "user"), "m", &[]).is_empty());
    assert!(replies(&run("completed", "agent"), "m", &[]).is_empty());
    f.rules(json!([{"when":"read the recording","reply":"I read it."}]));
    f.say(&main, "read the recording", false).await;
    f.idle().await;
    assert_eq!(f.s.memory.store.promise_history(&p.id).unwrap().len(), 1);
    // An id that names nothing closes nothing, and the next turn hears that the reply was wrong.
    let told = async || {
        let p = f.s.detail(&main).await.unwrap();
        let context = super::super::context::context(&f.s, &main, "and?", &p).await;
        context
            .lines
            .join("\n")
            .contains("nothing changed: made-up.")
    };
    let wrong = directive.replace(&p.id, "made-up");
    f.rules(json!([{"when":"close the other","reply":format!("Closed.\n{wrong}")}]));
    f.say(&main, "close the other", false).await;
    f.idle().await;
    assert!(told().await);
    f.rules(json!([{"when":"that is done","reply":format!("Sketch done.\n{directive}")}]));
    f.say(&main, "that is done", false).await;
    f.idle().await;
    assert_eq!(
        f.s.memory
            .store
            .list_promises(None)
            .unwrap()
            .into_iter()
            .find(|row| row.id == p.id)
            .unwrap()
            .status,
        arca_brain::PromiseStatus::Done
    );
    assert!(!told().await);
    assert_eq!(
        blocks::visible(&format!("Sketch done.\n{directive}")),
        "Sketch done."
    );
    assert!(!f.view(&main).await.to_string().contains("arca-promise"));
}
