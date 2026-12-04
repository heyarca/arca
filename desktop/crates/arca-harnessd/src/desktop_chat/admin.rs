//! Settings-side routes over the pinned engine: its settings, diagnostics, usage, storage,
//! provider instances, secrets and project settings. Every RPC payload is built here from
//! validated fields; the renderer never names an RPC or sends one through.
use super::*;

/// A refused or failed settings call. `Bad` is the caller's mistake (400); `Engine` carries the
/// engine's own reason (502) so Settings can say why an update or a removal did not happen.
pub(super) enum Fail {
    Bad(&'static str),
    Engine(String),
    Down(Failure),
}
impl From<Failure> for Fail {
    fn from(f: Failure) -> Self {
        Self::Down(f)
    }
}
impl From<std::io::Error> for Fail {
    fn from(e: std::io::Error) -> Self {
        Self::Down(e.into())
    }
}
impl From<T3Error> for Fail {
    fn from(e: T3Error) -> Self {
        // The engine names its reason in `detail` (setup errors) or `reason`/`message`.
        let reason = e.first_error_payload().and_then(|raw| {
            ["detail", "reason", "message"]
                .iter()
                .find_map(|k| raw[*k].as_str().filter(|s| !s.is_empty()))
                .map(str::to_owned)
        });
        match (e, reason) {
            (T3Error::Rejected { .. }, Some(reason)) => {
                Self::Engine(reason.chars().take(300).collect())
            }
            (T3Error::Rejected { summary, .. }, None) => {
                Self::Engine(summary.chars().take(300).collect())
            }
            (other, _) => Self::Down(other.into()),
        }
    }
}
impl IntoResponse for Fail {
    fn into_response(self) -> Response {
        match self {
            Self::Bad(message) => (
                StatusCode::BAD_REQUEST,
                Json(json!({"code":"badRequest","message":message})),
            )
                .into_response(),
            Self::Engine(message) => {
                eprintln!("Arca settings: engine refused: {message}");
                (
                    StatusCode::BAD_GATEWAY,
                    Json(json!({"code":"engine","message":message})),
                )
                    .into_response()
            }
            Self::Down(f) => f.into_response(),
        }
    }
}
pub(super) type R = std::result::Result<Json<Value>, Fail>;

/// T3 sends Effect `Option` values as `{_tag:"Some",value}` / `{_tag:"None"}`; the UI wants the
/// value or null.
fn plain(v: &Value) -> Value {
    match v {
        Value::Object(o) => match o.get("_tag").and_then(Value::as_str) {
            Some("None") => Value::Null,
            Some("Some") => plain(&o["value"]),
            _ => Value::Object(o.iter().map(|(k, v)| (k.clone(), plain(v))).collect()),
        },
        Value::Array(a) => Value::Array(a.iter().map(plain).collect()),
        other => other.clone(),
    }
}

/// A process command line without the environment the engine's process listing may append
/// (`NAME=value` words): tokens and keys live there. Cut at the first such word.
fn command_line(v: &Value, max: usize) -> Value {
    let Some(text) = v.as_str() else {
        return Value::Null;
    };
    let is_env = |word: &str| {
        word.split_once('=').is_some_and(|(name, _)| {
            !name.is_empty()
                && !name.as_bytes()[0].is_ascii_digit()
                && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_')
        })
    };
    let kept: Vec<&str> = text.split_whitespace().take_while(|w| !is_env(w)).collect();
    json!(kept.join(" ").chars().take(max).collect::<String>())
}

fn short(v: &Value, max: usize) -> Value {
    v.as_str().map_or(Value::Null, |s| {
        json!(s.chars().take(max).collect::<String>())
    })
}

// --- Engine settings -------------------------------------------------------------------------

const RETENTION_DAYS: std::ops::RangeInclusive<i64> = 1..=3650;

/// The engine settings Arca shows and may change, read back in a stable shape.
fn settings_view(st: &Value) -> Value {
    json!({
        "continueThreadsAfterServerUpdate": st["continueThreadsAfterServerUpdate"] == true,
        "keepAwakeWhileAgentsWork": st["keepAwakeWhileAgentsWork"] != false,
        "storageCleanup": st["storageCleanup"],
    })
}

fn days(v: &Value, range: std::ops::RangeInclusive<i64>) -> bool {
    v.is_null() || v.as_i64().is_some_and(|n| range.contains(&n))
}

/// The patch a Settings page may send. Anything else is refused, so a caller cannot reach the
/// secret-bearing or access-widening engine settings through this route.
fn settings_patch(input: &Value) -> std::result::Result<Value, Fail> {
    let fields = input.as_object().ok_or(Fail::Bad("invalid settings"))?;
    let mut patch = serde_json::Map::new();
    for (key, value) in fields {
        let ok = match key.as_str() {
            "continueThreadsAfterServerUpdate" | "keepAwakeWhileAgentsWork" => value.is_boolean(),
            "storageCleanup" => value.as_object().is_some_and(|rules| {
                rules.iter().all(|(k, v)| match k.as_str() {
                    "worktreeKeepWhen" => matches!(
                        v.as_str(),
                        Some("any-local-files" | "uncommitted-changes" | "tracked-changes")
                    ),
                    "worktreeAfterDays" | "browserArtifactsAfterDays" | "logsAfterDays" => {
                        days(v, RETENTION_DAYS)
                    }
                    "worktreeSettledAfterDays" => days(v, 0..=3650),
                    "worktreeOnMerge" | "worktreeOnDelete" | "worktreeUnchanged" => v.is_boolean(),
                    _ => false,
                })
            }),
            _ => false,
        };
        if !ok {
            return Err(Fail::Bad("unsupported setting"));
        }
        patch.insert(key.clone(), value.clone());
    }
    if patch.is_empty() {
        return Err(Fail::Bad("nothing to change"));
    }
    Ok(Value::Object(patch))
}

pub(super) async fn settings(State(s): State<App>) -> R {
    let cfg = s.rpc().await?.unary("server.getConfig", &json!({})).await?;
    Ok(Json(with_arca_settings(
        &s,
        settings_view(&cfg["settings"]),
    )))
}

/// Arca's own chat settings sit beside the engine's: the automatic follow-up on unfinished asks.
fn with_arca_settings(s: &Service, mut view: Value) -> Value {
    view["askFollowUp"] = json!(s.memory.asks.follow_up_enabled());
    view
}

pub(super) async fn update_settings(State(s): State<App>, Json(mut input): Json<Value>) -> R {
    let follow_up = match input.as_object_mut().and_then(|o| o.remove("askFollowUp")) {
        None => None,
        Some(Value::Bool(on)) => Some(on),
        Some(_) => return Err(Fail::Bad("unsupported setting")),
    };
    let engine_fields = input.as_object().is_some_and(|o| !o.is_empty());
    let patch = if engine_fields || follow_up.is_none() {
        Some(settings_patch(&input)?)
    } else {
        None
    };
    if let Some(on) = follow_up {
        s.memory.asks.set_follow_up(on);
    }
    let rpc = s.rpc().await?;
    let next = match patch {
        Some(patch) => {
            rpc.unary("server.updateSettings", &json!({"patch":patch}))
                .await?
        }
        None => rpc.unary("server.getConfig", &json!({})).await?["settings"].clone(),
    };
    Ok(Json(with_arca_settings(&s, settings_view(&next))))
}

// --- Diagnostics -----------------------------------------------------------------------------

/// What Settings shows for "is the app healthy": the Mac's load, the engine's processes and the
/// engine's own failure counts. Command lines are cut because providers receive long launch
/// arguments.
fn diagnostics_view(trace: &Value, process: &Value, host: &Value) -> Value {
    let trace = plain(trace);
    let process = plain(process);
    let mut top: Vec<&Value> = process["processes"]
        .as_array()
        .into_iter()
        .flatten()
        .collect();
    top.sort_by_key(|p| std::cmp::Reverse(p["rssBytes"].as_u64().unwrap_or(0)));
    json!({
        "host": {
            "cpuUtilization": host["cpuUtilization"], "cpuCount": host["cpuCount"],
            "availableMemoryBytes": host["availableMemoryBytes"], "totalMemoryBytes": host["totalMemoryBytes"],
        },
        "processes": {
            "count": process["processCount"], "totalRssBytes": process["totalRssBytes"],
            "totalCpuPercent": process["totalCpuPercent"],
            "top": top.iter().take(8).map(|p| json!({
                "pid": p["pid"], "command": command_line(&p["command"], 120), "cpuPercent": p["cpuPercent"],
                "rssBytes": p["rssBytes"], "elapsed": p["elapsed"],
            })).collect::<Vec<_>>(),
        },
        "trace": {
            "recordCount": trace["recordCount"], "failureCount": trace["failureCount"],
            "slowSpanCount": trace["slowSpanCount"], "interruptionCount": trace["interruptionCount"],
            "error": trace["error"]["message"],
            "failures": trace["commonFailures"].as_array().into_iter().flatten().take(5).map(|f| json!({
                "name": f["name"], "count": f["count"], "cause": short(&f["cause"], 240), "lastSeenAt": f["lastSeenAt"],
            })).collect::<Vec<_>>(),
            "warnings": trace["latestWarningAndErrorLogs"].as_array().into_iter().flatten().take(5).map(|l| json!({
                "level": l["level"], "message": short(&l["message"], 240), "seenAt": l["seenAt"],
            })).collect::<Vec<_>>(),
        },
    })
}

async fn diagnostics_of(rpc: &T3Client) -> Result<Value> {
    let none = json!({});
    let (trace, process, host) = tokio::join!(
        rpc.unary("server.getTraceDiagnostics", &none),
        rpc.unary("server.getProcessDiagnostics", &none),
        rpc.unary("server.getHostResources", &none),
    );
    Ok(diagnostics_view(&trace?, &process?, &host?))
}

pub(super) async fn diagnostics(State(s): State<App>) -> R {
    Ok(Json(diagnostics_of(&s.rpc().await?).await?))
}

// --- Provider instances ----------------------------------------------------------------------

fn slug_ok(v: &str, max: usize) -> bool {
    !v.is_empty()
        && v.len() <= max
        && v.as_bytes()[0].is_ascii_alphabetic()
        && v.bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
}

fn clean(v: &str, max: usize) -> bool {
    v.chars().count() <= max && !v.chars().any(char::is_control)
}

/// A program name (looked up on PATH) or an absolute path.
fn binary_ok(v: &str) -> bool {
    clean(v, 1024) && (v.starts_with('/') || (!v.contains('/') && !v.contains(char::is_whitespace)))
}

/// An absolute folder, or one under the home folder (`~/…`).
fn home_ok(v: &str) -> bool {
    clean(v, 1024) && (v.starts_with('/') || v.starts_with("~/")) && !v.contains("..")
}

/// What Settings shows for one provider instance. Secret environment values never leave the
/// engine: a sensitive variable reads back as an empty value flagged `redacted`.
fn instance_view(id: &str, instance: &Value) -> Value {
    let driver = instance["driver"].as_str().unwrap_or(id);
    let launch = instance["config"]["launchArgs"].as_str().unwrap_or("");
    // Arca adds its reply rule to Codex and Claude; the person edits only what they added.
    let user_args = super::engine::arca_extras(driver, launch)
        .unwrap_or(launch)
        .trim();
    let models: Vec<Value> = instance["config"]["customModels"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|m| m.as_str().or_else(|| m["slug"].as_str()))
        .map(|slug| json!(slug))
        .collect();
    json!({
        "id": id, "driver": driver,
        "displayName": instance["displayName"],
        "enabled": instance["enabled"] != false,
        // A CLI the engine downloaded itself (the only kind it can remove again).
        "managed": instance["config"]["setupMode"] == "managed",
        "binaryPath": instance["config"]["binaryPath"],
        "homePath": instance["config"]["homePath"],
        "shadowHomePath": instance["config"]["shadowHomePath"],
        "launchArgs": user_args,
        "customModels": models,
        "environment": instance["environment"].as_array().into_iter().flatten().map(|v| json!({
            "name": v["name"], "sensitive": v["sensitive"] == true || v["valueRedacted"] == true,
            "redacted": v["valueRedacted"] == true,
            "value": if v["sensitive"] == true || v["valueRedacted"] == true { json!("") } else { v["value"].clone() },
        })).collect::<Vec<_>>(),
    })
}

/// Applies the fields Settings may change to a stored instance and returns the new instance.
/// Everything not named stays as the engine has it, including keys Arca does not know.
fn merge_instance(stored: &Value, input: &Value) -> std::result::Result<Value, Fail> {
    let fields = input
        .as_object()
        .ok_or(Fail::Bad("invalid provider settings"))?;
    let mut next = stored.clone();
    let driver = next["driver"]
        .as_str()
        .ok_or(Fail::Bad("unknown provider"))?
        .to_owned();
    if !next["config"].is_object() {
        next["config"] = json!({});
    }
    let set = |next: &mut Value, key: &str, v: Option<&str>| match v {
        Some(v) => next["config"][key] = json!(v),
        None => {
            next["config"].as_object_mut().map(|c| c.remove(key));
        }
    };
    let text = |v: &Value| -> std::result::Result<Option<String>, Fail> {
        match v {
            Value::Null => Ok(None),
            Value::String(s) if s.trim().is_empty() => Ok(None),
            Value::String(s) => Ok(Some(s.trim().to_owned())),
            _ => Err(Fail::Bad("invalid provider settings")),
        }
    };
    for (key, value) in fields {
        match key.as_str() {
            "displayName" => match text(value)? {
                Some(name) if clean(&name, 64) => next["displayName"] = json!(name),
                Some(_) => return Err(Fail::Bad("invalid name")),
                None => {
                    next.as_object_mut().map(|o| o.remove("displayName"));
                }
            },
            "binaryPath" => match text(value)? {
                Some(v) if binary_ok(&v) => set(&mut next, "binaryPath", Some(&v)),
                Some(_) => return Err(Fail::Bad("invalid program path")),
                None => set(&mut next, "binaryPath", None),
            },
            "homePath" | "shadowHomePath" => match text(value)? {
                Some(v) if home_ok(&v) => set(&mut next, key, Some(&v)),
                Some(_) => return Err(Fail::Bad("invalid folder")),
                None => set(&mut next, key, None),
            },
            "launchArgs" => {
                let user = text(value)?.unwrap_or_default();
                if !clean(&user, 2000) {
                    return Err(Fail::Bad("invalid launch arguments"));
                }
                // Codex and Claude keep Arca's reply rule in front of what the person added.
                let full = if matches!(driver.as_str(), "codex" | "claudeAgent") {
                    format!("{} {user}", super::engine::language_args(&driver))
                        .trim_end()
                        .to_owned()
                } else {
                    user
                };
                set(
                    &mut next,
                    "launchArgs",
                    (!full.is_empty()).then_some(full.as_str()),
                );
            }
            "customModels" => {
                let list = value.as_array().ok_or(Fail::Bad("invalid models"))?;
                if list.len() > 64 {
                    return Err(Fail::Bad("too many models"));
                }
                let old: Vec<Value> = next["config"]["customModels"]
                    .as_array()
                    .cloned()
                    .unwrap_or_default();
                let mut out: Vec<Value> = vec![];
                for slug in list {
                    let slug = slug
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty() && clean(s, 200))
                        .ok_or(Fail::Bad("invalid model id"))?;
                    if out
                        .iter()
                        .any(|m| m.as_str().or_else(|| m["slug"].as_str()) == Some(slug))
                    {
                        continue;
                    }
                    // A model that already has a display name or options keeps them.
                    let kept = old
                        .iter()
                        .find(|m| m["slug"].as_str() == Some(slug))
                        .cloned();
                    out.push(kept.unwrap_or_else(|| json!(slug)));
                }
                next["config"]["customModels"] = json!(out);
            }
            "environment" => next["environment"] = environment(value, &stored["environment"])?,
            _ => return Err(Fail::Bad("unsupported provider setting")),
        }
    }
    Ok(next)
}

