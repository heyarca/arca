//! Approval cards. A tool request that needs the user's yes is shown in the chat and answered
//! by the user; the daemon never answers one on its own. Requests raised by a sub-agent show in
//! the parent thread and are answered in the child thread that owns them.
use super::*;

/// What T3 offers when an `approval_request` item names no options of its own.
const DEFAULT_DECISIONS: [&str; 3] = ["accept", "acceptForSession", "decline"];
const MAX_CHILDREN: usize = 8;

fn clip(v: &Value, max: usize) -> Value {
    v.as_str().map_or(Value::Null, |s| {
        json!(s.chars().take(max).collect::<String>())
    })
}

/// A pending request the user answers with an approval: live, and not one of the kinds T3 handles
/// itself (`dynamic_tool_call`, `auth_refresh`) or shows as a question (`user_input`).
pub(super) fn needs_approval(r: &Value) -> bool {
    r["status"] == "pending"
        && r["responseCapability"]["type"] == "live"
        && !matches!(
            r["kind"].as_str(),
            Some("user_input" | "dynamic_tool_call" | "auth_refresh")
        )
}

/// Requests of one thread projection that wait for the user: pending, answerable now, and not a
/// question (questions have their own card). The `approval_request` turn item adds the wording.
pub(super) fn pending(p: &Value) -> Vec<Value> {
    let items = p["turnItems"].as_array().into_iter().flatten();
    let items: Vec<_> = items.filter(|i| i["type"] == "approval_request").collect();
    p["runtimeRequests"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|r| needs_approval(r) && r["id"].is_string())
        .map(|r| {
            let item = items.iter().find(|i| i["requestId"] == r["id"]);
            let field = |k: &str| item.map_or(&Value::Null, |i| &i[k]);
            json!({
                "requestId": r["id"], "kind": r["kind"], "runId": field("runId"),
                "appName": clip(field("appName"), 200), "prompt": clip(field("prompt"), 4000),
                "reason": clip(field("reason"), 1000), "fullAccessOverride": field("fullAccessOverride"),
                "options": field("options").as_array().map_or(json!([]), |o| json!(o.iter()
                    .map(|o| json!({"decision":o["decision"],"label":clip(&o["label"], 80),"warning":clip(&o["warning"], 400)}))
                    .collect::<Vec<_>>())),
            })
        })
        .collect()
}

/// Sub-agent threads this thread started: id and title, each once.
pub(super) fn children(p: &Value) -> Vec<(String, String)> {
    let mut seen = Vec::new();
    for i in p["turnItems"].as_array().into_iter().flatten() {
        if let Some(child) = i["childThreadId"].as_str().filter(|c| valid_thread_id(c))
            && i["type"] == "subagent"
            && !seen.iter().any(|(c, _)| c == child)
        {
            seen.push((
                child.to_owned(),
                i["title"].as_str().unwrap_or_default().to_owned(),
            ));
        }
    }
    seen
}

/// The cards the thread view shows: its own, then those of sub-agents still working.
pub(super) async fn for_thread(s: &App, p: &Value) -> Vec<Value> {
    let mut rows = pending(p);
    let working = |c: &str| {
        p["turnItems"].as_array().into_iter().flatten().any(|i| {
            i["childThreadId"] == c
                && !matches!(
                    i["status"].as_str(),
                    Some("completed" | "failed" | "cancelled")
                )
        })
    };
    for (child, title) in children(p)
        .into_iter()
        .filter(|(c, _)| working(c))
        .take(MAX_CHILDREN)
    {
        let Ok(detail) = s.detail(&child).await else {
            continue;
        };
        let name = detail["thread"]["title"]
            .as_str()
            .filter(|t| !t.is_empty())
            .unwrap_or(&title);
        for mut row in pending(&detail) {
            row["threadId"] = json!(child);
            row["threadTitle"] = json!(name);
            rows.push(row);
        }
    }
    rows
}

/// A decision the card actually offered.
fn offered(row: &Value, decision: &str) -> bool {
    match row["options"].as_array().filter(|o| !o.is_empty()) {
        Some(options) => options.iter().any(|o| o["decision"] == decision),
        None => DEFAULT_DECISIONS.contains(&decision),
    }
}

pub(super) fn command(thread: &str, request: &str, decision: &str) -> Value {
    // One id per request: a retry after a lost reply cannot answer it twice.
    json!({"type":"runtime-request.respond","commandId":format!("approval-{request}"),
           "threadId":thread,"requestId":request,"decision":decision})
}

