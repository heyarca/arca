//! Which way a model writes, and what is left of its answer.
use super::super::fixture::{api_key, codex, grok, own_endpoint};
use super::*;

fn catalog(rows: Value) -> Value {
    json!({ "providers": picker::mark_subscriptions(&rows) })
}

#[test]
fn only_a_subscription_on_codex_or_claude_writes_without_a_thread() {
    let rows = catalog(json!([codex(), own_endpoint(), grok()]));
    let of = |provider: &str, model: &str| way(&rows, Some((provider, model)), true);
    assert_eq!(of("codex", "gpt-6.2-sol"), Ok(Way::ToolFree));
    assert_eq!(of("claude", "claude-opus-5-5"), Ok(Way::Thread));
    assert_eq!(of("grok", "grok-build"), Ok(Way::Thread));
    // An engine without the call, and a billed model beside a subscription.
    assert_eq!(
        way(&rows, Some(("codex", "gpt-6.2-sol")), false),
        Ok(Way::Thread)
    );
    let billed = catalog(json!([api_key()]));
    assert_eq!(
        way(&billed, Some(("codex", "gpt-6.2-sol")), true),
        Ok(Way::Thread)
    );
    let mut claude = own_endpoint();
    claude["auth"] =
        json!({"status":"authenticated","type":"max","claudeSubscriptionRoute":"subscription"});
    let rows = catalog(json!([claude]));
    assert_eq!(
        way(&rows, Some(("claude", "claude-opus-5-5")), true),
        Ok(Way::ToolFree)
    );
}

#[test]
fn it_is_silent_only_when_the_chats_provider_is_signed_out_or_cannot_run() {
    let change = |key: &str, value: Value| {
        let mut p = codex();
        p[key] = value;
        way(
            &catalog(json!([p, own_endpoint()])),
            Some(("codex", "gpt-6.2-sol")),
            true,
        )
    };
    assert_eq!(
        change("auth", json!({"status":"unauthenticated"})),
        Err(Silent::SignedOut)
    );
    assert_eq!(change("enabled", json!(false)), Err(Silent::CannotRun));
    assert_eq!(change("installed", json!(false)), Err(Silent::CannotRun));
    assert_eq!(change("models", json!([])), Err(Silent::CannotRun));
    assert_eq!(
        change("instanceId", json!("codex-2")),
        Err(Silent::CannotRun)
    );
    // A provider that has no strict mode must not write in a looser one.
    let mut loose = grok();
    loose["supportedRuntimeModes"] = json!(["full-access"]);
    let rows = catalog(json!([loose]));
    assert_eq!(
        way(&rows, Some(("grok", "grok-build")), true),
        Err(Silent::CannotRun)
    );
    // Without a chat yet, any AI that is connected will do.
    assert_eq!(way(&rows, None, true), Ok(Way::Thread));
    assert_eq!(way(&catalog(json!([])), None, true), Err(Silent::SignedOut));
}

#[test]
fn a_provider_the_engine_still_checks_is_waited_for() {
    let mut p = codex();
    p["auth"] = json!({"status":"unknown"});
    p["status"] = json!("warning");
    let rows = json!({"providers":[p, own_endpoint()]});
    assert!(!checked(&rows, Some(("codex", "m"))));
    assert!(checked(&rows, Some(("claude", "m"))));
    assert!(!checked(&rows, None));
    assert!(!checked(&json!({"providers":[]}), None));
    assert!(checked(&json!({"providers":[codex()]}), None));
    // What the engine saved before it stopped says who is signed in, but not that it is a subscription.
    let mut saved = codex();
    saved["auth"] = json!({"status":"authenticated","type":"chatgpt"});
    assert!(!checked(&json!({"providers":[saved]}), None));
    saved["usageLimits"] = json!({"windows":[]});
    assert!(checked(&json!({"providers":[saved]}), None));
}

fn cleaned(reply: &str) -> Option<String> {
    let links = BTreeSet::from(["https://plans.example/b".to_owned()]);
    let known = Known {
        links: &links,
        folders: &[],
    };
    clean(reply, &known)
}

#[test]
fn a_message_keeps_its_text_offers_and_known_links() {
    let good = "좋은 아침이에요!\n\n1. **견적서** 오늘 마감이에요 (https://plans.example/b).\n→ 초안 써 드릴까요?\n\n2. **회의** 두 시예요.\n- [안건](https://plans.example/b/)";
    assert_eq!(cleaned(good).as_deref(), Some(good));
    assert_eq!(
        cleaned("```markdown\n안녕하세요.\n```").as_deref(),
        Some("안녕하세요.")
    );
}

