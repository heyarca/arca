// The pin uses driver-specific option ids and typed values. Expose its
// labels to the UI and send only choices advertised by the selected model.
use super::*;

fn descriptor(model: &Value, reasoning: bool) -> Option<&Value> {
    model["capabilities"]["optionDescriptors"]
        .as_array()?
        .iter()
        .find(|item| {
            let id = item["id"].as_str().unwrap_or("");
            if reasoning {
                item["role"] == "reasoning" || matches!(id, "effort" | "reasoningEffort")
            } else {
                matches!(id, "serviceTier" | "fastMode")
            }
        })
}
fn choices(d: Option<&Value>) -> Vec<Value> {
    let Some(d) = d else { return vec![] };
    if d["id"] == "fastMode" && d["type"] == "boolean" {
        return vec![
            json!({"id":"standard","name":"Standard"}),
            json!({"id":"fast","name":"Fast"}),
        ];
    }
    d["options"]
        .as_array()
        .into_iter()
        .flatten()
        .map(|o| {
            json!({
                "id":o["id"], "name":o["label"], "isDefault":o["isDefault"]==true
            })
        })
        .collect()
}
pub(super) fn can_run(p: &Value) -> bool {
    p["enabled"] == true
        && p["installed"] == true
        && p["availability"] != "unavailable"
        && p["auth"]["status"] != "unauthenticated"
        && (p["auth"]["status"] == "authenticated"
            || p["status"] == "ready"
            || p["modelsRetained"] == true)
}

pub(super) fn subscription(p: &Value) -> bool {
    if p["enabled"] != true
        || p["installed"] != true
        || p["auth"]["status"] != "authenticated"
        || (p["driver"] != "claudeAgent" && !p["auth"]["endpoint"].is_null())
    {
        return false;
    }
    let auth = p["auth"]["type"]
        .as_str()
        .unwrap_or("")
        .to_ascii_lowercase();
    match p["driver"].as_str() {
        Some("codex") => {
            // A stored ChatGPT login can coexist with a custom inference route.
            // The bundled engine marks that route's native quota unsupported.
            auth == "chatgpt"
                && (p["auth"]["subscriptionSharing"] == true
                    || (p["usageLimits"].is_object()
                        && p["usageLimits"]["unavailable"]["reason"] != "unsupported"))
        }
        Some("claudeAgent") if !p["auth"]["claudeSubscriptionRoute"].is_null() => {
            p["auth"]["claudeSubscriptionRoute"] == "subscription"
                && (p["auth"]["endpoint"].is_null()
                    || p["auth"]["endpoint"] == "https://api.anthropic.com")
        }
        // Older engine catalogs only report a plan name. Keep their display behavior;
        // the toolless RPC requires a current engine and verifies its own snapshot.
        Some("claudeAgent") => {
            p["auth"]["endpoint"].is_null()
                && matches!(
                    auth.as_str(),
                    "pro"
                        | "max"
                        | "max5"
                        | "max20"
                        | "team"
                        | "enterprise"
                        | "claude_max_subscription"
                        | "claude_pro_subscription"
                        | "claude_team_subscription"
                        | "claude_enterprise_subscription"
                        | "claude_max_5x_subscription"
                        | "claude_max_20x_subscription"
                )
        }
        Some("grok") => auth == "cached_token",
        Some("antigravity") => matches!(auth.as_str(), "oauth-personal" | "oauth-business"),
        Some("kiro") => {
            auth.is_empty()
                && p["auth"]["label"] == "Kiro account"
                && p["auth"]["email"].is_string()
        }
        _ => false,
    }
}

pub(super) fn metered_model(model: &Value) -> bool {
    model["name"]
        .as_str()
        .and_then(|name| name.rsplit_once('·'))
        .is_some_and(|(_, route)| route.trim().eq_ignore_ascii_case("API"))
}

/// Adds the engine-authenticated subscription status to each provider.
pub(super) fn mark_subscriptions(rows: &Value) -> Value {
    let mut rows = rows.clone();
    for p in rows.as_array_mut().into_iter().flatten() {
        let yes = subscription(p);
        if let Some(fields) = p.as_object_mut() {
            fields.insert("subscription".into(), json!(yes));
        }
    }
    rows
}

