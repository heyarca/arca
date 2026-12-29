//! Which way a model writes, and what is left of its answer.
use super::super::fixture::{api_key, codex, grok, own_endpoint};
use super::*;

fn catalog(rows: Value) -> Value {
    json!({ "providers": picker::mark_subscriptions(&rows) })
}

#[test]
fn only_a_subscription_on_codex_or_claude_writes_without_a_thread() {
    let rows = catalog(json!([codex(), own_endpoint(), grok()]));
    let of = |provider: &str, model: &str| way(&rows, Some((provider, model)), None, true);
    assert_eq!(of("codex", "gpt-6.2-sol"), Ok(Way::ToolFree));
    assert_eq!(of("grok", "grok-build"), Ok(Way::Thread));
    // An engine without the call.
    assert_eq!(
        way(&rows, Some(("codex", "gpt-6.2-sol")), None, false),
        Ok(Way::Thread)
    );
    let mut claude = own_endpoint();
    claude["auth"] =
        json!({"status":"authenticated","type":"max","claudeSubscriptionRoute":"subscription"});
    let rows = catalog(json!([claude]));
    assert_eq!(
        way(&rows, Some(("claude", "claude-opus-5-5")), None, true),
        Ok(Way::ToolFree)
    );
}

fn pick(provider: &str, model: &str, billed: bool) -> Picked {
    let pick = json!({"provider":provider,"model":model,"allowMetered":billed});
    serde_json::from_value(pick).unwrap()
}

#[test]
fn a_model_that_bills_by_use_writes_only_once_the_person_picked_exactly_it() {
    let mut beside = codex();
    beside["models"][1]["name"] = json!("GPT-6 Astra · API");
    for (row, provider, model) in [
        (api_key(), "codex", "gpt-6.2-sol"),
        (own_endpoint(), "claude", "claude-opus-5-5"),
        // One beside the models the same provider's subscription covers.
        (beside, "codex", "gpt-6-astra"),
    ] {
        let rows = catalog(json!([row]));
        let with = |pick: Option<&Picked>| way(&rows, Some((provider, model)), pick, true);
        assert_eq!(with(None), Err(Silent::PickModel), "{model}");
        assert_eq!(with(Some(&pick(provider, model, true))), Ok(Way::Billed));
        let other = pick(provider, "another", true);
        assert_eq!(with(Some(&other)), Err(Silent::PickModel));
        // They picked it while a subscription still covered it.
        let covered = pick(provider, model, false);
        assert_eq!(with(Some(&covered)), Err(Silent::PickModel));
    }
    // What the engine saved before it stopped does not say yet how a ChatGPT sign-in is paid for.
    let mut saved = codex();
    saved["auth"] = json!({"status":"authenticated","type":"chatgpt"});
    let rows = catalog(json!([saved]));
    let sol = Some(("codex", "gpt-6.2-sol"));
    assert_eq!(way(&rows, sol, None, true), Err(Silent::Undecided));
    assert_eq!(way(&rows, None, None, true), Err(Silent::Undecided));
    assert_eq!(Silent::Undecided.as_str(), None, "nothing to tell anyone");
}

#[test]
fn a_new_chat_starts_on_the_persons_pick_else_on_a_subscription() {
    let both = catalog(json!([codex(), own_endpoint()]));
    let of = |rows: &Value, pick: Option<&Picked>| {
        let sel = main_chat::first_model(rows, pick)?;
        Ok((sel.subscription_only, sel.permits_metered(), sel.model))
    };
    assert_eq!(of(&both, None), Ok((true, false, None)));
    let opus = pick("claude", "claude-opus-5-5", true);
    let on_opus = Ok((false, true, Some("claude-opus-5-5".to_owned())));
    assert_eq!(of(&both, Some(&opus)), on_opus);
    let billed = catalog(json!([api_key(), own_endpoint()]));
    assert_eq!(of(&billed, None), Err(Silent::PickModel));
    assert_eq!(of(&billed, Some(&opus)), on_opus);
    // It stays with their pick, also when that cannot run and a subscription could.
    let only = catalog(json!([codex()]));
    assert_eq!(of(&only, Some(&opus)), Err(Silent::CannotRun));
    assert_eq!(of(&catalog(json!([])), None), Err(Silent::SignedOut));
}

#[test]
fn it_is_silent_only_when_the_chats_provider_is_signed_out_or_cannot_run() {
    let change = |key: &str, value: Value| {
        let mut p = codex();
        p[key] = value;
        way(
            &catalog(json!([p, own_endpoint()])),
            Some(("codex", "gpt-6.2-sol")),
            None,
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
        way(&rows, Some(("grok", "grok-build")), None, true),
        Err(Silent::CannotRun)
    );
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
