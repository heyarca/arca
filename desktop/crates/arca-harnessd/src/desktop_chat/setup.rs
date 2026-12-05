use super::*;

// Expose the pinned engine's setup operations, never a renderer-chosen RPC tag.
pub(super) async fn action(
    State(s): State<App>,
    Path((id, action)): Path<(String, String)>,
    Json(mut input): Json<Value>,
) -> admin::R {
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
        "enable" | "disable" => {
            set_enabled(&rpc, &id, action == "enable").await?;
            Value::Null
        }
        // Forget this instance's sign-in (T3's "Sign out"); the CLI itself stays installed.
        "logout" => {
            rpc.unary("provider.auth.logout", &json!({"instanceId":id}))
                .await?
        }
        // Drop one saved account of a provider that keeps several.
        "remove-method" => {
            let method = input["methodId"]
                .as_str()
                .filter(|m| !m.is_empty() && m.len() <= 128)
                .ok_or(admin::Fail::Bad("invalid account"))?;
            rpc.unary(
                "provider.auth.removeMethod",
                &json!({"instanceId":id,"methodId":method}),
            )
            .await?
        }
        // Asks the engine to update the CLI through the way it was installed.
        "update" => {
            let driver = provider_driver(&rpc, &id).await?;
            rpc.unary(
                "server.updateProvider",
                &json!({"provider":driver,"instanceId":id}),
            )
            .await?;
            Value::Null
        }
        // Takes down an account added in Settings; the built-in account of each driver stays.
        "remove-instance" => {
            admin::remove_instance(&rpc, &id).await?;
            Value::Null
        }
        // Removes a CLI the engine installed itself; a CLI installed by hand is left alone.
        "uninstall" => {
            rpc.unary("provider.install.remove", &json!({"instanceId":id}))
                .await?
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
        _ => return Err(admin::Fail::Bad("unknown setup operation")),
    };
    Ok(Json(result))
}

async fn provider_driver(rpc: &T3Client, id: &str) -> Result<Value> {
    let cfg = rpc.unary("server.getConfig", &json!({})).await?;
    cfg["providers"]
        .as_array()
        .and_then(|rows| rows.iter().find(|p| p["instanceId"] == id))
        .map(|row| row["driver"].clone())
        .ok_or(Failure("unknown provider"))
}

/// Turns one provider instance on or off, keeping the rest of its saved settings.
async fn set_enabled(rpc: &T3Client, id: &str, enabled: bool) -> Result<()> {
    let cfg = rpc.unary("server.getConfig", &json!({})).await?;
    let row = cfg["providers"]
        .as_array()
        .and_then(|rows| rows.iter().find(|p| p["instanceId"] == id))
        .ok_or(Failure("unknown provider"))?;
    let mut instance = cfg["settings"]["providerInstances"]
        .get(id)
        .cloned()
        .unwrap_or_else(|| json!({"driver":row["driver"]}));
    instance["enabled"] = json!(enabled);
    rpc.unary("server.updateSettings",&json!({"patch":{},"providerInstanceMutation":{"operation":"upsert","instanceId":id,"instance":instance}})).await?;
    Ok(())
}


/// Import saved connections through the engine so credentials enter its secret store.
pub(super) async fn import_t3(State(s): State<App>) -> Result<Json<Value>> {
    static IMPORT_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());
    let _guard = IMPORT_LOCK.lock().await;
    let home = std::env::home_dir().ok_or(Failure("missing user home"))?;
    let settings: Value =
        serde_json::from_slice(&std::fs::read(home.join(".t3/userdata/settings.json"))?)
            .map_err(|_| Failure("invalid T3 settings"))?;
    let rows = settings["providerInstances"]
        .as_object()
        .ok_or(Failure("T3 has no saved provider connections"))?;
    let rpc = s.rpc().await?;
    let cfg = rpc.unary("server.getConfig", &json!({})).await?;
    let mut existing = cfg["settings"]["providerInstances"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    let path = s.state.join("t3-provider-imports.json");
    let mut mapping: Value = if path.exists() {
        serde_json::from_slice(&std::fs::read(&path)?)
            .map_err(|_| Failure("invalid imported connection map"))?
    } else {
        json!({})
    };
    if !mapping.as_object().is_some_and(|entries| {
        entries.values().all(|value| {
            value.as_str().is_some_and(|id| {
                id.starts_with("t3-")
                    && id.len() <= 64
                    && id
                        .bytes()
                        .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
            })
        })
    }) {
        return Err(Failure("invalid imported connection map"));
    }
    let secrets = home.join(".t3/userdata/secrets");
    let mut attention = Vec::new();
    let mut jobs = Vec::new();
    for (source_id, row) in rows {
        if source_id.is_empty()
            || source_id.len() > 64
            || !source_id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
        {
            return Err(Failure("invalid T3 connection id"));
        }
        let mut instance = row.clone();
        if !instance["driver"].is_string() {
            continue;
        }
        if let Err(reason) = prepare_instance(&mut instance, &secrets, source_id) {
            attention.push(json!({"name":source_id,"reason":reason.0}));
            continue;
        }
        if instance["config"]["setupMode"] == "managed" && instance["driver"] == "codex" {
            attention.push(json!({"name":source_id,"reason":"signIn"}));
        }
        let id = imported_id(source_id, &mut mapping, &Value::Object(existing.clone()));
        existing.insert(id.clone(), instance.clone());
        jobs.push((id, instance));
    }
    // Reserve ids before mutating the engine so partial failures are safe to retry.
    write_import_map(&path, &mapping)?;
    let mut imported = Vec::new();
    for (id, instance) in jobs {
        rpc.unary(
            "server.updateSettings",
            &json!({"patch":{},"providerInstanceMutation":{
                "operation":"upsert","instanceId":id,"instance":instance
            }}),
        )
        .await?;
        imported.push(id);
    }
    rpc.unary("server.refreshProviders", &json!({"fresh":true}))
        .await?;
    Ok(Json(json!({"imported":imported,"attention":attention})))
}