/// The variables list as the engine stores it. A saved secret is kept by sending it back
/// redacted and empty; a new secret value is sent once and the engine stores it.
fn environment(input: &Value, stored: &Value) -> std::result::Result<Value, Fail> {
    let list = input.as_array().ok_or(Fail::Bad("invalid environment"))?;
    if list.len() > 64 {
        return Err(Fail::Bad("too many variables"));
    }
    let mut seen = std::collections::HashSet::new();
    let mut out = vec![];
    for v in list {
        let name = v["name"].as_str().map(str::trim).unwrap_or("");
        let ident = !name.is_empty()
            && name.len() <= 128
            && !name.as_bytes()[0].is_ascii_digit()
            && name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_');
        // A variable that redirects the loader would run other code inside the provider.
        if !ident
            || name.starts_with("DYLD_")
            || name.starts_with("LD_")
            || matches!(
                name,
                "NODE_OPTIONS"
                    | "BASH_ENV"
                    | "ENV"
                    | "PATH"
                    | "PYTHONSTARTUP"
                    | "PYTHONPATH"
                    | "PERL5OPT"
                    | "RUBYOPT"
            )
            || !seen.insert(name.to_owned())
        {
            return Err(Fail::Bad("invalid variable name"));
        }
        let sensitive = v["sensitive"] == true;
        if v["redacted"] == true {
            let saved = stored
                .as_array()
                .into_iter()
                .flatten()
                .any(|s| s["name"] == name && s["valueRedacted"] == true);
            if !saved || v["value"].as_str().is_some_and(|s| !s.is_empty()) {
                return Err(Fail::Bad("that saved value is not available"));
            }
            out.push(json!({"name":name,"value":"","sensitive":true,"valueRedacted":true}));
            continue;
        }
        let value = v["value"]
            .as_str()
            .filter(|s| s.chars().count() <= 16_384 && !s.contains('\0'))
            .ok_or(Fail::Bad("invalid variable value"))?;
        out.push(json!({"name":name,"value":value,"sensitive":sensitive}));
    }
    Ok(json!(out))
}

