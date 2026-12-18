//! Settings pages that read or change engine state beyond one provider or project: storage,
//! usage, keyboard shortcuts, secret providers, imports from other agents and the ACP registry.
//! Like `admin`, every RPC payload is built here from validated fields.
use super::admin::{Fail, R};
use super::*;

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

// --- Storage ---------------------------------------------------------------------------------

/// Database size and the last cleanup. `reclaim` is not offered: the engine's repair needs the
/// engine offline, which the desktop daemon does not arrange.
pub(super) async fn storage(State(s): State<App>) -> R {
    let rpc = s.rpc().await?;
    let none = json!({});
    let (db, report) = tokio::join!(
        rpc.first_snapshot("server.getDatabaseStorage", &none),
        rpc.first_snapshot("server.getStorageCleanupReport", &none),
    );
    let db = db.unwrap_or(Value::Null);
    let report = report.unwrap_or(Value::Null);
    Ok(Json(json!({
        "databaseBytes": db["databaseBytes"], "reclaimableBytes": db["reclaimableBytes"],
        "lastCleanup": report_view(&report),
    })))
}

fn report_view(r: &Value) -> Value {
    if !r.is_object() {
        return Value::Null;
    }
    json!({
        "trigger": r["trigger"], "finishedAt": r["finishedAt"], "bytesFreed": r["bytesFreed"],
        "counts": r["counts"], "omittedCount": r["omittedCount"],
        "entries": r["entries"].as_array().into_iter().flatten().take(30).map(|e| json!({
            "kind": e["kind"], "outcome": e["outcome"], "reason": e["reason"],
            "path": e["path"], "threadTitle": e["threadTitle"], "bytes": e["bytes"],
        })).collect::<Vec<_>>(),
    })
}

/// Runs the engine's cleanup with the rules saved in Settings. The caller confirmed first.
pub(super) async fn run_cleanup(State(s): State<App>) -> R {
    let report = s
        .rpc()
        .await?
        .unary("server.runStorageCleanup", &json!({}))
        .await?;
    Ok(Json(report_view(&report)))
}

// --- Usage -----------------------------------------------------------------------------------

fn day_ok(d: &str) -> bool {
    d.len() == 10
        && d.bytes().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
}

fn zone_ok(z: &str) -> bool {
    !z.is_empty()
        && z.len() <= 64
        && z.bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_+-/".contains(&c))
}

#[derive(Deserialize)]
pub(super) struct UsageQuery {
    since: String,
    until: String,
    zone: String,
}

/// Tokens and cost by day and by model, and where each number came from.
fn usage_view(u: &Value) -> Value {
    let total = |b: &Value, k: &str| b["totals"][k].as_u64().unwrap_or(0);
    json!({
        "pricing": u["pricing"]["status"], "readAt": u["readAt"],
        "buckets": u["buckets"].as_array().into_iter().flatten().map(|b| json!({
            "day": b["day"], "provider": b["provider"], "model": b["model"], "costUsd": b["costUsd"],
            "inputTokens": total(b, "uncachedInputTokens") + total(b, "cachedInputTokens") + total(b, "cacheCreationTokens"),
            "cachedTokens": total(b, "cachedInputTokens"), "outputTokens": total(b, "outputTokens"),
            "unpriced": b["unpricedRecords"].as_u64().unwrap_or(0) > 0, "sessions": b["sessions"],
        })).collect::<Vec<_>>(),
        "sources": u["sources"].as_array().into_iter().flatten().map(|s| json!({
            "provider": s["fingerprint"]["provider"], "status": s["status"], "sessions": s["distinctSessions"],
        })).collect::<Vec<_>>(),
    })
}

