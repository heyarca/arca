use super::*;

// Expose the pinned engine's setup operations, never a renderer-chosen RPC tag.
pub(super) async fn action(
    State(s): State<App>,
    Path((id, action)): Path<(String, String)>,
    Json(mut input): Json<Value>,
) -> Result<Json<Value>> {
    let rpc = s.rpc().await?;
    let fields = input
        .as_object_mut()
        .ok_or(Failure("invalid setup request"))?;
    fields.insert("instanceId".into(), json!(id));
    let result = match action.as_str() {
        "refresh" => {
            rpc.unary(
                "server.refreshProviders",
                &json!({"instanceId":id,"fresh":true,"refreshModels":input["models"] == true}),
            )
            .await?;
            Value::Null
        }
        "enable" => {
            let cfg = rpc.unary("server.getConfig", &json!({})).await?;
            let row = cfg["providers"]
                .as_array()
                .and_then(|rows| rows.iter().find(|p| p["instanceId"] == id))
                .ok_or(Failure("unknown provider"))?;
            let mut instance = cfg["settings"]["providerInstances"]
                .get(&id)
                .cloned()
                .unwrap_or_else(|| json!({"driver":row["driver"]}));
            instance["enabled"] = json!(true);
            rpc.unary("server.updateSettings",&json!({"patch":{},"providerInstanceMutation":{"operation":"upsert","instanceId":id,"instance":instance}})).await?;
            Value::Null
        }
        "auth-status" => {
            rpc.first_snapshot("provider.auth.subscribe", &input)
                .await?
        }
        "install-status" => {
            rpc.first_snapshot("provider.install.subscribe", &input)
                .await?
        }
        "sign-in" => rpc.unary("provider.auth.start", &input).await?,
        "respond" => rpc.unary("provider.auth.respond", &input).await?,
        "complete" => rpc.unary("provider.auth.complete", &input).await?,
        "cancel" => rpc.unary("provider.auth.cancel", &input).await?,
        "install" => rpc.unary("provider.install.start", &input).await?,
        _ => return Err(Failure("unknown setup operation")),
    };
    Ok(Json(result))
}
