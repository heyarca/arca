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
fn allows_approval(p: &Value) -> bool {
    p["supportedRuntimeModes"]
        .as_array()
        .is_none_or(|modes| modes.iter().any(|m| m == "approval-required"))
}
pub(super) fn provider(p: &Value) -> Value {
    let models: Vec<_> = p["models"].as_array().into_iter().flatten().filter(|m|eligible_model(m)).map(|m|json!({
        "id":m["slug"],"name":m.get("name").unwrap_or(&m["slug"]),
        "reasoningLevels":choices(descriptor(m,true)), "speedTiers":choices(descriptor(m,false))
    })).collect();
    let mut row = json!({"id":p["instanceId"],"name":p["displayName"].as_str().or(p["driver"].as_str()),
        "authStatus":p["auth"]["status"].as_str().unwrap_or("unknown"),"available":subscription(p)&&allows_approval(p),
        "accessModes":if allows_approval(p){vec!["approval-required"]}else{vec![]},"models":models});
    if let Some(modes) = p.get("supportedRuntimeModes") {
        row["reportedRuntimeModes"] = modes.clone();
    }
    row
}
pub(super) fn selection(p: &Value, m: &Value, sel: &Selection) -> Result<Value> {
    if !allows_approval(p)
        || sel
            .access
            .as_deref()
            .is_some_and(|a| a != "approval-required")
    {
        return Err(Failure("access mode exceeds the desktop approval policy"));
    }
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
    fn advertised_choices_round_trip_and_access_is_fenced() {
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
        sel.access = Some("full-access".into());
        assert!(selection(&p, &m, &sel).is_err());
        sel.access = None;
        sel.speed = Some("unreported".into());
        assert!(selection(&p, &m, &sel).is_err());
    }
}