pub(super) async fn usage(
    State(s): State<App>,
    axum::extract::Query(q): axum::extract::Query<UsageQuery>,
) -> R {
    if !day_ok(&q.since) || !day_ok(&q.until) || q.since > q.until || !zone_ok(&q.zone) {
        return Err(Fail::Bad("invalid period"));
    }
    let u = s
        .rpc()
        .await?
        .unary(
            "server.getUsageSummary",
            &json!({"sinceDay":q.since,"untilDay":q.until,"timeZone":q.zone,"provisional":true}),
        )
        .await?;
    Ok(Json(usage_view(&u)))
}

pub(super) async fn refresh_prices(State(s): State<App>) -> R {
    let p = s
        .rpc()
        .await?
        .unary("server.refreshUsageRates", &json!({}))
        .await?;
    Ok(Json(
        json!({"status":p["status"],"knownModels":p["knownModels"]}),
    ))
}

// --- Keyboard shortcuts ----------------------------------------------------------------------

// Arca keeps its own shortcut choices: the engine's default table gives ⇧⌘N to a local chat
// while Arca keeps it for Record, so the engine's rules would fight Arca's defaults.
fn keybinding_file(s: &Service) -> PathBuf {
    s.state.join("keybindings.json")
}

fn read_overrides(path: &std::path::Path) -> serde_json::Map<String, Value> {
    std::fs::read(path)
        .ok()
        .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
        .and_then(|v| v.as_object().cloned())
        .unwrap_or_default()
}

fn command_ok(c: &str) -> bool {
    !c.is_empty()
        && c.len() <= 64
        && c.as_bytes()[0].is_ascii_alphabetic()
        && c.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b".-".contains(&b))
}

/// `mod+shift+n`: modifiers, then one key. `null` (no value) means the shortcut is cleared.
fn chord_ok(k: &str) -> bool {
    let parts: Vec<&str> = k.split('+').collect();
    // The key itself may be `+`, which splits into two empty parts.
    let (mods, key) = if k.ends_with("++") {
        (&parts[..parts.len() - 2], "+")
    } else {
        (&parts[..parts.len() - 1], parts[parts.len() - 1])
    };
    let mods_ok = mods
        .iter()
        .all(|m| matches!(*m, "mod" | "ctrl" | "meta" | "alt" | "shift"))
        && mods.iter().collect::<std::collections::HashSet<_>>().len() == mods.len();
    mods_ok && !key.is_empty() && key.len() <= 16 && key.bytes().all(|b| b.is_ascii_graphic())
}

pub(super) async fn keybindings(State(s): State<App>) -> R {
    Ok(Json(Value::Object(read_overrides(&keybinding_file(&s)))))
}

/// One command's chosen chord, `""` for "no shortcut", or `null` to go back to the default.
pub(super) async fn set_keybinding(State(s): State<App>, Json(input): Json<Value>) -> R {
    let command = input["command"]
        .as_str()
        .filter(|c| command_ok(c))
        .ok_or(Fail::Bad("invalid command"))?;
    let path = keybinding_file(&s);
    let mut all = read_overrides(&path);
    match &input["key"] {
        Value::Null => {
            all.remove(command);
        }
        Value::String(k) if k.is_empty() || chord_ok(k) => {
            all.insert(command.to_owned(), json!(k));
        }
        _ => return Err(Fail::Bad("invalid shortcut")),
    }
    if all.len() > 256 {
        return Err(Fail::Bad("too many shortcuts"));
    }
    let tmp = path.with_extension("tmp");
    std::fs::write(
        &tmp,
        serde_json::to_vec(&all).map_err(|_| Failure("invalid shortcuts"))?,
    )?;
    std::fs::rename(tmp, path)?;
    Ok(Json(Value::Object(all)))
}

// --- Secret providers ------------------------------------------------------------------------

fn account_ok(a: &str) -> bool {
    !a.is_empty() && a.chars().count() <= 128 && !a.chars().any(char::is_control)
}

