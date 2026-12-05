//! Thread management: rename, pin, archive, the archived list, message search and plan mode.
use super::*;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub(super) enum Manage {
    Rename {
        title: String,
    },
    Pin,
    Unpin,
    Archive,
    Unarchive,
    /// The person opened the thread (`opened`), or new work finished on the open one.
    Visit {
        #[serde(default)]
        opened: bool,
    },
    MarkUnread,
    /// Settles the thread; `expected_run` keeps a run that started meanwhile from being hidden.
    Settle {
        #[serde(default, rename = "expectedRunId")]
        expected_run: Option<String>,
    },
    Unsettle {
        #[serde(default, rename = "restoreUnsettledAt")]
        restore: Option<String>,
    },
    Snooze {
        until: String,
    },
    Unsnooze,
    AutoSettle {
        enabled: bool,
    },
    RegenerateTitle,
    PinReorder {
        #[serde(rename = "orderKey")]
        order_key: String,
    },
    ActiveReorder {
        #[serde(rename = "orderKey")]
        order_key: String,
    },
}

pub(super) fn iso_now() -> String {
    time::OffsetDateTime::now_utc()
        .format(&time::format_description::well_known::Rfc3339)
        .unwrap_or_default()
}

fn parse_time(value: &str) -> Result<time::OffsetDateTime> {
    time::OffsetDateTime::parse(value, &time::format_description::well_known::Rfc3339)
        .map(|t| t.to_offset(time::UtcOffset::UTC))
        .map_err(|_| Failure("invalid time"))
}

/// An RFC 3339 time as the engine's ISO date-time, re-formatted so nothing else reaches the command.
fn iso(value: &str) -> Result<String> {
    parse_time(value)?
        .format(&time::format_description::well_known::Rfc3339)
        .map_err(|_| Failure("invalid time"))
}

fn token(value: &str, what: &'static str) -> Result<String> {
    let ok = !value.is_empty()
        && value.len() <= 128
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_:.".contains(&b));
    ok.then(|| value.to_owned()).ok_or(Failure(what))
}

/// The engine command for one sidebar action.
pub(super) fn manage_command(id: &str, action: &Manage) -> Result<Value> {
    let kind = match action {
        Manage::Rename { .. } | Manage::RegenerateTitle => "thread.metadata.update",
        Manage::Pin => "thread.pin",
        Manage::Unpin => "thread.unpin",
        Manage::Archive => "thread.archive",
        Manage::Unarchive => "thread.unarchive",
        Manage::Visit { .. } => "thread.visit",
        Manage::MarkUnread => "thread.mark-unread",
        Manage::Settle { .. } => "thread.settle",
        Manage::Unsettle { .. } => "thread.unsettle",
        Manage::Snooze { .. } => "thread.snooze",
        Manage::Unsnooze => "thread.unsnooze",
        Manage::AutoSettle { .. } => "thread.auto-settle.set",
        Manage::PinReorder { .. } => "thread.pin.reorder",
        Manage::ActiveReorder { .. } => "thread.active.reorder",
    };
    let mut command = json!({"type":kind,"commandId":random_id(),"threadId":id});
    match action {
        Manage::Rename { title } => {
            let title = title.trim();
            if title.is_empty() {
                return Err(Failure("invalid chat title"));
            }
            command["title"] = json!(title.chars().take(80).collect::<String>());
        }
        Manage::RegenerateTitle => command["regenerateTitle"] = json!(true),
        Manage::Visit { opened } => {
            command["visitedAt"] = json!(iso_now());
            if *opened {
                command["opened"] = json!(true);
            }
        }
        Manage::Settle { expected_run } => {
            if let Some(run) = expected_run {
                command["expectedLatestRunId"] = json!(token(run, "invalid run")?);
            }
        }
        Manage::Unsettle { restore } => {
            command["reason"] = json!("user");
            if let Some(at) = restore {
                command["restoreUnsettledAt"] = json!(iso(at)?);
            }
        }
        Manage::Snooze { until } => {
            if parse_time(until)? <= time::OffsetDateTime::now_utc() {
                return Err(Failure("snooze time has passed"));
            }
            command["snoozedUntil"] = json!(iso(until)?);
        }
        Manage::Unsnooze => command["reason"] = json!("user"),
        Manage::AutoSettle { enabled } => command["enabled"] = json!(enabled),
        Manage::PinReorder { order_key } | Manage::ActiveReorder { order_key } => {
            command["orderKey"] = json!(token(order_key, "invalid order")?);
        }
        _ => {}
    }
    Ok(command)
}