fn prepare_instance(
    instance: &mut Value,
    secrets: &std::path::Path,
    source_id: &str,
) -> Result<()> {
    if let Some(vars) = instance
        .get_mut("environment")
        .and_then(Value::as_array_mut)
    {
        for variable in vars {
            if variable.get("secret").is_some() || variable["value"].is_object() {
                return Err(Failure(
                    "Connect the referenced T3 secret provider before importing",
                ));
            }
            if variable["valueRedacted"] == true {
                let name = variable["name"]
                    .as_str()
                    .ok_or(Failure("invalid T3 connection environment"))?;
                let secret = secrets.to_owned().join(format!(
                    "provider-env-{}-{}.bin",
                    encode(source_id),
                    encode(name)
                ));
                let value = std::fs::read_to_string(secret)
                    .map_err(|_| Failure("T3 connection credential is unavailable"))?;
                variable["value"] = json!(value);
                variable.as_object_mut().unwrap().remove("valueRedacted");
            }
        }
    }
    let driver = instance["driver"].as_str().unwrap().to_owned();
    if let Some(config) = instance.get_mut("config") {
        restore_config(config, secrets, source_id, &driver, None)?;
    }
    Ok(())
}

fn encode(text: &str) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(text)
}

fn restore_config(
    value: &mut Value,
    secrets: &std::path::Path,
    id: &str,
    driver: &str,
    field: Option<&str>,
) -> Result<()> {
    if let Some(object) = value.as_object_mut() {
        if object.contains_key("provider") && object.contains_key("reference") {
            return Err(Failure(
                "Connect the referenced T3 secret provider before importing",
            ));
        }
        for (key, child) in object {
            if child == "••••••" {
                let slot = match field {
                    Some(field) => {
                        format!("{}-{}", encode(field), encode(&key.trim().to_lowercase()))
                    }
                    None => encode(key),
                };
                let path = secrets.join(format!(
                    "provider-config-{}-{}-{slot}.bin",
                    encode(id),
                    encode(driver)
                ));
                *child = json!(
                    std::fs::read_to_string(path)
                        .map_err(|_| Failure("T3 connection credential is unavailable"))?
                );
            } else {
                restore_config(child, secrets, id, driver, Some(key))?;
            }
        }
    }
    Ok(())
}

fn imported_id(source: &str, mapping: &mut Value, existing: &Value) -> String {
    if let Some(id) = mapping[source].as_str() {
        return id.to_owned();
    }
    use sha2::{Digest, Sha256};
    let digest = format!("{:x}", Sha256::digest(source.as_bytes()));
    let base = format!(
        "t3-{}-{}",
        source.chars().take(43).collect::<String>(),
        &digest[..8]
    );
    let mut id = base.clone();
    let mut suffix = 2;
    while existing.get(&id).is_some() {
        id = format!("{base}-{suffix}");
        suffix += 1;
    }
    mapping[source] = json!(id);
    id
}

fn write_import_map(path: &std::path::Path, mapping: &Value) -> Result<()> {
    use std::io::Write;
    use std::os::unix::fs::PermissionsExt;
    let mut file = tempfile::NamedTempFile::new_in(path.parent().unwrap())?;
    std::fs::set_permissions(file.path(), std::fs::Permissions::from_mode(0o600))?;
    serde_json::to_writer(&mut file, mapping)
        .map_err(|_| Failure("invalid imported connection map"))?;
    file.flush()?;
    file.persist(path)
        .map_err(|_| Failure("could not save imported connections"))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn restores_redacted_config_without_changing_public_fields() {
        let dir = tempfile::tempdir().unwrap();
        let name = format!(
            "provider-config-{}-{}-{}.bin",
            encode("work"),
            encode("driver"),
            encode("apiKey")
        );
        std::fs::write(dir.path().join(name), "fixture-only-secret").unwrap();
        let mut config = json!({"apiKey":"••••••", "binaryPath":"/usr/local/bin/provider"});
        restore_config(&mut config, dir.path(), "work", "driver", None).unwrap();
        assert_eq!(config["apiKey"], "fixture-only-secret");
        assert_eq!(config["binaryPath"], "/usr/local/bin/provider");
        assert!(
            restore_config(
                &mut json!({"apiKey":"••••••"}),
                dir.path(),
                "missing",
                "driver",
                None
            )
            .is_err()
        );
        assert!(
            restore_config(
                &mut json!({"apiKey":{"provider":"vault", "reference":"key"}}),
                dir.path(),
                "work",
                "driver",
                None
            )
            .is_err()
        );
    }

    #[test]
    fn imported_ids_preserve_existing_instances_and_survive_retries() {
        let mut mapping = json!({});
        let id = imported_id(
            "claude-max",
            &mut mapping,
            &json!({"claude-max":{"driver":"claudeAgent"}}),
        );
        assert!(id.starts_with("t3-claude-max-"));
        assert_eq!(
            imported_id("claude-max", &mut mapping, &json!({id.clone():{}})),
            id
        );
        let mut next = json!({});
        assert_ne!(
            imported_id("claude-max", &mut next, &json!({id.clone():{}})),
            id
        );
        assert!(imported_id(&"a".repeat(64), &mut next, &json!({})).len() <= 64);
    }
}