async fn config_of(rpc: &T3Client) -> Result<Value> {
    Ok(rpc.unary("server.getConfig", &json!({})).await?)
}

fn stored_instance(cfg: &Value, id: &str) -> std::result::Result<Value, Fail> {
    if !slug_ok(id, 64) {
        return Err(Fail::Bad("unknown provider"));
    }
    if let Some(stored) = cfg["settings"]["providerInstances"]
        .get(id)
        .filter(|v| v.is_object())
    {
        return Ok(stored.clone());
    }
    cfg["providers"]
        .as_array()
        .and_then(|rows| rows.iter().find(|p| p["instanceId"] == id))
        .map(|row| json!({"driver":row["driver"]}))
        .ok_or(Fail::Bad("unknown provider"))
}

pub(super) async fn instance(State(s): State<App>, Path(id): Path<String>) -> R {
    let cfg = config_of(&s.rpc().await?).await?;
    Ok(Json(instance_view(&id, &stored_instance(&cfg, &id)?)))
}

pub(super) async fn update_instance(
    State(s): State<App>,
    Path(id): Path<String>,
    Json(input): Json<Value>,
) -> R {
    let rpc = s.rpc().await?;
    let cfg = config_of(&rpc).await?;
    let next = merge_instance(&stored_instance(&cfg, &id)?, &input)?;
    let saved = rpc
        .unary("server.updateSettings", &json!({"patch":{},"providerInstanceMutation":{"operation":"upsert","instanceId":id,"instance":next}}))
        .await?;
    Ok(Json(instance_view(
        &id,
        &saved["providerInstances"][id.as_str()],
    )))
}

