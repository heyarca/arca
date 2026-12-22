//! The World screen's agents: recent threads (and the sub-agents they started) grouped by project,
//! each with a role, a status, its model and its last line. Read-only; it reshapes the engine's
//! thread shells and writes nothing.
use super::*;
use time::OffsetDateTime;

/// What one reply holds at most; the scene draws a few dozen little Arcas at best.
const MAX_AGENTS: usize = 60;
/// A thread that stopped long ago is not on the floor any more.
const RECENT_SECS: i64 = 24 * 3600;
/// A run that just finished celebrates for a moment, then sits down.
const DONE_SECS: i64 = 120;
/// A failed run stays sad until the person looks, but not forever.
const FAILED_SECS: i64 = 6 * 3600;

/// The first rule with a hit wins. English words match by prefix (`test` → tests, testing), words
/// of three letters or fewer match exactly (`ci`, `qa`), Korean matches anywhere in the text.
const ROLES: &[(&str, &[&str])] = &[
    (
        "reviewer",
        &[
            "review",
            "eval",
            "verif",
            "test",
            "audit",
            "qa",
            "검수",
            "검증",
            "리뷰",
            "평가",
            "테스트",
        ],
    ),
    (
        "content",
        &[
            "render",
            "video",
            "reel",
            "image",
            "content",
            "thumbnail",
            "shoot",
            "영상",
            "릴스",
            "이미지",
            "콘텐츠",
            "썸네일",
            "촬영",
        ],
    ),
    (
        "researcher",
        &[
            "research",
            "survey",
            "benchmark",
            "investigat",
            "리서치",
            "조사",
            "벤치마크",
            "분석",
        ],
    ),
    (
        "ops",
        &[
            "deploy",
            "release",
            "infra",
            "ci",
            "ops",
            "ship",
            "배포",
            "릴리스",
            "인프라",
            "운영",
        ],
    ),
];

fn matches(text: &str, keyword: &str) -> bool {
    if !keyword.is_ascii() {
        return text.contains(keyword);
    }
    text.split(|c: char| !c.is_alphanumeric()).any(|word| {
        if keyword.len() <= 3 {
            word == keyword
        } else {
            word.starts_with(keyword)
        }
    })
}

/// A role from the thread title, then from its last line when the title says nothing.
pub(super) fn role(title: &str, last_line: &str) -> &'static str {
    for text in [title, last_line] {
        let text = text.to_lowercase();
        if let Some((role, _)) = ROLES
            .iter()
            .find(|(_, words)| words.iter().any(|w| matches(&text, w)))
        {
            return role;
        }
    }
    "builder"
}

fn at(value: &Value) -> Option<OffsetDateTime> {
    OffsetDateTime::parse(
        value.as_str()?,
        &time::format_description::well_known::Rfc3339,
    )
    .ok()
}

fn clip(text: &str, chars: usize) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(chars)
        .collect()
}

/// What the little Arca is doing. Order of priority: waiting on the person, working, failed,
/// just finished, otherwise sitting.
fn status(t: &Value, now: OffsetDateTime) -> &'static str {
    if t["pendingRuntimeRequest"].is_object()
        && t["pendingRuntimeRequest"]["kind"] != "auth_refresh"
    {
        return "approval";
    }
    let run = t["status"].as_str().unwrap_or("idle");
    if matches!(
        run,
        "running" | "waiting" | "preparing" | "starting" | "queued"
    ) && t["blockedOnThreadWait"] != true
    {
        return "working";
    }
    let done = at(&t["latestRunCompletedAt"]).or_else(|| at(&t["updatedAt"]));
    let age = done.map(|d| (now - d).whole_seconds());
    let seen = at(&t["lastVisitedAt"]);
    if run == "failed"
        && age.is_some_and(|a| a < FAILED_SECS)
        && seen.zip(done).is_none_or(|(seen, done)| done > seen)
    {
        return "failed";
    }
    if run == "completed" && age.is_some_and(|a| a < DONE_SECS) {
        return "done";
    }
    "idle"
}

fn rank(status: &str) -> u8 {
    match status {
        "approval" => 0,
        "working" => 1,
        "failed" => 2,
        "done" => 3,
        _ => 4,
    }
}