/// What the sidebar needs from an engine thread shell beyond a plain row: pending requests, the
/// latest run, read state, settle/snooze state, lineage and where the thread works.
pub(super) fn shell_state(t: &Value) -> Value {
    let updated = t["updatedAt"].as_str();
    let status = t["status"].as_str().unwrap_or("idle");
    let terminal = matches!(
        status,
        "idle" | "completed" | "interrupted" | "failed" | "cancelled" | "rolled_back"
    );
    let latest = t["latestRunId"].as_str().map(|run| {
        let done = t.get("latestRunCompletedAt");
        json!({
            "id":run,
            "status":if status == "idle" { "completed" } else { status },
            "requestedAt":t["latestRunRequestedAt"],
            "startedAt":t["latestRunStartedAt"],
            "completedAt":match done {
                Some(v) => v.clone(),
                None if terminal => json!(updated),
                None => Value::Null,
            },
        })
    });
    let request = t["pendingRuntimeRequest"].as_object().map(|r| {
        json!({"kind":r.get("kind"),"createdAt":r.get("createdAt"),"blocking":r.get("blocking")})
    });
    let pull = [&t["linkedPullRequest"], &t["branchPullRequest"]]
        .into_iter()
        .find(|p| p["number"].is_u64())
        .map(|p| json!({"number":p["number"],"url":p["url"]}));
    json!({
        "pendingRuntimeRequest":request,
        "latestRun":latest,
        "lastVisitedAt":t["lastVisitedAt"],
        "settledOverride":t["settledOverride"],
        "settledAt":t["settledAt"],
        "unsettledAt":t["unsettledAt"],
        "snoozedUntil":t["snoozedUntil"],
        "snoozedAt":t["snoozedAt"],
        "autoSettle":t["autoSettleDisabledAt"].is_null(),
        "hasActionableProposedPlan":t["hasActionableProposedPlan"] == true,
        "lineage":t["lineage"],
        "branch":t["branch"],
        "worktreePath":t["worktreePath"],
        "pullRequest":pull,
        "pinOrderKey":t["pinOrderKey"],
        "activeOrderKey":t["activeOrderKey"],
        "blockedOnThreadWait":t["blockedOnThreadWait"] == true,
    })
}

pub(super) async fn manage(
    State(s): State<App>,
    Path(id): Path<String>,
    Json(action): Json<Manage>,
) -> Result<Response> {
    if briefing::is_reserved(&id) {
        return Ok(readonly_thread());
    }
    s.require_visible(&id)?;
    if !valid_thread_id(&id) {
        return Err(Failure("unknown chat thread"));
    }
    let command = manage_command(&id, &action)?;
    s.rpc()
        .await?
        .unary("orchestration.dispatchCommand", &command)
        .await?;
    let _rows = list(State(s)).await?;
    Ok(Json(Value::Null).into_response())
}

/// Archived threads, newest first as the engine returns them.
pub(super) async fn archived(State(s): State<App>) -> Result<Json<Value>> {
    let v = s
        .rpc()
        .await?
        .unary("orchestration.getArchivedShellSnapshot", &json!({}))
        .await?;
    Ok(Json(json!(shell_rows(
        &v,
        s.memory.memory_thread().as_deref()
    )?)))
}

#[derive(Deserialize)]
pub(super) struct SearchQuery {
    #[serde(default)]
    q: String,
}