/// A second account: a new instance of an installed driver with its own login folder.
pub(super) async fn add_instance(State(s): State<App>, Json(input): Json<Value>) -> R {
    let rpc = s.rpc().await?;
    let cfg = config_of(&rpc).await?;
    let driver = input["driver"]
        .as_str()
        .filter(|d| slug_ok(d, 64))
        .ok_or(Fail::Bad("unknown provider"))?;
    if !cfg["providers"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|p| p["driver"] == driver)
    {
        return Err(Fail::Bad("unknown provider"));
    }
    let taken = |id: &str| {
        cfg["providers"]
            .as_array()
            .into_iter()
            .flatten()
            .any(|p| p["instanceId"] == id)
            || cfg["settings"]["providerInstances"].get(id).is_some()
    };
    let id = (2..100)
        .map(|n| format!("{driver}-{n}"))
        .find(|id| !taken(id))
        .ok_or(Fail::Bad("too many accounts"))?;
    let label = input["displayName"]
        .as_str()
        .map(str::trim)
        .filter(|l| !l.is_empty())
        .unwrap_or(&id)
        .to_owned();
    // Codex keeps sign-in separate in a shadow home; Claude uses its own config folder.
    let (key, root) = if driver == "codex" {
        ("shadowHomePath", "~/.codex-arca")
    } else {
        ("homePath", "~/.claude-arca")
    };
    let mut seed = json!({"displayName":label});
    if matches!(driver, "codex" | "claudeAgent") {
        seed[key] = input
            .get("homePath")
            .filter(|v| v.as_str().is_some_and(|s| !s.trim().is_empty()))
            .cloned()
            .unwrap_or_else(|| json!(format!("{root}/{id}")));
        seed["launchArgs"] = json!("");
    }
    let instance = merge_instance(&json!({"driver":driver}), &seed)?;
    let saved = rpc
        .unary("server.updateSettings", &json!({"patch":{},"providerInstanceMutation":{"operation":"create","instanceId":id,"instance":instance}}))
        .await?;
    rpc.unary(
        "server.refreshProviders",
        &json!({"instanceId":id,"fresh":true}),
    )
    .await
    .ok();
    Ok(Json(instance_view(
        &id,
        &saved["providerInstances"][id.as_str()],
    )))
}

/// Removes an account added with `add_instance`. The built-in instance of each driver stays.
pub(super) async fn remove_instance(rpc: &T3Client, id: &str) -> std::result::Result<(), Fail> {
    let cfg = config_of(rpc).await?;
    let stored = stored_instance(&cfg, id)?;
    if stored["driver"] == id {
        return Err(Fail::Bad("the main account cannot be removed"));
    }
    rpc.unary(
        "server.updateSettings",
        &json!({"patch":{},"providerInstanceMutation":{"operation":"remove","instanceId":id}}),
    )
    .await?;
    Ok(())
}

// --- Agent secret requests -------------------------------------------------------------------

/// The secret cards an agent is waiting on in this thread. Only what the card needs: the
/// engine stores the value, the thread never sees it.
pub(super) fn pending_secrets(projection: &Value) -> Value {
    let https = |u: &str| {
        url::Url::parse(u)
            .ok()
            .filter(|u| matches!(u.scheme(), "http" | "https") && u.host().is_some())
            .map(|u| u.to_string())
    };
    json!(
        projection["turnItems"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|i| i["type"] == "secret_request" && i["secretStatus"] == "pending")
            .filter_map(|i| Some(json!({
                "id": i["id"].as_str()?,
                "label": short(&i["label"], 120),
                "reason": short(&i["reason"], 600),
                "url": i["url"].as_str().and_then(https),
                "placeholder": short(&i["placeholder"], 120),
                "fields": i["fields"].as_array().map(|f| f.iter().filter_map(|f| Some(json!({
                    "name": f["name"].as_str()?, "label": short(&f["label"], 120),
                    "placeholder": short(&f["placeholder"], 120), "secret": f["secret"] != false,
                }))).collect::<Vec<_>>()),
            })))
            .collect::<Vec<_>>()
    )
}

fn secret_answer(input: &Value) -> std::result::Result<Value, Fail> {
    let value = |v: &Value| {
        v.as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.chars().count() <= 16_384 && !s.contains('\0'))
            .map(str::to_owned)
    };
    match input["type"].as_str() {
        Some("decline") => Ok(json!({"type":"decline"})),
        Some("save") => {
            if let Some(values) = input["values"].as_object() {
                if values.is_empty() || values.len() > 16 {
                    return Err(Fail::Bad("invalid secret"));
                }
                let mut out = serde_json::Map::new();
                for (name, v) in values {
                    if !slug_ok(name, 128)
                        && !name
                            .bytes()
                            .all(|c| c.is_ascii_alphanumeric() || c == b'_' || c == b'-')
                    {
                        return Err(Fail::Bad("invalid secret"));
                    }
                    out.insert(
                        name.clone(),
                        json!(value(v).ok_or(Fail::Bad("invalid secret"))?),
                    );
                }
                Ok(json!({"type":"save","values":out}))
            } else {
                Ok(
                    json!({"type":"save","secret":value(&input["secret"]).ok_or(Fail::Bad("invalid secret"))?}),
                )
            }
        }
        _ => Err(Fail::Bad("invalid secret")),
    }
}