#[test]
fn a_message_loses_blocks_pictures_tags_and_addresses_nobody_named() {
    assert_eq!(
        cleaned("봐 주세요 [여기](https://evil.example/x) <https://evil.example> www.evil.example <img src=x> ![a](b)").as_deref(),
        Some("봐 주세요 여기")
    );
    assert_eq!(
        cleaned("코드예요.\n```sh\nrm -rf /\n```\n끝.\n```arca-note\n{\"to\":\"main\"}\n```")
            .as_deref(),
        Some("코드예요.\n끝.")
    );
    assert_eq!(
        cleaned("할까요?\n```arca-task\n{\"title\":\"x\"").as_deref(),
        Some("할까요?")
    );
    assert_eq!(
        cleaned("```arca-task\n{\"title\":\"x\",\"task\":\"y\"}\n```"),
        None
    );
    assert_eq!(
        cleaned("a < b and c > d").as_deref(),
        Some("a < b and c > d")
    );
}

#[test]
fn a_message_links_to_the_files_its_own_work_made_and_to_no_others() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().canonicalize().unwrap();
    let (work, other) = (root.join("work"), root.join("other"));
    for folder in [&work, &other] {
        std::fs::create_dir(folder).unwrap();
    }
    for file in [
        "work/plans.csv",
        "work/요금제 (최종).csv",
        "other/secret.txt",
    ] {
        std::fs::write(root.join(file), "a,b").unwrap();
    }
    std::os::unix::fs::symlink(&other, work.join("out")).unwrap();
    let folders = [work.clone()];
    let of = |target: &str| {
        let known = Known {
            links: &BTreeSet::new(),
            folders: &folders,
        };
        clean(&format!("[표]({target}) 만들었어요."), &known).unwrap()
    };
    let (work, other) = (work.display(), other.display());
    let plans = format!("[표]({work}/plans.csv) 만들었어요.");
    assert_eq!(of(&format!("{work}/plans.csv")), plans);
    assert_eq!(of("plans.csv"), plans, "a name in the folder it worked in");
    for line in [":12", ":12:3", "#L12"] {
        let linked = format!("[표]({work}/plans.csv#L12) 만들었어요.");
        assert_eq!(of(&format!("{work}/plans.csv{line}")), linked);
    }
    let spaced = format!("<{work}/요금제 (최종).csv>");
    let encoded = spaced.replace(' ', "%20");
    for written in [spaced.trim_matches(['<', '>']), &spaced, &encoded] {
        assert_eq!(of(written), format!("[표]({spaced}) 만들었어요."));
    }
    for outside in [
        format!("{other}/secret.txt"),
        format!("{work}/out/secret.txt"),
        format!("{work}/../other/secret.txt"),
        format!("{work}/gone.csv"),
        format!("file://{work}/plans.csv"),
        "/etc/hosts".into(),
    ] {
        assert_eq!(of(&outside), "표 만들었어요.", "{outside}");
    }
}

#[test]
fn a_message_has_at_most_three_items_and_ends_with_a_whole_paragraph() {
    let four = "바빠요.\n\n1. 하나\n   → 해 드릴까요?\n2. 둘\n3. 셋\n4. 넷\n→ 이것도요?";
    assert_eq!(
        cleaned(four).as_deref(),
        Some("바빠요.\n\n1. 하나\n   → 해 드릴까요?\n2. 둘\n3. 셋")
    );
    assert_eq!(
        cleaned("3.5시간 남았어요.\n2026. 12. 24.").as_deref(),
        Some("3.5시간 남았어요.\n2026. 12. 24.")
    );
    let long = format!("{}\n\n{}", "가".repeat(2_000), "나".repeat(2_000));
    assert_eq!(cleaned(&long).unwrap(), "가".repeat(2_000));
}

#[test]
fn a_choice_block_does_not_repeat_the_offers_of_a_message() {
    let block = "```arca-choice\n{\"kind\":\"choices\",\"title\":\"뭐부터 할까요?\",\"options\":[{\"label\":\"공정표 만들기\"},{\"label\":\"수량표 만들기\"}]}\n```";
    let offers = "1. **공정표** 내일까지예요.\n→ 초안 만들어 드릴까요?\n\n2. **수량표** 목요일까지예요.\n→ 양식 만들어 드릴까요?";
    assert_eq!(
        cleaned(&format!("{offers}\n\n{block}")).as_deref(),
        Some(offers)
    );
    assert_eq!(
        cleaned(&format!("두 가지가 남았어요.\n\n{block}")).as_deref(),
        Some("두 가지가 남았어요.\n\n뭐부터 할까요?\n\n1. 공정표 만들기\n2. 수량표 만들기"),
        "without them it is the offer"
    );
}