/// Departments (projects) with the agents on their floor, busiest first.
pub(super) fn departments(shell: &Value, hidden: &[String], now: OffsetDateTime) -> Value {
    let titles: std::collections::HashMap<_, _> = shell["projects"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|p| Some((p["id"].as_str()?, p["title"].as_str()?)))
        .collect();
    let mut agents: Vec<(u8, i64, Value, Option<String>)> = shell["threads"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|t| {
            let id = t["id"].as_str().filter(|id| valid_thread_id(id) && !hidden.iter().any(|h| h == id))?;
            if t["archivedAt"].is_string() || t["createdBy"] == "system" || t["lineage"]["sideChat"] == true {
                return None;
            }
            let state = status(t, now);
            let updated = at(&t["updatedAt"]);
            let recent = updated.is_some_and(|u| (now - u).whole_seconds() < RECENT_SECS);
            if state == "idle" && !recent {
                return None;
            }
            let last_line = t["latestVisibleMessage"]["text"]
                .as_str()
                .map(|text| clip(&super::agent_loop::one_line(super::captain::strip_context(text), 400), 120))
                .unwrap_or_default();
            let title = Some(clip(t["title"].as_str().unwrap_or(""), 80))
                .filter(|title| {
                    !matches!(title.to_lowercase().as_str(), "" | "arca chat" | "new chat" | "untitled" | "새 대화")
                })
                .unwrap_or_else(|| clip(&last_line, 80));
            let selection = &t["modelSelection"];
            let subagent = t["lineage"]["relationshipToParent"] == "subagent";
            let started = ["activityRunStartedAt", "latestRunStartedAt", "latestRunRequestedAt"]
                .iter()
                .find_map(|key| t[*key].as_str());
            let agent = json!({
                "id": id,
                "title": title,
                "model": selection["model"],
                "provider": selection.get("instanceId").unwrap_or(&t["providerInstanceId"]),
                "role": role(&title, &last_line),
                "status": state,
                "startedAt": started,
                "updatedAt": t["updatedAt"],
                "parentId": if subagent { t["lineage"]["parentThreadId"].clone() } else { Value::Null },
                "lastLine": last_line,
            });
            let project = t["projectId"].as_str().map(str::to_owned);
            Some((rank(state), -updated.map_or(0, |u| u.unix_timestamp()), agent, project))
        })
        .collect();
    agents.sort_by_key(|(rank, newest, ..)| (*rank, *newest));
    agents.truncate(MAX_AGENTS);

    let mut order: Vec<Option<String>> = Vec::new();
    let mut by_project: std::collections::HashMap<Option<String>, Vec<Value>> = Default::default();
    for (_, _, agent, project) in agents {
        if !by_project.contains_key(&project) {
            order.push(project.clone());
        }
        by_project.entry(project).or_default().push(agent);
    }
    // `agents` was sorted busiest first, so `order` already puts the busiest department first.
    let rows: Vec<Value> = order
        .into_iter()
        .map(|project| {
            let agents = by_project.remove(&project).unwrap_or_default();
            let title = project
                .as_deref()
                .and_then(|id| titles.get(id))
                .map(|t| clip(t, 60));
            json!({"id": project.as_deref().unwrap_or("loose"), "title": title, "agents": agents})
        })
        .collect();
    json!({ "departments": rows })
}