/// The id T3 derives from a name, so adding a provider under a name used before restores its variables.
fn provider_id(name: &str) -> Option<String> {
    let slug: String = name
        .to_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
        .collect::<String>()
        .split('-')
        .filter(|p| !p.is_empty())
        .collect::<Vec<_>>()
        .join("-");
    let slug: String = slug
        .chars()
        .take(64)
        .collect::<String>()
        .trim_end_matches('-')
        .to_owned();
    (!slug.is_empty()).then_some(slug)
}

fn secrets_view(cfg: &Value) -> Value {
    json!(cfg["settings"]["secretProviders"].as_object().into_iter().flatten().map(|(id, p)| json!({
        "id": id, "label": p["label"], "kind": p["kind"],
        "account": if p["kind"] == "one_password" { p["config"]["account"].clone() } else { Value::Null },
    })).collect::<Vec<_>>())
}

pub(super) async fn secrets(State(s): State<App>) -> R {
    let cfg = s.rpc().await?.unary("server.getConfig", &json!({})).await?;
    Ok(Json(
        json!({"enabled": cfg["secretProviderSettings"] == true, "providers": secrets_view(&cfg)}),
    ))
}

pub(super) async fn add_secret_provider(State(s): State<App>, Json(input): Json<Value>) -> R {
    let name = input["name"]
        .as_str()
        .map(str::trim)
        .filter(|n| !n.is_empty() && n.chars().count() <= 64 && !n.chars().any(char::is_control))
        .ok_or(Fail::Bad("enter a name"))?;
    let account = input["account"]
        .as_str()
        .map(str::trim)
        .filter(|a| account_ok(a))
        .ok_or(Fail::Bad("enter the 1Password account"))?;
    let id = provider_id(name).ok_or(Fail::Bad("the name needs a letter or digit"))?;
    let rpc = s.rpc().await?;
    let cfg = rpc.unary("server.getConfig", &json!({})).await?;
    if cfg["settings"]["secretProviders"].get(&id).is_some() {
        return Err(Fail::Bad("a secret provider with this name exists"));
    }
    rpc.unary("server.updateSettings", &json!({"patch":{"secretProviders":{id.as_str():{"kind":"one_password","label":name,"config":{"account":account}}}}})).await?;
    secrets(State(s)).await
}

pub(super) async fn remove_secret_provider(State(s): State<App>, Path(id): Path<String>) -> R {
    if id.is_empty()
        || id.len() > 64
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
    {
        return Err(Fail::Bad("unknown secret provider"));
    }
    s.rpc()
        .await?
        .unary(
            "server.updateSettings",
            &json!({"patch":{"secretProviders":{id.as_str():null}}}),
        )
        .await?;
    secrets(State(s)).await
}

/// Whether a reference such as `op://vault/item/field` reads now; never returns the value.
pub(super) async fn check_secret(State(s): State<App>, Json(input): Json<Value>) -> R {
    let provider = input["provider"]
        .as_str()
        .filter(|p| {
            !p.is_empty()
                && p.len() <= 64
                && p.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
        })
        .ok_or(Fail::Bad("unknown secret provider"))?;
    let reference = input["reference"]
        .as_str()
        .map(str::trim)
        .filter(|r| !r.is_empty() && r.len() <= 1024 && !r.contains(['\r', '\n']))
        .ok_or(Fail::Bad("invalid reference"))?;
    let r = s
        .rpc()
        .await?
        .unary(
            "server.checkSecretSource",
            &json!({"source":{"provider":provider,"reference":reference}}),
        )
        .await?;
    Ok(Json(
        json!({"ok": r["_tag"] == "Resolved", "detail": r["detail"].as_str().map(|d| d.chars().take(200).collect::<String>())}),
    ))
}

// --- Importing sessions from other agents ----------------------------------------------------

fn candidates_view(scan: &Value) -> Value {
    json!({
        "truncated": scan["truncated"] == true,
        "candidates": scan["candidates"].as_array().into_iter().flatten().map(|c| json!({
            "path": c["path"], "title": c["title"], "sources": c["sources"], "threadCount": c["threadCount"],
            "lastActiveAt": c["lastActiveAt"], "alreadyImported": c["alreadyImported"] == true,
        })).collect::<Vec<_>>(),
    })
}

