use super::*;
use std::collections::BTreeMap;

pub(super) fn pending(projection: &Value) -> impl Iterator<Item = &Value> {
    let requests = &projection["runtimeRequests"];
    projection["turnItems"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(move |item| {
            item["type"] == "user_input_request"
                && item["questions"].as_array().is_some_and(|q| !q.is_empty())
                && item["requestId"].is_string()
                && requests.as_array().into_iter().flatten().any(|r| {
                    r["id"] == item["requestId"]
                        && r["kind"] == "user_input"
                        && r["status"] == "pending"
                        && r["responseCapability"]["type"] == "live"
                })
        })
}

/// One answer per question, the same rule the question card applies: a text answer may be empty
/// only when the question says `required: false`; a choice list may be empty unless `required: true`.
fn valid(questions: &[Value], answers: &BTreeMap<String, Value>) -> bool {
    questions.len() == answers.len()
        && questions.iter().all(|q| {
            let Some(value) = q["id"].as_str().and_then(|id| answers.get(id)) else {
                return false;
            };
            let offered = |v: &Value| {
                q["options"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .any(|o| o.get("value").unwrap_or(&o["label"]) == v)
            };
            match value {
                // An empty optional answer is a skip, not a custom answer.
                Value::String(s) if s.trim().is_empty() => q["required"] == false,
                Value::String(_) => offered(value) || q["allowCustomAnswer"] != false,
                Value::Array(v) => {
                    q["multiSelect"] == true
                        && (!v.is_empty() || q["required"] != true)
                        && v.iter().all(offered)
                }
                _ => false,
            }
        })
}

#[cfg(test)]
mod answer_rule_tests {
    use super::*;

    fn answers(pairs: &[(&str, Value)]) -> BTreeMap<String, Value> {
        pairs
            .iter()
            .map(|(k, v)| ((*k).to_owned(), v.clone()))
            .collect()
    }

    #[test]
    fn an_empty_optional_answer_is_accepted_even_without_custom_answers() {
        let fixed = [
            json!({"id":"q","required":false,"allowCustomAnswer":false,"options":[{"label":"A"}]}),
        ];
        assert!(valid(&fixed, &answers(&[("q", json!(""))])));
        assert!(valid(&fixed, &answers(&[("q", json!("A"))])));
        assert!(!valid(&fixed, &answers(&[("q", json!("other"))])));
        let required = [json!({"id":"q","options":[{"label":"A"}]})];
        assert!(!valid(&required, &answers(&[("q", json!("  "))])));
        let multi = [json!({"id":"q","multiSelect":true,"options":[{"label":"A"}]})];
        assert!(valid(&multi, &answers(&[("q", json!([]))])));
        let must = [json!({"id":"q","multiSelect":true,"required":true,"options":[{"label":"A"}]})];
        assert!(!valid(&must, &answers(&[("q", json!([]))])));
        assert!(!valid(&fixed, &answers(&[])));
    }
}

#[derive(Deserialize)]
pub(super) struct Answer {
    answers: BTreeMap<String, Value>,
}

pub(super) async fn answer(
    State(s): State<App>,
    Path((thread, request)): Path<(String, String)>,
    Json(input): Json<Answer>,
) -> Result<Response> {
    if briefing::is_reserved(&thread) {
        return Ok(readonly_thread());
    }
    s.require_visible(&thread)?;
    let p = s.detail(&thread).await?;
    let rpc = s.rpc().await?;
    respond(&rpc, &thread, &request, &p, input).await?;
    Ok(Json(Value::Null).into_response())
}

pub(super) async fn respond(
    rpc: &T3Client,
    thread: &str,
    request: &str,
    p: &Value,
    input: Answer,
) -> Result<()> {
    let item = pending(p)
        .find(|i| i["requestId"] == request)
        .ok_or(Failure("question is no longer pending"))?;
    let questions = item["questions"]
        .as_array()
        .ok_or(Failure("missing questions"))?;
    if !valid(questions, &input.answers) {
        return Err(Failure("invalid answers"));
    }
    rpc.unary(
        "orchestration.dispatchCommand",
        &json!({
            "type":"runtime-request.respond", "commandId":format!("answer-{request}"),
            "threadId":thread,"requestId":request,"answers":input.answers
        }),
    )
    .await?;
    Ok(())
}

/// Sets a pending question aside so the agent goes on without an answer.
pub(super) async fn dismiss(
    State(s): State<App>,
    Path((thread, request)): Path<(String, String)>,
) -> Result<Response> {
    if briefing::is_reserved(&thread) {
        return Ok(readonly_thread());
    }
    s.require_visible(&thread)?;
    let p = s.detail(&thread).await?;
    if !pending(&p).any(|i| i["requestId"] == request) {
        return Err(Failure("question is no longer pending"));
    }
    s.rpc()
        .await?
        .unary(
            "orchestration.dispatchCommand",
            &dismiss_command(&thread, &request),
        )
        .await?;
    Ok(Json(Value::Null).into_response())
}

fn dismiss_command(thread: &str, request: &str) -> Value {
    json!({"type":"thread.user-input.dismiss","commandId":format!("dismiss-{request}"),"threadId":thread,"requestId":request})
}

#[cfg(test)]
mod dismiss_tests {
    use super::*;

    #[test]
    fn dismissing_is_one_idempotent_command_for_a_pending_question() {
        assert_eq!(
            dismiss_command("t", "q1"),
            json!({"type":"thread.user-input.dismiss","commandId":"dismiss-q1","threadId":"t","requestId":"q1"})
        );
        let p = json!({"runtimeRequests":[{"id":"q1","kind":"user_input","status":"pending","responseCapability":{"type":"live"}}],
            "turnItems":[{"type":"user_input_request","requestId":"q1","questions":[{"id":"a"}]}]});
        assert!(pending(&p).any(|i| i["requestId"] == "q1"));
        let answered = json!({"runtimeRequests":[{"id":"q1","kind":"user_input","status":"resolved","responseCapability":{"type":"live"}}],
            "turnItems":p["turnItems"]});
        assert!(pending(&answered).next().is_none());
    }
}