pub(super) async fn list(State(s): State<App>) -> Result<Json<Value>> {
    let shell = s.engine().await?.read("/api/orchestration/shell").await?;
    Ok(Json(departments(
        &shell,
        &s.hidden(),
        OffsetDateTime::now_utc(),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> OffsetDateTime {
        OffsetDateTime::parse(
            "2026-12-04T10:00:00Z",
            &time::format_description::well_known::Rfc3339,
        )
        .unwrap()
    }
    fn id(n: u8) -> String {
        format!("{n:02x}").repeat(32)
    }
    fn thread(n: u8, title: &str, project: &str, status: &str, updated: &str) -> Value {
        json!({
            "id": id(n), "projectId": project, "title": title, "status": status, "updatedAt": updated,
            "modelSelection": {"instanceId": "claudeAgent", "model": "claude-opus-5-5"},
            "lineage": {"parentThreadId": null, "relationshipToParent": null, "rootThreadId": id(n)},
            "latestVisibleMessage": {"text": "  done   with\nthe thing ", "role": "assistant"},
            "pendingRuntimeRequest": null, "archivedAt": null,
        })
    }

    #[test]
    fn roles_follow_the_title_then_the_last_line() {
        for (title, expected) in [
            ("Review the diff", "reviewer"),
            ("eval run 3", "reviewer"),
            ("verify checkout", "reviewer"),
            ("테스트 돌리기", "reviewer"),
            ("Render the reel", "content"),
            ("영상 편집", "content"),
            ("thumbnail pass", "content"),
            ("Research pricing", "researcher"),
            ("벤치마크 정리", "researcher"),
            ("Survey tools", "researcher"),
            ("Deploy to prod", "ops"),
            ("release notes", "ops"),
            ("CI is red", "ops"),
            ("인프라 점검", "ops"),
            ("Add dark mode", "builder"),
            ("Fix login", "builder"),
            ("", "builder"),
        ] {
            assert_eq!(role(title, ""), expected, "{title}");
        }
        // Whole words only for short keywords: "decision" and "specific" are not CI or QA.
        assert_eq!(role("decision log", ""), "builder");
        assert_eq!(role("a specific bug", ""), "builder");
        // The title wins; the last line only decides when the title has no hit.
        assert_eq!(role("Render intro", "review this"), "content");
        assert_eq!(role("Untitled", "please verify the build"), "reviewer");
    }

    #[test]
    fn status_covers_every_pose() {
        let n = now();
        let mut t = thread(1, "x", "p", "running", "2026-12-04T09:59:00Z");
        assert_eq!(status(&t, n), "working");
        t["pendingRuntimeRequest"] =
            json!({"kind": "approval", "createdAt": "2026-12-04T09:59:00Z"});
        assert_eq!(status(&t, n), "approval");
        t["pendingRuntimeRequest"] = json!({"kind": "auth_refresh"});
        assert_eq!(status(&t, n), "working");
        let mut t = thread(2, "x", "p", "failed", "2026-12-04T09:00:00Z");
        t["latestRunCompletedAt"] = json!("2026-12-04T09:00:00Z");
        assert_eq!(status(&t, n), "failed");
        t["lastVisitedAt"] = json!("2026-12-04T09:30:00Z");
        assert_eq!(status(&t, n), "idle", "seen failures stop being sad");
        let mut t = thread(3, "x", "p", "completed", "2026-12-04T09:59:30Z");
        t["latestRunCompletedAt"] = json!("2026-12-04T09:59:30Z");
        assert_eq!(status(&t, n), "done");
        t["latestRunCompletedAt"] = json!("2026-12-04T09:50:00Z");
        assert_eq!(status(&t, n), "idle");
        assert_eq!(
            status(&thread(4, "x", "p", "idle", "2026-12-04T09:00:00Z"), n),
            "idle"
        );
    }

    #[test]
    fn departments_group_by_project_busiest_first() {
        let mut sub = thread(
            5,
            "Verify the build",
            "p1",
            "running",
            "2026-12-04T09:59:50Z",
        );
        sub["lineage"] = json!({"parentThreadId": id(1), "relationshipToParent": "subagent", "rootThreadId": id(1)});
        let mut archived = thread(6, "old", "p1", "idle", "2026-12-04T09:00:00Z");
        archived["archivedAt"] = json!("2026-12-04T09:10:00Z");
        let mut system = thread(7, "sys", "p1", "idle", "2026-12-04T09:00:00Z");
        system["createdBy"] = json!("system");
        let mut side = thread(8, "side", "p1", "idle", "2026-12-04T09:00:00Z");
        side["lineage"]["sideChat"] = json!(true);
        let mut loose = thread(9, "Loose", "", "idle", "2026-12-04T09:00:00Z");
        loose["projectId"] = Value::Null;
        let shell = json!({
            "projects": [{"id": "p1", "title": "Arca app"}, {"id": "p2", "title": "Site"}],
            "threads": [
                thread(1, "Add dark mode", "p1", "idle", "2026-12-04T09:30:00Z"),
                thread(2, "Render the reel", "p2", "running", "2026-12-04T09:59:00Z"),
                sub, archived, system, side, loose,
                thread(10, "Ancient", "p2", "idle", "2026-11-01T09:00:00Z"),
                thread(11, "Bad id", "p2", "running", "2026-12-04T09:59:00Z"),
                {"id": "not-a-thread", "projectId": "p2", "title": "x", "status": "running", "updatedAt": "2026-12-04T09:59:00Z"},
            ],
        });
        let hidden = id(11);
        let out = departments(&shell, &[hidden], now());
        let rows = out["departments"].as_array().unwrap();
        let names: Vec<_> = rows
            .iter()
            .map(|d| {
                (
                    d["id"].as_str().unwrap(),
                    d["agents"].as_array().unwrap().len(),
                )
            })
            .collect();
        // Both p1 and p2 have a working agent; p1's is newer, so p1 comes first. Idle ones follow.
        assert_eq!(names, vec![("p1", 2), ("p2", 1), ("loose", 1)], "{out}");
        let p1 = &rows[0];
        assert_eq!(p1["title"], "Arca app");
        assert_eq!(
            p1["agents"][0]["id"],
            id(5),
            "the working sub-agent sits first"
        );
        assert_eq!(p1["agents"][0]["parentId"], id(1));
        assert_eq!(p1["agents"][0]["role"], "reviewer");
        assert_eq!(p1["agents"][0]["updatedAt"], "2026-12-04T09:59:50Z");
        assert_eq!(p1["agents"][1]["parentId"], Value::Null);
        assert_eq!(p1["agents"][1]["lastLine"], "done with the thing");
        assert_eq!(
            rows[2]["title"],
            Value::Null,
            "loose chats carry no department title"
        );
        assert_eq!(rows[2]["agents"][0]["title"], "Loose");
        assert_eq!(rows[1]["agents"][0]["role"], "content");
        assert_eq!(rows[1]["agents"][0]["model"], "claude-opus-5-5");
        assert_eq!(rows[1]["agents"][0]["provider"], "claudeAgent");
    }

    #[test]
    fn the_floor_is_capped() {
        let threads: Vec<_> = (0u8..=250)
            .map(|n| thread(n, "t", "p", "idle", "2026-12-04T09:00:00Z"))
            .collect();
        let out = departments(&json!({"projects": [], "threads": threads}), &[], now());
        assert_eq!(
            out["departments"][0]["agents"].as_array().unwrap().len(),
            MAX_AGENTS
        );
    }
}