pub(super) async fn answer_secret(
    State(s): State<App>,
    Path((thread, item)): Path<(String, String)>,
    Json(input): Json<Value>,
) -> R {
    if super::briefing::is_reserved(&thread) || !super::valid_thread_id(&thread) {
        return Err(Fail::Bad("unknown chat thread"));
    }
    if item.is_empty()
        || item.len() > 512
        || !item
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_.:-".contains(&c))
    {
        return Err(Fail::Bad("unknown request"));
    }
    s.require_visible(&thread)?;
    let answer = secret_answer(&input)?;
    s.rpc()
        .await?
        .unary(
            "secrets.answerRequest",
            &json!({"threadId":thread,"turnItemId":item,"answer":answer}),
        )
        .await?;
    Ok(Json(Value::Null))
}

// --- Project settings ------------------------------------------------------------------------

const ICON_COLORS: [&str; 18] = [
    "gray", "red", "orange", "amber", "yellow", "lime", "green", "emerald", "teal", "cyan", "sky",
    "blue", "indigo", "violet", "purple", "fuchsia", "pink", "rose",
];
const SCRIPT_ICONS: [&str; 6] = ["play", "test", "lint", "configure", "build", "debug"];

fn icon(v: &Value) -> std::result::Result<Value, Fail> {
    let bad = Fail::Bad("invalid icon");
    let color = |v: &Value| {
        v.as_str()
            .filter(|c| ICON_COLORS.contains(c))
            .map(str::to_owned)
    };
    match v["kind"].as_str() {
        Some("lucide") => {
            let name = v["name"]
                .as_str()
                .filter(|n| {
                    !n.is_empty()
                        && n.len() <= 64
                        && n.split('-').all(|p| {
                            !p.is_empty()
                                && p.bytes()
                                    .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
                        })
                })
                .ok_or(bad)?;
            let c = color(&v["color"]).ok_or(Fail::Bad("invalid icon"))?;
            Ok(json!({"kind":"lucide","name":name,"color":c}))
        }
        Some("emoji") => {
            let e = v["emoji"]
                .as_str()
                .map(str::trim)
                .filter(|e| !e.is_empty() && clean(e, 32) && !e.contains(char::is_whitespace))
                .ok_or(bad)?;
            Ok(json!({"kind":"emoji","emoji":e}))
        }
        Some("monogram") => {
            let t = v["text"]
                .as_str()
                .map(str::trim)
                .filter(|t| {
                    !t.is_empty() && t.chars().count() <= 4 && t.chars().all(char::is_alphanumeric)
                })
                .ok_or(bad)?;
            let c = color(&v["color"]).ok_or(Fail::Bad("invalid icon"))?;
            Ok(json!({"kind":"monogram","text":t,"color":c}))
        }
        _ => Err(bad),
    }
}

fn scripts(v: &Value) -> std::result::Result<Value, Fail> {
    let list = v
        .as_array()
        .filter(|l| l.len() <= 32)
        .ok_or(Fail::Bad("invalid actions"))?;
    let mut ids = std::collections::HashSet::new();
    let mut out = vec![];
    for s in list {
        let id = s["id"]
            .as_str()
            .filter(|i| {
                !i.is_empty()
                    && i.len() <= 24
                    && i.as_bytes()[0].is_ascii_alphanumeric()
                    && i.bytes()
                        .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == b'-')
            })
            .ok_or(Fail::Bad("invalid action id"))?;
        if !ids.insert(id.to_owned()) {
            return Err(Fail::Bad("invalid action id"));
        }
        let name = s["name"]
            .as_str()
            .map(str::trim)
            .filter(|n| !n.is_empty() && clean(n, 64))
            .ok_or(Fail::Bad("invalid action name"))?;
        // A command runs in the person's own terminal tab: a multi-line script is valid, a NUL is not.
        let command = s["command"]
            .as_str()
            .map(str::trim)
            .filter(|c| !c.is_empty() && c.chars().count() <= 4000 && !c.contains('\0'))
            .ok_or(Fail::Bad("invalid action command"))?;
        let ic = s["icon"]
            .as_str()
            .filter(|i| SCRIPT_ICONS.contains(i))
            .unwrap_or("play");
        let mut row = json!({"id":id,"name":name,"command":command,"icon":ic,"runOnWorktreeCreate":s["runOnWorktreeCreate"] == true});
        if let Some(url) = s["previewUrl"]
            .as_str()
            .map(str::trim)
            .filter(|u| !u.is_empty())
        {
            let ok = url::Url::parse(url)
                .is_ok_and(|u| matches!(u.scheme(), "http" | "https") && u.host().is_some());
            if !ok || url.len() > 512 {
                return Err(Fail::Bad("invalid preview address"));
            }
            row["previewUrl"] = json!(url);
        }
        out.push(row);
    }
    Ok(json!(out))
}

fn model_selection(v: &Value, cfg: &Value) -> std::result::Result<Value, Fail> {
    let bad = Fail::Bad("choose a model of a connected provider");
    let instance = v["instanceId"]
        .as_str()
        .or_else(|| v["provider"].as_str())
        .filter(|i| slug_ok(i, 64))
        .ok_or(Fail::Bad("choose a model of a connected provider"))?;
    let model = v["model"]
        .as_str()
        .filter(|m| !m.is_empty() && clean(m, 200))
        .ok_or(Fail::Bad("choose a model of a connected provider"))?;
    let listed = cfg["providers"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["instanceId"] == instance)
        .is_some_and(|p| {
            p["models"]
                .as_array()
                .into_iter()
                .flatten()
                .any(|m| m["slug"] == model)
        });
    if !listed {
        return Err(bad);
    }
    let mut out = json!({"instanceId":instance,"model":model});
    if let Some(options) = v["options"].as_array().filter(|o| !o.is_empty()) {
        if options.len() > 16 {
            return Err(Fail::Bad("invalid model options"));
        }
        out["options"] = json!(
            options
                .iter()
                .map(|o| {
                    let id = o["id"]
                        .as_str()
                        .filter(|i| slug_ok(i, 64))
                        .ok_or(Fail::Bad("invalid model options"))?;
                    let value = match &o["value"] {
                        Value::Bool(b) => json!(b),
                        Value::String(s) if clean(s, 64) => json!(s),
                        _ => return Err(Fail::Bad("invalid model options")),
                    };
                    Ok(json!({"id":id,"value":value}))
                })
                .collect::<std::result::Result<Vec<_>, Fail>>()?
        );
    }
    Ok(out)
}