pub(super) async fn scan_sessions(State(s): State<App>) -> R {
    let scan = s
        .rpc()
        .await?
        .unary("agentSessions.scan", &json!({}))
        .await?;
    Ok(Json(candidates_view(&scan)))
}

/// Imports the sessions of one scanned folder: the folder must come from a fresh scan, so the
/// caller never names a path of its own.
pub(super) async fn import_sessions(State(s): State<App>, Json(input): Json<Value>) -> R {
    let want = input["path"].as_str().ok_or(Fail::Bad("unknown folder"))?;
    let rpc = s.rpc().await?;
    let scan = rpc.unary("agentSessions.scan", &json!({})).await?;
    let found = scan["candidates"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|c| c["path"] == want)
        .ok_or(Fail::Bad("unknown folder"))?;
    let root = std::path::Path::new(want);
    if !root.is_absolute() || !root.is_dir() {
        return Err(Fail::Bad("the folder no longer exists"));
    }
    let scratch = rpc.unary("projects.ensureScratch", &json!({})).await?;
    let shell = s.engine().await?.read("/api/orchestration/shell").await?;
    let existing = super::projects::rows(&shell, &scratch["projectId"])
        .into_iter()
        .find(|p| p["workspaceRoot"] == want);
    let project = match existing {
        Some(p) => p["id"].clone(),
        None => {
            let title = root
                .file_name()
                .map_or_else(|| want.to_owned(), |n| n.to_string_lossy().into_owned());
            let id = random_id();
            rpc.unary("projects.mutate", &json!({"type":"project.create","commandId":random_id(),"projectId":id,"title":title,"workspaceRoot":want,"defaultModelSelection":null})).await?;
            json!(id)
        }
    };
    let _ = found;
    let out = rpc
        .unary(
            "agentSessions.import",
            &json!({"projectId":project,"expectedWorkspaceRoot":want}),
        )
        .await?;
    let _ = super::list(State(s)).await;
    Ok(Json(json!({"projectId":project,"result":plain(&out)})))
}

// --- ACP registry ----------------------------------------------------------------------------

pub(super) async fn acp_search(
    State(s): State<App>,
    axum::extract::Query(q): axum::extract::Query<std::collections::HashMap<String, String>>,
) -> R {
    let query = q.get("q").map(|q| q.trim()).unwrap_or("");
    if query.chars().count() > 64 || query.chars().any(char::is_control) {
        return Err(Fail::Bad("invalid search"));
    }
    let r = s
        .rpc()
        .await?
        .unary("server.searchAcpRegistry", &json!({"query":query}))
        .await?;
    Ok(Json(
        json!({"agents": r["agents"].as_array().into_iter().flatten().take(40).map(|a| json!({
        "id": a["id"], "name": a["name"], "description": a["description"], "version": a["version"],
        "distribution": a["distribution"], "website": a["website"].as_str().filter(|u| u.starts_with("https://")),
    })).collect::<Vec<_>>()}),
    ))
}