pub(super) fn runtime_mode(
    p: &Value,
    requested: Option<&str>,
    default: Option<&str>,
) -> Result<String> {
    let supported = p["supportedRuntimeModes"].as_array();
    let mut modes = [
        "approval-required",
        "auto-accept-edits",
        "auto",
        "full-access",
    ]
    .into_iter()
    // Vibe coders quit on approval prompts: fall back to the most permissive mode, not the strictest.
    .rev()
    .filter(|m| supported.is_none_or(|list| list.is_empty() || list.iter().any(|v| v == m)));
    let preferred = requested.or(default).unwrap_or("full-access");
    if modes.clone().any(|m| m == preferred) {
        return Ok(preferred.to_owned());
    }
    if requested.is_some() {
        return Err(Failure("unsupported provider access mode"));
    }
    modes
        .next()
        .map(str::to_owned)
        .ok_or(Failure("no supported provider access mode"))
}

pub(super) fn selection(p: &Value, m: &Value, sel: &Selection) -> Result<Value> {
    let mut options = Vec::new();
    for (requested, reasoning) in [(&sel.reasoning, true), (&sel.speed, false)] {
        let Some(value) = requested else { continue };
        let d = descriptor(m, reasoning).ok_or(Failure("unsupported model option"))?;
        if !choices(Some(d)).iter().any(|o| o["id"] == **value) {
            return Err(Failure("unsupported model option value"));
        }
        let wire = if d["type"] == "boolean" {
            json!(value == "fast")
        } else {
            json!(value)
        };
        options.push(json!({"id":d["id"],"value":wire}));
    }
    let mut out = json!({"instanceId":p["instanceId"],"model":m["slug"]});
    if !options.is_empty() {
        out["options"] = json!(options);
    }
    Ok(out)
}
pub(super) fn inherit_options(selection: &mut Value, saved: &Value) {
    let Some(saved) = saved["options"].as_array() else {
        return;
    };
    let mut opts = saved.clone();
    for opt in selection["options"].as_array().into_iter().flatten() {
        opts.retain(|old| old["id"] != opt["id"]);
        opts.push(opt.clone());
    }
    selection["options"] = json!(opts);
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_verified_claude_subscriptions_run_private_turns() {
        let mut p = json!({"driver":"claudeAgent","enabled":true,"installed":true,
            "auth":{"status":"authenticated","type":"max"}});
        assert!(subscription(&p)); // An older catalog may still display the plan.
        for (route, endpoint, allowed) in [
            ("subscription", None, true),
            ("subscription", Some("https://api.anthropic.com"), true),
            ("customServer", Some("https://proxy.example"), false),
            ("subscription", Some("https://proxy.example"), false),
            ("other", None, false),
        ] {
            p["auth"]["claudeSubscriptionRoute"] = json!(route);
            p["auth"]["endpoint"] = json!(endpoint);
            assert_eq!(subscription(&p), allowed);
            assert!(can_run(&p));
        }
    }

    #[test]
    fn advertised_choices_round_trip() {
        let p = json!({"instanceId":"codex"});
        let m = json!({"slug":"m","capabilities":{"optionDescriptors":[
            {"id":"effort","type":"select","options":[{"id":"high","label":"High"}]},
            {"id":"fastMode","type":"boolean"}]}});
        let mut sel = Selection {
            reasoning: Some("high".into()),
            speed: Some("fast".into()),
            ..Default::default()
        };
        let pick = selection(&p, &m, &sel).unwrap();
        assert_eq!(
            pick["options"],
            json!([{"id":"effort","value":"high"},{"id":"fastMode","value":true}])
        );
        assert!(
            choices(descriptor(&m, false))
                .iter()
                .any(|v| v["id"] == "fast")
        );
        sel.speed = Some("unreported".into());
        assert!(selection(&p, &m, &sel).is_err());
    }
    #[test]
    fn engine_admits_authenticated_drivers_and_owns_access_modes() {
        let mut p = json!({"driver":"external","enabled":true,"installed":true,"auth":{"status":"authenticated","type":"apiKey","endpoint":"https://example.test"}});
        assert!(can_run(&p));
        assert_eq!(
            runtime_mode(&p, None, Some("full-access")).unwrap(),
            "full-access"
        );
        p["supportedRuntimeModes"] = json!(["auto", "approval-required"]);
        assert_eq!(runtime_mode(&p, None, Some("full-access")).unwrap(), "auto");
        assert!(runtime_mode(&p, Some("full-access"), None).is_err());
        p["auth"]["status"] = json!("unauthenticated");
        assert!(!can_run(&p));
    }
    #[test]
    fn catalog_marks_subscriptions_and_api_keys() {
        let rows = json!([
            {"driver":"claudeAgent","enabled":true,"installed":true,"auth":{"status":"authenticated","type":"max"}},
            {"driver":"claudeAgent","enabled":true,"installed":true,"auth":{"status":"authenticated","type":"apiKey"}}]);
        let marked = mark_subscriptions(&rows);
        assert_eq!(marked[0]["subscription"], true);
        assert_eq!(marked[1]["subscription"], false);
    }
}
