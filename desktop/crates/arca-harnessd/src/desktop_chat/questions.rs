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

#[derive(Deserialize)]
pub(super) struct Answer {
    answers: BTreeMap<String, Value>,
}

pub(super) async fn answer(
    State(s): State<App>,
    Path((thread, request)): Path<(String, String)>,
    Json(input): Json<Answer>,
) -> Result<Json<Value>> {
    s.require_visible(&thread)?;
    let p = s.detail(&thread).await?;
    let rpc = s.rpc().await?;
    respond(&rpc, &thread, &request, &p, input).await?;
    Ok(Json(Value::Null))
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
    if questions.len() != input.answers.len()
        || !questions.iter().all(|q| {
            let Some(value) = q["id"].as_str().and_then(|id| input.answers.get(id)) else {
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
                Value::String(s) => {
                    (offered(value) || q["allowCustomAnswer"] != false)
                        && (!s.trim().is_empty() || q["required"] == false)
                }
                Value::Array(v) => {
                    q["multiSelect"] == true
                        && (!v.is_empty() || q["required"] != true)
                        && v.iter().all(offered)
                }
                _ => false,
            }
        })
    {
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