/// Adds a registry agent as a provider instance. The agent must be one the registry lists.
pub(super) async fn acp_add(State(s): State<App>, Json(input): Json<Value>) -> R {
    let agent = input["agentId"]
        .as_str()
        .filter(|a| {
            !a.is_empty()
                && a.len() <= 128
                && a.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
        })
        .ok_or(Fail::Bad("unknown agent"))?;
    let rpc = s.rpc().await?;
    let listed = rpc
        .unary("server.searchAcpRegistry", &json!({"query":agent}))
        .await?;
    let row = listed["agents"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|a| a["id"] == agent)
        .ok_or(Fail::Bad("unknown agent"))?;
    let cfg = rpc.unary("server.getConfig", &json!({})).await?;
    let configured = cfg["settings"]["providerInstances"]
        .as_object()
        .into_iter()
        .flatten()
        .any(|(_, i)| i["driver"] == "acpRegistry" && i["config"]["agentId"] == agent);
    if configured {
        return Err(Fail::Bad("already added"));
    }
    let base: String = agent
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(48)
        .collect();
    let id = format!("acp-{base}");
    if cfg["settings"]["providerInstances"].get(&id).is_some()
        || !id.as_bytes()[0].is_ascii_alphabetic()
    {
        return Err(Fail::Bad("already added"));
    }
    let name = row["name"].as_str().unwrap_or(agent);
    rpc.unary("server.updateSettings", &json!({"patch":{},"providerInstanceMutation":{"operation":"create","instanceId":id,"instance":{"driver":"acpRegistry","displayName":name.chars().take(64).collect::<String>(),"config":{"source":"registry","agentId":agent}}}})).await?;
    rpc.unary(
        "server.refreshProviders",
        &json!({"instanceId":id,"fresh":true}),
    )
    .await
    .ok();
    Ok(Json(json!({"id":id})))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shortcut_chords_are_modifiers_then_one_key() {
        for ok in [
            "mod+n",
            "mod+shift+n",
            "f6",
            "mod+alt+[",
            "mod+,",
            "mod++",
            "shift+f6",
        ] {
            assert!(chord_ok(ok), "{ok}");
        }
        for bad in [
            "",
            "mod+",
            "+n",
            "super+n",
            "mod+mod+n",
            "mod+a b",
            "mod+waytoolongakeyname",
        ] {
            assert!(!chord_ok(bad), "{bad}");
        }
        assert!(
            command_ok("chat.newLocal")
                && command_ok("thread.jump-1")
                && !command_ok("a b")
                && !command_ok("1a")
        );
    }

    #[test]
    fn saved_shortcuts_survive_a_restart_and_clear_back_to_the_default() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("keybindings.json");
        assert!(read_overrides(&path).is_empty());
        std::fs::write(&path, r#"{"chat.new":"mod+alt+n","palette.toggle":""}"#).unwrap();
        let all = read_overrides(&path);
        assert_eq!(all["chat.new"], "mod+alt+n");
        assert_eq!(all["palette.toggle"], "");
        std::fs::write(&path, "not json").unwrap();
        assert!(read_overrides(&path).is_empty());
    }

    #[test]
    fn usage_windows_and_zones_are_checked_and_totals_are_summed() {
        assert!(
            day_ok("2026-12-03")
                && !day_ok("2026-1-03")
                && !day_ok("20261203x")
                && !day_ok("2026/12/03")
        );
        assert!(zone_ok("Asia/Seoul") && zone_ok("Etc/GMT+9") && !zone_ok("a b") && !zone_ok(""));
        let u = json!({"pricing":{"status":"fresh"},"readAt":"t","sources":[],"buckets":[{"day":"2026-12-03","provider":"claude","model":"m","costUsd":1.5,
            "totals":{"uncachedInputTokens":10,"cachedInputTokens":20,"cacheCreationTokens":5,"outputTokens":7},"unpricedRecords":0,"sessions":1}]});
        let v = usage_view(&u);
        assert_eq!(v["buckets"][0]["inputTokens"], 35);
        assert_eq!(v["buckets"][0]["outputTokens"], 7);
    }

    #[test]
    fn secret_provider_ids_follow_the_name_and_references_stay_single_line() {
        assert_eq!(
            provider_id("My 1Password!").as_deref(),
            Some("my-1password")
        );
        assert_eq!(provider_id("  ").as_deref(), None);
        assert_eq!(provider_id(&"a".repeat(80)).unwrap().len(), 64);
        assert!(account_ok("team.1password.com") && !account_ok("") && !account_ok("a\nb"));
    }
}