fn cleanup_rules(v: &Value) -> std::result::Result<Value, Fail> {
    let patch = settings_patch(&json!({"storageCleanup":v["rules"]}))?;
    let rules = patch["storageCleanup"]
        .as_object()
        .cloned()
        .unwrap_or_default();
    // A project's own rules never touch browser artifacts or logs, which are global.
    if rules.contains_key("browserArtifactsAfterDays") || rules.contains_key("logsAfterDays") {
        return Err(Fail::Bad("unsupported setting"));
    }
    Ok(json!({
        "worktreeKeepWhen": rules.get("worktreeKeepWhen").cloned().unwrap_or(json!("uncommitted-changes")),
        "worktreeAfterDays": rules.get("worktreeAfterDays").cloned().unwrap_or(Value::Null),
        "worktreeSettledAfterDays": rules.get("worktreeSettledAfterDays").cloned().unwrap_or(Value::Null),
        "worktreeOnMerge": rules.get("worktreeOnMerge") == Some(&json!(true)),
        "worktreeOnDelete": rules.get("worktreeOnDelete") == Some(&json!(true)),
        "worktreeUnchanged": rules.get("worktreeUnchanged") == Some(&json!(true)),
    }))
}

fn project_settings_view(p: &Value, cfg: &Value) -> Value {
    let id = p["id"].as_str().unwrap_or_default();
    let cleanup = &cfg["settings"]["projectSettingsOverrides"][id]["worktreeCleanup"];
    let (mode, rules) = match cleanup["mode"].as_str() {
        Some("off") => ("off", Value::Null),
        Some("custom") => ("custom", cleanup["rules"].clone()),
        _ => ("inherit", Value::Null),
    };
    json!({
        "id": id, "title": p["title"], "workspaceRoot": p["workspaceRoot"],
        "defaultModelSelection": p["defaultModelSelection"],
        "defaultThreadEnvMode": p["defaultThreadEnvMode"],
        "autoPull": p["autoPull"] == true,
        "projectIcon": p["projectIcon"],
        // What Run uses: an older settings override wins over the project's own list.
        "scripts": super::terminal::saved_scripts(&cfg["settings"], p).as_array().cloned().unwrap_or_default(),
        "worktreeCleanup": {"mode": mode, "rules": rules},
    })
}