/// Message text search through the engine's bounded thread search.
pub(super) async fn search(
    State(s): State<App>,
    axum::extract::Query(q): axum::extract::Query<SearchQuery>,
) -> Result<Json<Value>> {
    let query = q.q.trim().chars().take(200).collect::<String>();
    if query.chars().count() < 2 {
        return Ok(Json(json!([])));
    }
    let rpc = s.rpc().await?;
    let hidden = s.memory.memory_thread();
    Ok(Json(search_threads(&rpc, &query, hidden.as_deref()).await?))
}

pub(super) async fn search_threads(
    rpc: &T3Client,
    query: &str,
    hidden: Option<&str>,
) -> Result<Value> {
    let v = rpc
        .unary(
            "orchestration.searchThreads",
            &json!({"query":query,"limit":50}),
        )
        .await?;
    let rows = v["matches"]
        .as_array()
        .ok_or(Failure("invalid search result"))?
        .iter()
        .filter(|m| m["threadId"].as_str().is_some_and(|id| hidden != Some(id)))
        .map(|m| json!({"threadId":m["threadId"],"snippet":m["snippet"],"source":m["source"]}))
        .collect::<Vec<_>>();
    Ok(json!(rows))
}

/// "default" or "plan" from a turn's selection; absent keeps the thread's mode.
pub(super) fn interaction_mode(sel: &Selection) -> Result<Option<&'static str>> {
    match sel.interaction.as_deref() {
        None => Ok(None),
        Some("default") => Ok(Some("default")),
        Some("plan") => Ok(Some("plan")),
        Some(_) => Err(Failure("invalid interaction mode")),
    }
}

/// Switches the thread to `wanted` before a turn when it runs in another mode.
pub(super) async fn set_interaction(
    rpc: &T3Client,
    id: &str,
    current: &Value,
    wanted: Option<&str>,
) -> Result<()> {
    let Some(mode) = wanted.filter(|m| current.as_str() != Some(m)) else {
        return Ok(());
    };
    rpc.unary(
        "orchestration.dispatchCommand",
        &json!({"type":"thread.interaction-mode.set","commandId":random_id(),"threadId":id,"interactionMode":mode}),
    )
    .await?;
    Ok(())
}

/// The plan a "Run this plan" turn implements; the engine marks it completed.
pub(super) fn plan_ref(id: &str, sel: &Selection) -> Result<Option<Value>> {
    match sel.source_plan.as_deref() {
        None => Ok(None),
        Some(plan)
            if !plan.is_empty()
                && plan.len() <= 128
                && plan
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-_:.".contains(&b)) =>
        {
            Ok(Some(json!({"threadId":id,"planId":plan})))
        }
        Some(_) => Err(Failure("invalid plan")),
    }
}

