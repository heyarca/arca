//! Thread management: rename, pin, archive, the archived list, message search and plan mode.
use super::*;

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "snake_case")]
pub(super) enum Manage {
    Rename { title: String },
    Pin,
    Unpin,
    Archive,
    Unarchive,
}

/// The engine command for one sidebar action.
pub(super) fn manage_command(id: &str, action: &Manage) -> Result<Value> {
    let kind = match action {
        Manage::Rename { .. } => "thread.metadata.update",
        Manage::Pin => "thread.pin",
        Manage::Unpin => "thread.unpin",
        Manage::Archive => "thread.archive",
        Manage::Unarchive => "thread.unarchive",
    };
    let mut command = json!({"type":kind,"commandId":random_id(),"threadId":id});
    if let Manage::Rename { title } = action {
        let title = title.trim();
        if title.is_empty() {
            return Err(Failure("invalid chat title"));
        }
        command["title"] = json!(title.chars().take(80).collect::<String>());
    }
    Ok(command)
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
