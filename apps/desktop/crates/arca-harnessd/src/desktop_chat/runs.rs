//! Run controls around a conversation: fork from a reply, the held queue, force stop. Each maps
//! to one T3 command; ids are checked here before anything reaches the engine.
use super::*;

/// A run or message id as the engine writes them (`run:2`, uuids); never a path or shell text.
pub(super) fn plain_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_:.".contains(&b))
}

fn runs(p: &Value) -> impl Iterator<Item = &Value> {
    p["runs"].as_array().into_iter().flatten()
}

/// What the thread view adds for the run controls: the queue's order and whether it is held, and
/// the run that ignored Stop (T3 `run_interrupt_request.unresponsiveAt`).
pub(super) fn annotate(view: &mut Value, p: &Value) {
    let automatic: std::collections::HashSet<_> = p["messages"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|m| !m["delegatedCompletion"].is_null() || !m["notification"].is_null())
        .filter_map(|m| m["id"].as_str())
        .collect();
    let mut queued: Vec<_> = runs(p)
        .filter(|r| {
            r["status"] == "queued"
                && r["userMessageId"]
                    .as_str()
                    .is_some_and(|m| !automatic.contains(m))
        })
        .collect();
    let key = |r: &Value| {
        (
            r["queuePosition"].as_i64().or(r["ordinal"].as_i64()),
            r["ordinal"].as_i64(),
        )
    };
    queued.sort_by_key(|r| key(r));
    view["queuedRuns"] = json!(
        queued
            .iter()
            .filter_map(|r| r["id"].as_str())
            .collect::<Vec<_>>()
    );
    view["queueHeld"] = json!(runs(p).any(|r| r["status"] == "queued" && r["queueHeld"] == true));
    let items = || p["turnItems"].as_array().into_iter().flatten();
    view["stopUnresponsive"] = active_run(p)
        .and_then(|run| {
            let id = &run["id"];
            let asked = items().any(|i| {
                i["type"] == "run_interrupt_request"
                    && i["runId"] == *id
                    && i["unresponsiveAt"].is_string()
            });
            let ended = items().any(|i| i["type"] == "run_interrupt_result" && i["runId"] == *id);
            (asked && !ended).then(|| id.clone())
        })
        .unwrap_or(Value::Null);
    view["contextUsage"] = context_usage(p);
    view["limitHit"] = limit_hit(p);
}

/// How full the model's context window is, from the thread's active provider thread.
fn context_usage(p: &Value) -> Value {
    let active = &p["thread"]["activeProviderThreadId"];
    let usage = p["providerThreads"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|t| t["id"] == *active)
        .map(|t| &t["contextUsage"]);
    match usage {
        Some(u)
            if u["usedTokens"].as_u64().is_some()
                && u["maxTokens"].as_u64().is_some_and(|m| m > 0) =>
        {
            json!({"usedTokens":u["usedTokens"],"maxTokens":u["maxTokens"],"autoCompact":u["compactsAutomatically"]})
        }
        _ => Value::Null,
    }
}

/// The provider's usage limit that ended the newest run, with when it resets.
fn limit_hit(p: &Value) -> Value {
    let Some(last) = runs(p)
        .filter(|r| r["status"] != "rolled_back")
        .max_by_key(|r| r["ordinal"].as_u64())
    else {
        return Value::Null;
    };
    if !matches!(last["status"].as_str(), Some("failed" | "interrupted")) {
        return Value::Null;
    }
    p["turnItems"]
        .as_array()
        .into_iter()
        .flatten()
        .rev()
        .find(|i| i["type"] == "error" && i["runId"] == last["id"] && i["failure"]["class"] == "usage_limit")
        .map_or(Value::Null, |i| {
            json!({"runId":last["id"],"message":i["failure"]["message"].as_str().map(|m| m.chars().take(400).collect::<String>()),"resetAt":i["failure"]["resetAt"]})
        })
}

pub(super) fn fork_command(source: &str, target: &str, run: &str, title: &str) -> Value {
    json!({"type":"thread.fork","commandId":random_id(),"createdBy":"user","creationSource":"web",
           "sourceThreadId":source,"targetThreadId":target,"sourcePoint":{"type":"run","runId":run},"title":title})
}