#[derive(Deserialize)]
pub(super) struct Respond {
    decision: String,
    /// The sub-agent thread that raised the request; absent for the thread's own.
    #[serde(default, rename = "threadId")]
    thread: Option<String>,
}

pub(super) async fn respond(
    State(s): State<App>,
    Path((id, request)): Path<(String, String)>,
    Json(input): Json<Respond>,
) -> Result<Response> {
    if briefing::is_reserved(&id) {
        return Ok(readonly_thread());
    }
    s.require_visible(&id)?;
    let parent = s.detail(&id).await?;
    let (target, p) = match input.thread {
        None => (id, parent),
        Some(child) if children(&parent).iter().any(|(c, _)| *c == child) => {
            let p = s.detail(&child).await?;
            (child, p)
        }
        Some(_) => return Err(Failure("unknown approval")),
    };
    let row = pending(&p)
        .into_iter()
        .find(|r| r["requestId"] == request)
        .ok_or(Failure("approval is no longer pending"))?;
    if !offered(&row, &input.decision) {
        return Err(Failure("invalid approval decision"));
    }
    s.rpc()
        .await?
        .unary(
            "orchestration.dispatchCommand",
            &command(&target, &request, &input.decision),
        )
        .await?;
    Ok(Json(Value::Null).into_response())
}

/// MCP servers the newest run said need a sign-in (T3 `system_notice.mcpSignIn`), once each.
pub(super) fn mcp_notices(p: &Value) -> Vec<Value> {
    let Some(last) = p["runs"].as_array().and_then(|r| {
        r.iter()
            .filter(|r| r["status"] != "rolled_back")
            .max_by_key(|r| r["ordinal"].as_u64())
    }) else {
        return Vec::new();
    };
    let mut seen: Vec<&str> = Vec::new();
    p["turnItems"]
        .as_array()
        .into_iter()
        .flatten()
        .rev()
        .filter(|i| i["type"] == "system_notice" && i["runId"] == last["id"])
        .filter_map(|i| {
            let server = i["mcpSignIn"]["server"]
                .as_str()
                .filter(|s| !s.is_empty() && s.len() <= 256)?;
            if seen.contains(&server) {
                return None;
            }
            seen.push(server);
            Some(json!({"server":server,"noticeAt":i["updatedAt"]}))
        })
        .take(4)
        .collect()
}

fn mcp_input(p: &Value, thread: &str, server: &str) -> Result<Value> {
    if !mcp_notices(p).iter().any(|n| n["server"] == server) {
        return Err(Failure("no sign-in is waiting for that server"));
    }
    let provider = p["thread"]["activeProviderThreadId"]
        .as_str()
        .ok_or(Failure("this chat has no agent session"))?;
    Ok(json!({"threadId":thread,"providerThreadId":provider,"server":server}))
}

#[derive(Deserialize)]
pub(super) struct McpBody {
    server: String,
    #[serde(default, rename = "callbackUrl")]
    callback_url: Option<String>,
}

