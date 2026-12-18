//! The phone's thread cards: the same status, visibility and order as the desktop sidebar
//! (`apps/desktop/src/data/threadStatus.ts` and `threadSections.ts`), computed on the Mac so both
//! screens agree. Pure functions over the desktop thread rows.
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

const WORKING: [&str; 5] = ["running", "working", "streaming", "busy", "waiting"];
const CONNECTING: [&str; 4] = ["preparing", "queued", "starting", "pending"];
const MAIN_TITLES: [&str; 3] = ["메인 관제", "main control", "main control tower"];
/// Snoozed and settled threads: shelves on the Mac, the end of the list on the phone.
pub(crate) const SHELF: u8 = 4;

/// Milliseconds since the epoch for an ISO-8601 UTC time (`2026-12-03T01:00:00(.123)Z`).
fn millis(value: &Value) -> Option<i64> {
    let s = value.as_str()?;
    let b = s.as_bytes();
    if b.len() < 20 || b[4] != b'-' || b[10] != b'T' || !s.ends_with('Z') {
        return None;
    }
    let n = |r: std::ops::Range<usize>| s.get(r)?.parse::<i64>().ok();
    let (y, m, d) = (n(0..4)?, n(5..7)?, n(8..10)?);
    let secs = n(11..13)? * 3600 + n(14..16)? * 60 + n(17..19)?;
    let frac = s[19..s.len() - 1].strip_prefix('.').map_or(Some(0), |f| {
        let f: String = f.chars().chain("000".chars()).take(3).collect();
        f.parse::<i64>().ok()
    })?;
    // Days from civil (Howard Hinnant).
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1;
    let days = era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468;
    Some((days * 86_400 + secs) * 1000 + frac)
}

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

fn status_text(t: &Value) -> String {
    t["status"].as_str().unwrap_or_default().to_lowercase()
}

/// The desktop `threadStatus`: approval, input, working, connecting, failed, plan, completed or none.
pub(crate) fn status(t: &Value) -> Option<&'static str> {
    let request = &t["pendingRuntimeRequest"];
    if request.is_object() && request["kind"] != "auth_refresh" {
        return Some(if request["kind"] == "user_input" {
            "input"
        } else {
            "approval"
        });
    }
    let s = status_text(t);
    if WORKING.contains(&s.as_str()) && t["blockedOnThreadWait"] != true {
        return Some("working");
    }
    if CONNECTING.contains(&s.as_str()) {
        return Some("connecting");
    }
    let run = &t["latestRun"];
    let visited = millis(&t["lastVisitedAt"]);
    if run["status"] == "failed" {
        let at = millis(&run["completedAt"])
            .or_else(|| millis(&run["startedAt"]))
            .or_else(|| millis(&run["requestedAt"]));
        if visited.is_none() || at.is_none() || at > visited {
            return Some("failed");
        }
    }
    if t["interactionMode"] == "plan"
        && t["hasActionableProposedPlan"] == true
        && !WORKING.contains(&s.as_str())
    {
        return Some("plan");
    }
    let done = millis(&run["completedAt"]);
    if done.is_some()
        && !matches!(
            run["status"].as_str(),
            Some("interrupted" | "cancelled" | "failed")
        )
        && visited.is_some_and(|v| done > Some(v))
    {
        return Some("completed");
    }
    None
}

fn listed(t: &Value) -> bool {
    let l = &t["lineage"];
    !(l["relationshipToParent"] == "subagent" || l["sideChat"] == true || l["workflowStep"] == true)
}