/// The newest proposed plan the agent is still waiting on. Bounded snapshots keep its body on
/// the turn item instead of the plan artifact.
pub(super) fn active_plan(p: &Value) -> Value {
    let Some(plan) = p["plans"]
        .as_array()
        .into_iter()
        .flatten()
        .rev()
        .find(|x| x["kind"] == "proposed_plan" && x["status"] == "active")
    else {
        return Value::Null;
    };
    let markdown = plan["markdown"]
        .as_str()
        .filter(|m| !m.trim().is_empty())
        .or_else(|| {
            p["turnItems"]
                .as_array()?
                .iter()
                .rev()
                .find(|i| i["type"] == "proposed_plan" && i["planId"] == plan["id"])?["markdown"]
                .as_str()
        });
    match markdown {
        Some(m) if !m.trim().is_empty() => {
            json!({"id":plan["id"],"runId":plan["runId"],"markdown":m})
        }
        _ => Value::Null,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arca_t3::T3Auth;

    #[test]
    fn sidebar_actions_map_to_engine_commands() {
        let cases = [
            (Manage::Pin, "thread.pin"),
            (Manage::Unpin, "thread.unpin"),
            (Manage::Archive, "thread.archive"),
            (Manage::Unarchive, "thread.unarchive"),
        ];
        for (action, kind) in cases {
            let c = manage_command("t", &action).unwrap();
            assert_eq!(c["type"], kind);
            assert_eq!(c["threadId"], "t");
            assert!(c["commandId"].as_str().is_some_and(|v| !v.is_empty()));
            assert!(c.get("title").is_none());
        }
        let rename = manage_command(
            "t",
            &serde_json::from_value(json!({"action":"rename","title":"  Ship it  "})).unwrap(),
        )
        .unwrap();
        assert_eq!(rename["type"], "thread.metadata.update");
        assert_eq!(rename["title"], "Ship it");
        let long = Manage::Rename {
            title: "가".repeat(120),
        };
        assert_eq!(
            manage_command("t", &long).unwrap()["title"]
                .as_str()
                .unwrap()
                .chars()
                .count(),
            80
        );
        assert!(
            manage_command(
                "t",
                &Manage::Rename {
                    title: "   ".into()
                }
            )
            .is_err()
        );
        assert!(serde_json::from_value::<Manage>(json!({"action":"delete"})).is_err());
    }

    #[test]
    fn attention_actions_map_to_engine_commands_and_validate_input() {
        let act = |v: Value| serde_json::from_value::<Manage>(v).unwrap();
        let visit = manage_command("t", &act(json!({"action":"visit","opened":true}))).unwrap();
        assert_eq!(visit["type"], "thread.visit");
        assert_eq!(visit["opened"], true);
        assert!(parse_time(visit["visitedAt"].as_str().unwrap()).is_ok());
        assert_eq!(
            manage_command("t", &act(json!({"action":"mark_unread"}))).unwrap()["type"],
            "thread.mark-unread"
        );
        let settle = manage_command(
            "t",
            &act(json!({"action":"settle","expectedRunId":"run-1"})),
        )
        .unwrap();
        assert_eq!(settle["type"], "thread.settle");
        assert_eq!(settle["expectedLatestRunId"], "run-1");
        assert!(
            manage_command("t", &act(json!({"action":"settle","expectedRunId":"a b"}))).is_err()
        );
        let unsettle = manage_command(
            "t",
            &act(json!({"action":"unsettle","restoreUnsettledAt":"2026-12-03T05:30:00+09:00"})),
        )
        .unwrap();
        assert_eq!(unsettle["reason"], "user");
        assert_eq!(unsettle["restoreUnsettledAt"], "2026-12-02T20:30:00Z");
        let later = (time::OffsetDateTime::now_utc() + time::Duration::hours(2))
            .format(&time::format_description::well_known::Rfc3339)
            .unwrap();
        let snooze = manage_command("t", &act(json!({"action":"snooze","until":later}))).unwrap();
        assert_eq!(snooze["type"], "thread.snooze");
        assert!(snooze["snoozedUntil"].as_str().is_some());
        assert!(
            manage_command(
                "t",
                &act(json!({"action":"snooze","until":"2020-01-01T00:00:00Z"}))
            )
            .is_err()
        );
        assert!(manage_command("t", &act(json!({"action":"snooze","until":"tomorrow"}))).is_err());
        assert_eq!(
            manage_command("t", &act(json!({"action":"unsnooze"}))).unwrap()["reason"],
            "user"
        );
        let auto =
            manage_command("t", &act(json!({"action":"auto_settle","enabled":false}))).unwrap();
        assert_eq!(
            (auto["type"].as_str(), auto["enabled"].as_bool()),
            (Some("thread.auto-settle.set"), Some(false))
        );
        let title = manage_command("t", &act(json!({"action":"regenerate_title"}))).unwrap();
        assert_eq!(
            (title["type"].as_str(), title["regenerateTitle"].as_bool()),
            (Some("thread.metadata.update"), Some(true))
        );
        let reorder =
            manage_command("t", &act(json!({"action":"pin_reorder","orderKey":"a0V"}))).unwrap();
        assert_eq!(
            (reorder["type"].as_str(), reorder["orderKey"].as_str()),
            (Some("thread.pin.reorder"), Some("a0V"))
        );
        assert_eq!(
            manage_command(
                "t",
                &act(json!({"action":"active_reorder","orderKey":"a1"}))
            )
            .unwrap()["type"],
            "thread.active.reorder"
        );
        assert!(
            manage_command(
                "t",
                &act(json!({"action":"active_reorder","orderKey":"a b; rm"}))
            )
            .is_err()
        );
    }

    #[test]
    fn shell_state_keeps_what_the_sidebar_status_needs() {
        let shell = json!({
            "id":"t","status":"failed","latestRunId":"run-9","latestRunCompletedAt":"2026-12-03T01:00:00Z",
            "pendingRuntimeRequest":{"id":"r","kind":"command_approval","createdAt":"2026-12-03T00:59:00Z","blocking":true},
            "lastVisitedAt":"2026-12-03T00:00:00Z","settledOverride":"settled","settledAt":"2026-12-03T02:00:00Z",
            "snoozedUntil":"2026-12-04T00:00:00Z","autoSettleDisabledAt":"2026-12-02T00:00:00Z",
            "hasActionableProposedPlan":true,
            "lineage":{"parentThreadId":"p","relationshipToParent":"subagent","rootThreadId":"p"},
            "branch":"feature","worktreePath":"/tmp/w","linkedPullRequest":{"number":7,"url":"https://example.invalid/7","repository":"a/b","projectId":"p"},
            "pinOrderKey":"a0","updatedAt":"2026-12-03T01:00:00Z"
        });
        let row = shell_state(&shell);
        assert_eq!(row["latestRun"]["status"], "failed");
        assert_eq!(row["latestRun"]["completedAt"], "2026-12-03T01:00:00Z");
        assert_eq!(row["pendingRuntimeRequest"]["kind"], "command_approval");
        assert_eq!(row["lastVisitedAt"], "2026-12-03T00:00:00Z");
        assert_eq!(row["settledOverride"], "settled");
        assert_eq!(row["snoozedUntil"], "2026-12-04T00:00:00Z");
        assert_eq!(row["autoSettle"], false);
        assert_eq!(row["hasActionableProposedPlan"], true);
        assert_eq!(row["lineage"]["relationshipToParent"], "subagent");
        assert_eq!(
            (row["branch"].as_str(), row["worktreePath"].as_str()),
            (Some("feature"), Some("/tmp/w"))
        );
        assert_eq!(
            row["pullRequest"],
            json!({"number":7,"url":"https://example.invalid/7"})
        );
        assert_eq!(row["pinOrderKey"], "a0");
        // An idle shell with a run reads as completed at its last update; none means no run.
        let idle = shell_state(
            &json!({"status":"idle","latestRunId":"r","updatedAt":"2026-12-03T03:00:00Z"}),
        );
        assert_eq!(idle["latestRun"]["status"], "completed");
        assert_eq!(idle["latestRun"]["completedAt"], "2026-12-03T03:00:00Z");
        assert_eq!(idle["autoSettle"], true);
        assert!(shell_state(&json!({"status":"idle"}))["latestRun"].is_null());
    }

    #[test]
    fn plan_selection_validates_mode_and_plan_identity() {
        let sel = |v: Value| serde_json::from_value::<Selection>(v).unwrap();
        assert_eq!(interaction_mode(&sel(json!({}))).unwrap(), None);
        assert_eq!(
            interaction_mode(&sel(json!({"interactionMode":"plan"}))).unwrap(),
            Some("plan")
        );
        assert_eq!(
            interaction_mode(&sel(json!({"interactionMode":"default"}))).unwrap(),
            Some("default")
        );
        assert!(interaction_mode(&sel(json!({"interactionMode":"yolo"}))).is_err());
        assert_eq!(
            plan_ref("t", &sel(json!({"sourcePlanId":"plan-1"}))).unwrap(),
            Some(json!({"threadId":"t","planId":"plan-1"}))
        );
        assert_eq!(plan_ref("t", &sel(json!({}))).unwrap(), None);
        assert!(plan_ref("t", &sel(json!({"sourcePlanId":"a b"}))).is_err());
    }

    #[test]
    fn active_plan_reads_the_artifact_or_its_turn_item() {
        let p = json!({
            "plans":[
                {"id":"old","kind":"proposed_plan","status":"completed","markdown":"# Old","runId":"r0"},
                {"id":"todo","kind":"todo_list","status":"active","steps":[]},
                {"id":"p1","kind":"proposed_plan","status":"active","markdown":"","detailInTurnItem":true,"runId":"r1"}
            ],
            "turnItems":[{"type":"proposed_plan","planId":"p1","markdown":"# Plan\n1. Do it"}]
        });
        assert_eq!(
            active_plan(&p),
            json!({"id":"p1","runId":"r1","markdown":"# Plan\n1. Do it"})
        );
        assert_eq!(
            active_plan(
                &json!({"plans":[{"id":"old","kind":"proposed_plan","status":"completed","markdown":"# Old"}]})
            ),
            Value::Null
        );
        assert_eq!(active_plan(&Value::Null), Value::Null);
    }

    async fn engine() -> (
        super::super::turns::fake_engine::FakeT3Server,
        T3Client,
        super::super::turns::fake_engine::FakeConnection,
    ) {
        let server = super::super::turns::fake_engine::start_fake_server().await;
        let rpc = T3Client::connect(
            server.url.parse().unwrap(),
            T3Auth::Bearer("fixture".into()),
        )
        .await
        .unwrap();
        let conn = server.next_connection().await;
        (server, rpc, conn)
    }

    #[tokio::test]
    async fn plan_toggle_sends_the_interaction_mode_command_only_on_change() {
        let (_server, rpc, conn) = engine().await;
        let task = tokio::spawn(async move {
            set_interaction(&rpc, "chat", &json!("default"), Some("plan"))
                .await
                .unwrap();
            set_interaction(&rpc, "chat", &json!("plan"), Some("plan"))
                .await
                .unwrap();
            set_interaction(&rpc, "chat", &json!("plan"), None)
                .await
                .unwrap();
        });
        let request = conn.next_request().await;
        assert_eq!(request["tag"], "orchestration.dispatchCommand");
        assert_eq!(request["payload"]["type"], "thread.interaction-mode.set");
        assert_eq!(request["payload"]["threadId"], "chat");
        assert_eq!(request["payload"]["interactionMode"], "plan");
        conn.send_exit(request["id"].as_str().unwrap(), json!({"sequence":1}))
            .await;
        task.await.unwrap();
        assert!(
            conn.next_request_within(Duration::from_millis(300))
                .await
                .is_none()
        );
    }

    #[tokio::test]
    async fn search_reads_message_matches_and_hides_the_memory_thread() {
        let (_server, rpc, conn) = engine().await;
        let task = tokio::spawn(async move {
            search_threads(&rpc, "release notes", Some("memory"))
                .await
                .unwrap()
        });
        let request = conn.next_request().await;
        assert_eq!(request["tag"], "orchestration.searchThreads");
        assert_eq!(
            request["payload"],
            json!({"query":"release notes","limit":50})
        );
        conn.send_exit(
            request["id"].as_str().unwrap(),
            json!({"matches":[
                {"threadId":"a","projectId":"p","source":"assistant","snippet":"…the release notes…","messageCreatedAt":null},
                {"threadId":"memory","projectId":"p","source":"user","snippet":"hidden","messageCreatedAt":null}
            ]}),
        )
        .await;
        assert_eq!(
            task.await.unwrap(),
            json!([{"threadId":"a","snippet":"…the release notes…","source":"assistant"}])
        );
    }
}