async fn listed_project(s: &Service, id: &str) -> std::result::Result<Value, Fail> {
    let rpc = s.rpc().await?;
    let scratch = rpc.unary("projects.ensureScratch", &json!({})).await?;
    let shell = s.engine().await?.read("/api/orchestration/shell").await?;
    shell["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|p| p["id"] == id && p["id"] != scratch["projectId"] && p["archivedAt"].is_null())
        .cloned()
        .ok_or(Fail::Bad("unknown project"))
}

pub(super) async fn project_settings(State(s): State<App>, Path(id): Path<String>) -> R {
    let p = listed_project(&s, &id).await?;
    let cfg = config_of(&s.rpc().await?).await?;
    Ok(Json(project_settings_view(&p, &cfg)))
}

pub(super) async fn update_project_settings(
    State(s): State<App>,
    Path(id): Path<String>,
    Json(input): Json<Value>,
) -> R {
    listed_project(&s, &id).await?;
    let rpc = s.rpc().await?;
    let cfg = config_of(&rpc).await?;
    let fields = input
        .as_object()
        .ok_or(Fail::Bad("invalid project settings"))?;
    let mut update = json!({"type":"project.update","commandId":random_id(),"projectId":id});
    let mut drop_override = false;
    let mut cleanup: Option<Value> = None;
    for (key, v) in fields {
        match key.as_str() {
            "defaultModelSelection" => {
                update[key.as_str()] = if v.is_null() {
                    Value::Null
                } else {
                    model_selection(v, &cfg)?
                }
            }
            "defaultThreadEnvMode" => {
                update[key.as_str()] = match v.as_str() {
                    None if v.is_null() => Value::Null,
                    Some(m @ ("local" | "worktree")) => json!(m),
                    _ => return Err(Fail::Bad("invalid folder mode")),
                }
            }
            "autoPull" => {
                update[key.as_str()] =
                    json!(v.as_bool().ok_or(Fail::Bad("invalid project settings"))?)
            }
            "projectIcon" => {
                update[key.as_str()] = if v.is_null() { Value::Null } else { icon(v)? }
            }
            "scripts" => {
                update[key.as_str()] = scripts(v)?;
                drop_override = true;
            }
            "worktreeCleanup" => {
                cleanup = Some(match v["mode"].as_str() {
                    Some("inherit") => Value::Null,
                    Some("off") => json!({"mode":"off"}),
                    Some("custom") => json!({"mode":"custom","rules":cleanup_rules(v)?}),
                    _ => return Err(Fail::Bad("invalid cleanup rules")),
                })
            }
            _ => return Err(Fail::Bad("unsupported project setting")),
        }
    }
    if update.as_object().is_some_and(|o| o.len() > 3) {
        rpc.unary("projects.mutate", &update).await?;
        if drop_override {
            drop_script_override(&rpc, &cfg["settings"], &id).await?;
        }
    } else if cleanup.is_none() {
        return Err(Fail::Bad("nothing to change"));
    }
    if let Some(rule) = cleanup {
        // The engine replaces a project's override set, so keep the other overrides in it.
        let mut set = cfg["settings"]["projectSettingsOverrides"][id.as_str()]
            .as_object()
            .cloned()
            .unwrap_or_default();
        if rule.is_null() {
            set.remove("worktreeCleanup");
        } else {
            set.insert("worktreeCleanup".into(), rule);
        }
        let value = if set.is_empty() {
            Value::Null
        } else {
            Value::Object(set)
        };
        rpc.unary(
            "server.updateSettings",
            &json!({"patch":{"projectSettingsOverrides":{id.as_str():value}}}),
        )
        .await?;
    }
    let p = listed_project(&s, &id).await?;
    let cfg = config_of(&rpc).await?;
    Ok(Json(project_settings_view(&p, &cfg)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn effect_options_become_plain_values() {
        let v = json!({"a":{"_tag":"None"},"b":{"_tag":"Some","value":3},"c":[{"_tag":"Some","value":{"d":{"_tag":"None"}}}]});
        assert_eq!(plain(&v), json!({"a":null,"b":3,"c":[{"d":null}]}));
    }

    #[test]
    fn only_listed_settings_with_valid_values_pass() {
        assert_eq!(
            settings_patch(&json!({"continueThreadsAfterServerUpdate":false})).ok(),
            Some(json!({"continueThreadsAfterServerUpdate":false}))
        );
        let bad = [
            json!({}),
            json!({"continueThreadsAfterServerUpdate":"yes"}),
            json!({"defaultRuntimeMode":"full-access"}),
            json!({"cloudSpeechCredentials":{"openai":"k"}}),
            json!({"storageCleanup":{"logsAfterDays":0}}),
            json!({"storageCleanup":{"worktreeKeepWhen":"always"}}),
            json!({"storageCleanup":{"surprise":true}}),
            json!([]),
        ];
        for input in bad {
            assert!(settings_patch(&input).is_err(), "{input}");
        }
        assert!(settings_patch(&json!({"storageCleanup":{"worktreeAfterDays":30,"logsAfterDays":null,"worktreeSettledAfterDays":0,"worktreeOnMerge":true}})).is_ok());
    }

    #[test]
    fn instance_edits_keep_arcas_reply_rule_and_never_echo_secrets() {
        let stored = json!({"driver":"claudeAgent","config":{"launchArgs":super::super::engine::language_args("claudeAgent"),"binaryPath":"claude"},
            "environment":[{"name":"API_TOKEN","value":"","sensitive":true,"valueRedacted":true}]});
        // The person sees only what they added.
        let view = instance_view("claudeAgent", &stored);
        assert_eq!(view["launchArgs"], "");
        assert_eq!(view["environment"][0]["value"], "");
        assert_eq!(view["environment"][0]["redacted"], true);
        // Their arguments go behind the rule; clearing them leaves the rule alone.
        let next = merge_instance(
            &stored,
            &json!({"launchArgs":"--chrome","binaryPath":"/opt/homebrew/bin/claude"}),
        )
        .ok()
        .unwrap();
        let args = next["config"]["launchArgs"].as_str().unwrap();
        assert!(
            args.starts_with("--append-system-prompt \"Reply in the same language")
                && args.ends_with(" --chrome")
        );
        assert_eq!(
            instance_view("claudeAgent", &next)["launchArgs"],
            "--chrome"
        );
        let cleared = merge_instance(&next, &json!({"launchArgs":""}))
            .ok()
            .unwrap();
        assert_eq!(
            cleared["config"]["launchArgs"],
            super::super::engine::language_args("claudeAgent")
        );
        // A driver without the rule keeps plain arguments.
        let plain = merge_instance(&json!({"driver":"cursor"}), &json!({"launchArgs":"--x"}))
            .ok()
            .unwrap();
        assert_eq!(plain["config"]["launchArgs"], "--x");
        // A saved secret stays saved only while it is sent back redacted and empty.
        let kept = merge_instance(&stored, &json!({"environment":[{"name":"API_TOKEN","redacted":true,"sensitive":true,"value":""}]})).ok().unwrap();
        assert_eq!(kept["environment"][0]["valueRedacted"], true);
        assert!(
            merge_instance(
                &stored,
                &json!({"environment":[{"name":"OTHER","redacted":true,"value":""}]})
            )
            .is_err()
        );
        assert!(
            merge_instance(
                &stored,
                &json!({"environment":[{"name":"API_TOKEN","redacted":true,"value":"leak"}]})
            )
            .is_err()
        );
    }

    #[test]
    fn instance_fields_are_checked_at_the_boundary() {
        let stored = json!({"driver":"codex"});
        for bad in [
            json!({"binaryPath":"codex --evil"}),
            json!({"binaryPath":"a/b"}),
            json!({"homePath":"../../etc"}),
            json!({"homePath":"relative/dir"}),
            json!({"shadowHomePath":"/x/../y"}),
            json!({"customModels":[""]}),
            json!({"environment":[{"name":"1BAD","value":"x"}]}),
            json!({"environment":[{"name":"LD_PRELOAD","value":"x"}]}),
            json!({"environment":[{"name":"NODE_OPTIONS","value":"--require /tmp/x.js"}]}),
            json!({"environment":[{"name":"PATH","value":"/tmp"}]}),
            json!({"environment":[{"name":"A","value":"x"},{"name":"A","value":"y"}]}),
            json!({"mystery":1}),
            json!({"displayName":"a\nb"}),
        ] {
            assert!(merge_instance(&stored, &bad).is_err(), "{bad}");
        }
        let ok = merge_instance(&stored, &json!({"binaryPath":"/opt/homebrew/bin/codex","shadowHomePath":"~/.codex-arca/work","customModels":["gpt-x","gpt-x"],"environment":[{"name":"HTTPS_PROXY","value":"http://127.0.0.1:1"}]})).ok().unwrap();
        assert_eq!(ok["config"]["customModels"], json!(["gpt-x"]));
        assert_eq!(ok["environment"][0]["sensitive"], false);
        // A custom model that already has a display name keeps it.
        let named =
            json!({"driver":"codex","config":{"customModels":[{"slug":"gpt-x","name":"Mine"}]}});
        let again = merge_instance(&named, &json!({"customModels":["gpt-x","gpt-y"]}))
            .ok()
            .unwrap();
        assert_eq!(
            again["config"]["customModels"],
            json!([{"slug":"gpt-x","name":"Mine"},"gpt-y"])
        );
    }

    #[test]
    fn secret_cards_show_only_pending_requests_and_safe_links() {
        let p = json!({"turnItems":[
            {"id":"a","type":"secret_request","secretStatus":"pending","label":"Stripe key","reason":"to test","url":"https://dashboard.stripe.com/keys"},
            {"id":"b","type":"secret_request","secretStatus":"saved","label":"old","reason":""},
            {"id":"c","type":"secret_request","secretStatus":"pending","label":"x","reason":"y","url":"javascript:alert(1)",
             "fields":[{"name":"email","label":"Email","secret":false},{"name":"pw","label":"Password"}]},
            {"id":"d","type":"user_input_request"}]});
        let cards = pending_secrets(&p);
        assert_eq!(cards.as_array().unwrap().len(), 2);
        assert_eq!(cards[0]["url"], "https://dashboard.stripe.com/keys");
        assert!(cards[1]["url"].is_null());
        assert_eq!(cards[1]["fields"][0]["secret"], false);
        assert_eq!(cards[1]["fields"][1]["secret"], true);
        assert_eq!(
            secret_answer(&json!({"type":"save","secret":"  sk-123  "})).ok(),
            Some(json!({"type":"save","secret":"sk-123"}))
        );
        assert_eq!(
            secret_answer(&json!({"type":"decline"})).ok(),
            Some(json!({"type":"decline"}))
        );
        for bad in [
            json!({"type":"save","secret":""}),
            json!({"type":"save"}),
            json!({"type":"reference","reference":{}}),
            json!({"type":"save","values":{}}),
            json!({"type":"save","values":{"a b":"x"}}),
        ] {
            assert!(secret_answer(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn project_settings_accept_only_known_shapes() {
        assert!(icon(&json!({"kind":"lucide","name":"git-branch","color":"teal"})).is_ok());
        assert!(icon(&json!({"kind":"monogram","text":"AB","color":"red"})).is_ok());
        assert!(icon(&json!({"kind":"emoji","emoji":"🚀"})).is_ok());
        for bad in [
            json!({"kind":"lucide","name":"../x","color":"red"}),
            json!({"kind":"lucide","name":"a","color":"mauve"}),
            json!({"kind":"monogram","text":"toolong","color":"red"}),
            json!({"kind":"emoji","emoji":"a b"}),
            json!({"kind":"img"}),
        ] {
            assert!(icon(&bad).is_err(), "{bad}");
        }
        let ok = scripts(&json!([{"id":"dev","name":"Dev","command":"npm run dev","icon":"nope","runOnWorktreeCreate":true,"previewUrl":"http://localhost:3000"}])).ok().unwrap();
        assert_eq!(ok[0]["icon"], "play");
        assert_eq!(ok[0]["runOnWorktreeCreate"], true);
        for bad in [
            json!([{"id":"A","name":"x","command":"y"}]),
            json!([{"id":"a","name":"x","command":""}]),
            json!([{"id":"a","name":"x","command":"y"},{"id":"a","name":"z","command":"y"}]),
            json!([{"id":"a","name":"x","command":"y","previewUrl":"file:///etc/passwd"}]),
        ] {
            assert!(scripts(&bad).is_err(), "{bad}");
        }
        let rules =
            cleanup_rules(&json!({"rules":{"worktreeAfterDays":14,"worktreeOnDelete":true}}))
                .ok()
                .unwrap();
        assert_eq!(rules["worktreeAfterDays"], 14);
        assert_eq!(rules["worktreeKeepWhen"], "uncommitted-changes");
        assert!(cleanup_rules(&json!({"rules":{"logsAfterDays":3}})).is_err());
        let cfg = json!({"providers":[{"instanceId":"codex","models":[{"slug":"gpt-x"}]}]});
        assert!(model_selection(&json!({"instanceId":"codex","model":"gpt-x"}), &cfg).is_ok());
        assert!(model_selection(&json!({"instanceId":"codex","model":"other"}), &cfg).is_err());
        assert!(model_selection(&json!({"instanceId":"nope","model":"gpt-x"}), &cfg).is_err());
    }

    #[test]
    fn diagnostics_cut_long_command_lines_and_keep_the_heaviest_processes() {
        assert_eq!(
            command_line(
                &json!("npm outdated @openai/codex ARCA_KEY=secret-value HOME=/x"),
                120
            ),
            json!("npm outdated @openai/codex")
        );
        assert_eq!(
            command_line(
                &json!("claude --setting-sources=user,project --verbose"),
                120
            ),
            json!("claude --setting-sources=user,project --verbose")
        );
        let process = json!({"processCount":2,"totalRssBytes":9,"totalCpuPercent":1.5,"error":{"_tag":"None"},
            "processes":[{"pid":1,"command":"small","rssBytes":1,"cpuPercent":0,"elapsed":"0:01"},
                         {"pid":2,"command":"x".repeat(900),"rssBytes":8,"cpuPercent":1.5,"elapsed":"0:02"}]});
        let trace = json!({"recordCount":4,"failureCount":1,"slowSpanCount":0,"interruptionCount":0,
            "error":{"_tag":"None"},"commonFailures":[{"name":"n","count":1,"cause":"c".repeat(500),"lastSeenAt":"t"}],
            "latestWarningAndErrorLogs":[]});
        let host = json!({"cpuUtilization":0.5,"cpuCount":8,"availableMemoryBytes":1,"totalMemoryBytes":2});
        let view = diagnostics_view(&trace, &process, &host);
        assert_eq!(view["processes"]["top"][0]["pid"], 2);
        assert_eq!(
            view["processes"]["top"][0]["command"]
                .as_str()
                .unwrap()
                .len(),
            120
        );
        assert_eq!(
            view["trace"]["failures"][0]["cause"]
                .as_str()
                .unwrap()
                .len(),
            240
        );
        assert!(view["trace"]["error"].is_null());
        assert_eq!(view["host"]["cpuCount"], 8);
    }
}

/// Removes a project's `defaultProjectScripts` override (left by an older import), so
/// `project.scripts` is the one list Run and Project Settings both use. Other overrides stay.
pub(super) async fn drop_script_override(rpc: &T3Client, settings: &Value, id: &str) -> Result<()> {
    let Some(mut set) = settings["projectSettingsOverrides"][id]
        .as_object()
        .cloned()
    else {
        return Ok(());
    };
    if set.remove("defaultProjectScripts").is_none() {
        return Ok(());
    }
    let value = if set.is_empty() {
        Value::Null
    } else {
        Value::Object(set)
    };
    rpc.unary(
        "server.updateSettings",
        &json!({"patch":{"projectSettingsOverrides":{id:value}}}),
    )
    .await?;
    Ok(())
}