#[derive(Deserialize)]
pub(super) struct Fork {
    #[serde(rename = "runId")]
    run: String,
}

/// Copies the conversation up to and including `run` into a new thread.
pub(super) async fn fork(
    State(s): State<App>,
    Path(id): Path<String>,
    Json(input): Json<Fork>,
) -> Result<Response> {
    if briefing::is_reserved(&id) {
        return Ok(readonly_thread());
    }
    s.require_visible(&id)?;
    let p = s.detail(&id).await?;
    if !plain_id(&input.run)
        || !runs(&p).any(|r| r["id"] == input.run && r["status"] == "completed")
    {
        return Err(Failure("only a finished reply can be forked"));
    }
    let title = format!(
        "{} fork",
        p["thread"]["title"].as_str().unwrap_or_default().trim()
    );
    let title: String = title.trim().chars().take(80).collect();
    let target = random_id();
    s.rpc()
        .await?
        .unary(
            "orchestration.dispatchCommand",
            &fork_command(&id, &target, &input.run, &title),
        )
        .await?;
    // The copy is written by the engine; give its projection a moment before the view opens it.
    for _ in 0..25 {
        if s.detail(&target).await.is_ok() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    let _rows = list(State(s)).await?;
    Ok(Json(json!({"id":target})).into_response())
}

/// Starts a held queue again.
pub(super) async fn resume_queue(State(s): State<App>, Path(id): Path<String>) -> Result<Response> {
    if briefing::is_reserved(&id) {
        return Ok(readonly_thread());
    }
    let _turn = s.admit_turn()?;
    s.require_visible(&id)?;
    if !valid_thread_id(&id) {
        return Err(Failure("unknown chat thread"));
    }
    s.rpc()
        .await?
        .unary(
            "orchestration.dispatchCommand",
            &json!({"type":"queue.resume","commandId":random_id(),"threadId":id}),
        )
        .await?;
    Ok(Json(Value::Null).into_response())
}

/// The engine command for "Send now" on a queued message: steer the running turn with it, or
/// start it at once when nothing is running.
pub(super) fn send_now_command(id: &str, queued: &str, active: Option<&Value>) -> Value {
    match active.and_then(|r| r["id"].as_str()) {
        Some(target) => json!({"type":"queued-message.promote-to-steer","commandId":random_id(),
            "threadId":id,"queuedRunId":queued,"targetRunId":target}),
        None => {
            json!({"type":"queued-run.start","commandId":random_id(),"threadId":id,"runId":queued})
        }
    }
}

pub(super) fn reorder_command(id: &str, run: &str, before: Option<&str>) -> Result<Value> {
    if before.is_some_and(|b| !plain_id(b)) {
        return Err(Failure("invalid queue position"));
    }
    Ok(
        json!({"type":"queued-run.reorder","commandId":random_id(),"threadId":id,"runId":run,"beforeRunId":before}),
    )
}

#[derive(Deserialize)]
pub(super) struct ForceStop {
    #[serde(default, rename = "runId")]
    run: Option<String>,
}

/// Ends a turn that ignored Stop and kills the agent's processes (T3 Force stop).
pub(super) async fn force_stop(
    State(s): State<App>,
    Path(id): Path<String>,
    Json(input): Json<ForceStop>,
) -> Result<Response> {
    if briefing::is_reserved(&id) {
        return Ok(readonly_thread());
    }
    s.require_visible(&id)?;
    if !valid_thread_id(&id) || input.run.as_deref().is_some_and(|r| !plain_id(r)) {
        return Err(Failure("unknown chat thread"));
    }
    let mut request = json!({"threadId":id});
    if let Some(run) = input.run {
        request["runId"] = json!(run);
    }
    let result = s
        .rpc()
        .await?
        .unary("orchestration.forceStopThread", &request)
        .await?;
    Ok(Json(
        json!({"outcome":result["outcome"],"sharedWithThreadIds":result["sharedWithThreadIds"]}),
    )
    .into_response())
}

/// The commands that stop one sub-agent: the parent ends the task, and a task that runs as its own
/// thread also has that thread's active run interrupted (T3 does both, the first best-effort).
pub(super) fn stop_subagent_commands(
    parent: &Value,
    child_detail: Option<&Value>,
    child: &str,
) -> Result<Vec<Value>> {
    let agent = parent["subagents"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|a| a["childThreadId"] == child)
        .ok_or(Failure("unknown sub-agent"))?;
    let parent_id = parent["thread"]["id"]
        .as_str()
        .ok_or(Failure("unknown chat thread"))?;
    let mut commands = Vec::new();
    if let (Some(run), Some(id)) = (agent["runId"].as_str(), agent["id"].as_str()) {
        commands.push(json!({"type":"subagent.stop","commandId":random_id(),"threadId":parent_id,"runId":run,"subagentId":id}));
    }
    if let Some(run) = child_detail
        .and_then(active_run)
        .and_then(|r| r["id"].as_str())
    {
        commands.push(
            json!({"type":"run.interrupt","commandId":random_id(),"threadId":child,"runId":run}),
        );
    }
    if commands.is_empty() {
        return Err(Failure("that sub-agent is not running"));
    }
    Ok(commands)
}

pub(super) async fn stop_subagent(
    State(s): State<App>,
    Path((id, child)): Path<(String, String)>,
) -> Result<Response> {
    if briefing::is_reserved(&id) {
        return Ok(readonly_thread());
    }
    s.require_visible(&id)?;
    if !valid_thread_id(&child) {
        return Err(Failure("unknown sub-agent"));
    }
    let parent = s.detail(&id).await?;
    let child_detail = s.detail(&child).await.ok();
    let commands = stop_subagent_commands(&parent, child_detail.as_ref(), &child)?;
    let rpc = s.rpc().await?;
    for (i, command) in commands.iter().enumerate() {
        let sent = rpc.unary("orchestration.dispatchCommand", command).await;
        if i + 1 == commands.len() {
            sent?;
        }
    }
    Ok(Json(Value::Null).into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn queue_order_hold_and_unresponsive_stop_come_from_the_projection() {
        let p = json!({
            "runs":[
                {"id":"r1","status":"running","ordinal":1},
                {"id":"q3","status":"queued","ordinal":4,"userMessageId":"m3","queuePosition":1},
                {"id":"q2","status":"queued","ordinal":3,"userMessageId":"m2","queueHeld":true},
                {"id":"auto","status":"queued","ordinal":5,"userMessageId":"done-note"}],
            "messages":[{"id":"done-note","delegatedCompletion":{"x":1}},{"id":"m2"},{"id":"m3"}],
            "turnItems":[{"type":"run_interrupt_request","runId":"r1","unresponsiveAt":"2026-12-03T10:00:00Z"}]});
        let mut view = json!({});
        annotate(&mut view, &p);
        // q3 was moved to position 1, ahead of q2 (ordinal 3); a delegated completion is not the user's.
        assert_eq!(view["queuedRuns"], json!(["q3", "q2"]));
        assert_eq!(view["queueHeld"], true);
        assert_eq!(view["stopUnresponsive"], "r1");
        let mut answered = p.clone();
        answered["turnItems"]
            .as_array_mut()
            .unwrap()
            .push(json!({"type":"run_interrupt_result","runId":"r1"}));
        annotate(&mut view, &answered);
        assert_eq!(view["stopUnresponsive"], Value::Null);
    }

    #[test]
    fn context_meter_and_limit_banner_read_the_active_thread_and_newest_run() {
        let p = json!({
            "thread":{"activeProviderThreadId":"pt2"},
            "providerThreads":[
                {"id":"pt1","contextUsage":{"usedTokens":1,"maxTokens":10}},
                {"id":"pt2","contextUsage":{"usedTokens":60000,"maxTokens":200000,"compactsAutomatically":true}}],
            "runs":[{"id":"r1","status":"failed","ordinal":1},{"id":"r2","status":"failed","ordinal":2}],
            "turnItems":[
                {"type":"error","runId":"r1","failure":{"class":"usage_limit","message":"old"}},
                {"type":"error","runId":"r2","failure":{"class":"usage_limit","message":"Weekly limit reached","resetAt":"2026-12-04T09:00:00Z"}}]});
        let mut view = json!({});
        annotate(&mut view, &p);
        assert_eq!(
            view["contextUsage"],
            json!({"usedTokens":60000,"maxTokens":200000,"autoCompact":true})
        );
        assert_eq!(
            view["limitHit"],
            json!({"runId":"r2","message":"Weekly limit reached","resetAt":"2026-12-04T09:00:00Z"})
        );
        // A later run that did not fail clears the banner; a provider error is not a usage limit.
        let mut later = p.clone();
        later["runs"]
            .as_array_mut()
            .unwrap()
            .push(json!({"id":"r3","status":"completed","ordinal":3}));
        annotate(&mut view, &later);
        assert_eq!(view["limitHit"], Value::Null);
        let mut other = p.clone();
        other["turnItems"][1]["failure"]["class"] = json!("provider_error");
        annotate(&mut view, &other);
        assert_eq!(view["limitHit"], Value::Null);
        assert_eq!(
            context_usage(
                &json!({"thread":{"activeProviderThreadId":"x"},"providerThreads":[{"id":"x","contextUsage":{"usedTokens":5}}]})
            ),
            Value::Null
        );
    }

    #[test]
    fn send_now_steers_a_running_turn_or_starts_the_queued_one() {
        let steer = send_now_command("t", "q1", Some(&json!({"id":"r1"})));
        assert_eq!(steer["type"], "queued-message.promote-to-steer");
        assert_eq!(
            (steer["queuedRunId"].as_str(), steer["targetRunId"].as_str()),
            (Some("q1"), Some("r1"))
        );
        let start = send_now_command("t", "q1", None);
        assert_eq!(
            (start["type"].as_str(), start["runId"].as_str()),
            (Some("queued-run.start"), Some("q1"))
        );
    }

    #[test]
    fn reorder_and_fork_carry_only_plain_ids() {
        let to_end = reorder_command("t", "q1", None).unwrap();
        assert_eq!(to_end["beforeRunId"], Value::Null);
        assert_eq!(
            reorder_command("t", "q1", Some("q2")).unwrap()["beforeRunId"],
            "q2"
        );
        assert!(reorder_command("t", "q1", Some("q2; rm")).is_err());
        assert!(
            plain_id("run:2")
                && plain_id("0b3e8f0c-6a4f")
                && !plain_id("")
                && !plain_id("a b")
                && !plain_id("../x")
        );
        let fork = fork_command("src", "dst", "r1", "Plan fork");
        assert_eq!(fork["sourcePoint"], json!({"type":"run","runId":"r1"}));
        assert_eq!(
            (fork["createdBy"].as_str(), fork["creationSource"].as_str()),
            (Some("user"), Some("web"))
        );
    }

    #[test]
    fn stopping_a_sub_agent_ends_the_task_and_interrupts_its_own_thread() {
        let child = "c".repeat(64);
        let parent = json!({"thread":{"id":"p"},"subagents":[{"id":"node-1","runId":"r1","childThreadId":child}]});
        let busy = json!({"runs":[{"id":"cr","status":"running"}]});
        let commands = stop_subagent_commands(&parent, Some(&busy), &child).unwrap();
        assert_eq!(commands.len(), 2);
        assert_eq!(
            (
                commands[0]["type"].as_str(),
                commands[0]["subagentId"].as_str(),
                commands[0]["threadId"].as_str()
            ),
            (Some("subagent.stop"), Some("node-1"), Some("p"))
        );
        assert_eq!(
            (
                commands[1]["type"].as_str(),
                commands[1]["runId"].as_str(),
                commands[1]["threadId"].as_str()
            ),
            (Some("run.interrupt"), Some("cr"), Some(child.as_str()))
        );
        // Only a sub-agent this thread started can be stopped from it.
        assert!(stop_subagent_commands(&parent, None, &"d".repeat(64)).is_err());
        let idle = json!({"thread":{"id":"p"},"subagents":[{"id":"n","runId":null,"childThreadId":child}]});
        assert!(stop_subagent_commands(&idle, Some(&json!({"runs":[]})), &child).is_err());
    }
}