pub(crate) fn is_main(t: &Value) -> bool {
    if t["isMain"] == true || t["kind"] == "main" || t["role"] == "main" {
        return true;
    }
    let title = t["title"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .to_lowercase();
    MAIN_TITLES.iter().any(|n| {
        title == *n || title.starts_with(&format!("{n} ")) || title.starts_with(&format!("{n}("))
    })
}

fn is_system(t: &Value) -> bool {
    t["system"] == true || is_main(t) || t["briefing"] == true || t["id"] == "arca-briefings"
}

fn snoozed(t: &Value, now: i64) -> bool {
    let Some(until) = millis(&t["snoozedUntil"]) else {
        return false;
    };
    let request = &t["pendingRuntimeRequest"];
    until > now
        && !(request.is_object()
            && !matches!(
                request["kind"].as_str(),
                Some("user_input" | "auth_refresh")
            ))
}

/// Card tier: system (main) chats -1, waiting on the person 0, working 1, pinned 2, the rest 3, shelves 4.
pub(crate) fn tier(t: &Value, now: i64) -> i8 {
    if is_system(t) {
        return -1;
    }
    if t["settledOverride"] == "settled" || snoozed(t, now) {
        return SHELF as i8;
    }
    match status(t) {
        Some("approval" | "input") => 0,
        Some("working" | "connecting") => 1,
        _ if t["pinned"] == true => 2,
        _ => 3,
    }
}

fn activity(t: &Value) -> i64 {
    millis(&t["lastActivity"])
        .or_else(|| millis(&t["updatedAt"]))
        .unwrap_or(0)
}

/// Rows the phone lists, in the desktop card order. Archived, sub-agent and empty draft threads drop.
pub(crate) fn order(rows: &[Value]) -> Vec<&Value> {
    let now = now();
    let mut seen = std::collections::HashSet::new();
    let mut out: Vec<&Value> = rows
        .iter()
        .filter(|t| t["archived"] != true && listed(t))
        .filter(|t| {
            t["empty"] != true
                || matches!(status(t), Some("working" | "connecting"))
                || is_system(t)
        })
        .filter(|t| {
            t["id"]
                .as_str()
                .is_some_and(|id| seen.insert(id.to_owned()))
        })
        .collect();
    out.sort_by(|a, b| {
        let (ta, tb) = (tier(a, now), tier(b, now));
        ta.cmp(&tb).then_with(|| {
            if ta == 2 {
                match (a["pinOrderKey"].as_str(), b["pinOrderKey"].as_str()) {
                    (Some(x), Some(y)) if x != y => return x.cmp(y),
                    (Some(_), None) => return std::cmp::Ordering::Less,
                    (None, Some(_)) => return std::cmp::Ordering::Greater,
                    _ => {}
                }
            }
            activity(b).cmp(&activity(a))
        })
    });
    out
}

/// The card fields the phone draws beyond id, title and project.
pub(crate) fn card(t: &Value, row: &mut Value) {
    let now = now();
    row["status"] = json!(status(t));
    row["tier"] = json!(tier(t, now));
    row["pinned"] = json!(t["pinned"] == true);
    row["main"] = json!(is_main(t));
    for key in ["provider", "model", "branch"] {
        if t[key].is_string() {
            row[key] = t[key].clone();
        }
    }
    if let Some(at) = t["pendingRuntimeRequest"]["createdAt"].as_str() {
        row["waitingSince"] = json!(at);
    }
    let (mut add, mut del) = (0, 0);
    for f in t["changes"].as_array().into_iter().flatten() {
        add += f["additions"].as_u64().unwrap_or(0);
        del += f["deletions"].as_u64().unwrap_or(0);
    }
    if add + del > 0 {
        row["diff"] = json!({"additions": add, "deletions": del});
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_iso_times_with_and_without_fractions() {
        assert_eq!(millis(&json!("1970-01-01T00:00:00Z")), Some(0));
        assert_eq!(
            millis(&json!("2026-12-03T01:00:00.5Z")),
            Some(1_796_259_600_500)
        );
        assert!(
            millis(&json!("2026-12-03T01:00:00.500Z")) > millis(&json!("2026-12-03T01:00:00Z"))
        );
        assert_eq!(millis(&json!("yesterday")), None);
    }

    #[test]
    fn status_matches_the_desktop_rules() {
        assert_eq!(
            status(&json!({"pendingRuntimeRequest":{"kind":"command"}})),
            Some("approval")
        );
        assert_eq!(
            status(&json!({"pendingRuntimeRequest":{"kind":"user_input"}})),
            Some("input")
        );
        assert_eq!(
            status(&json!({"pendingRuntimeRequest":{"kind":"auth_refresh"},"status":"running"})),
            Some("working")
        );
        assert_eq!(
            status(&json!({"status":"running","blockedOnThreadWait":true})),
            None
        );
        assert_eq!(status(&json!({"status":"queued"})), Some("connecting"));
        assert_eq!(
            status(&json!({"latestRun":{"status":"failed","completedAt":"2026-12-03T02:00:00Z"}})),
            Some("failed")
        );
        assert_eq!(
            status(
                &json!({"latestRun":{"status":"failed","completedAt":"2026-12-03T02:00:00Z"},"lastVisitedAt":"2026-12-03T03:00:00Z"})
            ),
            None
        );
        assert_eq!(
            status(&json!({"interactionMode":"plan","hasActionableProposedPlan":true})),
            Some("plan")
        );
        let done = json!({"latestRun":{"status":"completed","completedAt":"2026-12-03T02:00:00Z"},"lastVisitedAt":"2026-12-03T01:00:00Z"});
        assert_eq!(status(&done), Some("completed"));
        // Never visited: old news, not unread.
        assert_eq!(
            status(
                &json!({"latestRun":{"status":"completed","completedAt":"2026-12-03T02:00:00Z"}})
            ),
            None
        );
    }

    #[test]
    fn cards_come_in_desktop_order_without_hidden_threads() {
        let row = |id: &str, extra: Value| {
            let mut v = json!({"id":id,"title":id,"updatedAt":"2026-12-01T00:00:00Z"});
            v.as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            v
        };
        let rows = vec![
            row("old", json!({"updatedAt":"2026-11-01T00:00:00Z"})),
            row("new", json!({"updatedAt":"2026-12-04T00:00:00Z"})),
            row("pin-b", json!({"pinned":true,"pinOrderKey":"b"})),
            row("pin-a", json!({"pinned":true,"pinOrderKey":"a"})),
            row("work", json!({"status":"running"})),
            row(
                "ask",
                json!({"pendingRuntimeRequest":{"kind":"command","createdAt":"2026-12-04T09:00:00Z"}}),
            ),
            row("main", json!({"title":"메인 관제"})),
            row(
                "settled",
                json!({"settledOverride":"settled","updatedAt":"2026-12-05T00:00:00Z"}),
            ),
            row("gone", json!({"archived":true})),
            row(
                "child",
                json!({"lineage":{"relationshipToParent":"subagent"}}),
            ),
            row("draft", json!({"empty":true})),
            row("new", json!({})),
        ];
        let ids: Vec<_> = order(&rows)
            .iter()
            .map(|r| r["id"].as_str().unwrap())
            .collect();
        assert_eq!(
            ids,
            [
                "main", "ask", "work", "pin-a", "pin-b", "new", "old", "settled"
            ]
        );
        let mut out = json!({});
        card(&rows[5], &mut out);
        assert_eq!(out["status"], "approval");
        assert_eq!(out["tier"], 0);
        assert_eq!(out["waitingSince"], "2026-12-04T09:00:00Z");
        let mut diff = json!({});
        card(
            &json!({"changes":[{"additions":3,"deletions":1},{"additions":2,"deletions":0}],"provider":"claudeAgent"}),
            &mut diff,
        );
        assert_eq!(diff["diff"], json!({"additions":5,"deletions":1}));
        assert_eq!(diff["provider"], "claudeAgent");
    }
}