/// Starts (`start`) or finishes (`complete`) an MCP server's sign-in. The agent keeps the credential;
/// the daemon only relays the authorization page and the address the browser landed on.
pub(super) async fn mcp_sign_in(
    State(s): State<App>,
    Path((id, step)): Path<(String, String)>,
    Json(body): Json<McpBody>,
) -> Result<Response> {
    if briefing::is_reserved(&id) {
        return Ok(readonly_thread());
    }
    s.require_visible(&id)?;
    let p = s.detail(&id).await?;
    let mut input = mcp_input(&p, &id, &body.server)?;
    let method = match step.as_str() {
        "start" => "provider.mcpSignIn.start",
        "complete" => {
            let url = body
                .callback_url
                .as_deref()
                .map(str::trim)
                .filter(|u| !u.is_empty() && u.len() <= 16_384);
            input["callbackUrl"] = json!(url.ok_or(Failure("invalid sign-in address"))?);
            "provider.mcpSignIn.complete"
        }
        _ => return Err(Failure("unknown sign-in step")),
    };
    let result = s.rpc().await?.unary(method, &input).await?;
    Ok(Json(
        json!({"authorizationUrl":result["authorizationUrl"],"signedInAt":result["signedInAt"]}),
    )
    .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn projection() -> Value {
        json!({
            "runtimeRequests":[
                {"id":"a","kind":"command","status":"pending","responseCapability":{"type":"live"}},
                {"id":"q","kind":"user_input","status":"pending","responseCapability":{"type":"live"}},
                {"id":"old","kind":"command","status":"resolved","responseCapability":{"type":"live"}},
                {"id":"gone","kind":"command","status":"pending","responseCapability":{"type":"not_resumable","reason":"x"}},
                {"id":"bare","kind":"permission","status":"pending","responseCapability":{"type":"live"}}],
            "turnItems":[
                {"type":"approval_request","requestId":"a","runId":"r1","requestKind":"command","prompt":"Run `rm -rf build`?",
                 "appName":"Shell","options":[{"decision":"accept","label":"Allow once"},{"decision":"decline","label":"Decline"}]},
                {"type":"subagent","childThreadId":"c".repeat(64),"title":"Reviewer","status":"running"},
                {"type":"subagent","childThreadId":"c".repeat(64),"title":"dup","status":"running"},
                {"type":"subagent","childThreadId":"not-a-thread","title":"x"}]
        })
    }

    #[test]
    fn only_live_pending_non_question_requests_become_cards() {
        let cards = pending(&projection());
        let ids: Vec<_> = cards
            .iter()
            .map(|c| c["requestId"].as_str().unwrap())
            .collect();
        assert_eq!(ids, ["a", "bare"]);
        assert_eq!(cards[0]["prompt"], "Run `rm -rf build`?");
        assert_eq!(
            cards[0]["options"][1],
            json!({"decision":"decline","label":"Decline","warning":null})
        );
        // A request with no wording still shows, with the default decisions.
        assert_eq!(cards[1]["prompt"], Value::Null);
        assert_eq!(cards[1]["options"], json!([]));
    }

    #[test]
    fn a_decision_must_be_one_the_card_offered() {
        let cards = pending(&projection());
        assert!(offered(&cards[0], "accept") && offered(&cards[0], "decline"));
        assert!(!offered(&cards[0], "acceptForSession") && !offered(&cards[0], "acceptAlways"));
        assert!(offered(&cards[1], "acceptForSession") && !offered(&cards[1], "cancel"));
        assert!(!offered(&cards[1], "yes"));
    }

    #[test]
    fn sub_agent_threads_are_listed_once_and_only_real_ids() {
        assert_eq!(
            children(&projection()),
            [("c".repeat(64), "Reviewer".to_owned())]
        );
    }

    #[test]
    fn the_answer_is_one_idempotent_runtime_request_command() {
        assert_eq!(
            command("t", "a", "accept"),
            json!({"type":"runtime-request.respond","commandId":"approval-a","threadId":"t","requestId":"a","decision":"accept"})
        );
    }

    #[test]
    fn a_sign_in_card_needs_a_notice_from_the_newest_run_for_that_exact_server() {
        let p = json!({
            "thread":{"activeProviderThreadId":"pt"},
            "runs":[{"id":"old","ordinal":1,"status":"completed"},{"id":"new","ordinal":2,"status":"completed"}],
            "turnItems":[
                {"type":"system_notice","runId":"old","mcpSignIn":{"server":"stale"},"updatedAt":"a"},
                {"type":"system_notice","runId":"new","mcpSignIn":{"server":"github"},"updatedAt":"b"},
                {"type":"system_notice","runId":"new","mcpSignIn":{"server":"github"},"updatedAt":"c"},
                {"type":"system_notice","runId":"new","message":"plain"}]});
        assert_eq!(
            mcp_notices(&p),
            vec![json!({"server":"github","noticeAt":"c"})]
        );
        assert_eq!(
            mcp_input(&p, "t", "github").unwrap(),
            json!({"threadId":"t","providerThreadId":"pt","server":"github"})
        );
        assert!(mcp_input(&p, "t", "stale").is_err());
        assert!(mcp_input(&p, "t", "github; rm").is_err());
    }
}

#[cfg(test)]
mod kind_tests {
    use super::*;

    #[test]
    fn engine_handled_requests_are_not_approvals() {
        let r = |kind: &str| json!({"kind":kind,"status":"pending","responseCapability":{"type":"live"}});
        for kind in ["command", "file-change", "permission", "mcp-elicitation"] {
            assert!(needs_approval(&r(kind)), "{kind}");
        }
        for kind in ["user_input", "dynamic_tool_call", "auth_refresh"] {
            assert!(!needs_approval(&r(kind)), "{kind}");
        }
        assert!(!needs_approval(
            &json!({"kind":"command","status":"resolved","responseCapability":{"type":"live"}})
        ));
    }
}
