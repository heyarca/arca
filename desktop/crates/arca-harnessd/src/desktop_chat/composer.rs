//! The composer's `@` file picker and `/` menu: the engine's own workspace search and provider
//! command catalogs, always scoped to the folder the thread works in.
use super::*;
use std::path::{Component, Path as FsPath};

/// Most files one `@` query returns (the engine allows 200).
pub(super) const FILE_LIMIT: usize = 50;

#[derive(Deserialize)]
pub(super) struct Scope {
    #[serde(rename = "threadId")]
    thread: Option<String>,
    #[serde(rename = "projectId")]
    project: Option<String>,
    #[serde(default)]
    query: String,
    provider: Option<String>,
}

/// The folder the composer may name files in: the thread's worktree or project folder, or the
/// chosen project's folder before the first message. None for a new chat without a project.
async fn root(s: &App, q: &Scope) -> Result<Option<PathBuf>> {
    let folder = if let Some(id) = &q.thread {
        s.require_visible(id)?;
        let p = s.detail(id).await?;
        projects::folder(s, &p).await?
    } else if let Some(id) = &q.project {
        let shell = s.engine().await?.read("/api/orchestration/shell").await?;
        shell["projects"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|p| p["id"] == **id && p["archivedAt"].is_null())
            .and_then(|p| p["workspaceRoot"].as_str())
            .ok_or(Failure("unknown project"))?
            .to_owned()
    } else {
        return Ok(None);
    };
    let root = PathBuf::from(folder)
        .canonicalize()
        .map_err(|_| Failure("unknown workspace"))?;
    Ok(Some(root))
}

/// A search names files inside the folder; a rooted or parent path asks for one outside it.
fn file_query(q: &str) -> Result<&str> {
    let q = q.trim();
    if q.chars().count() > 256
        || q.starts_with(['/', '\\', '~'])
        || q.split(['/', '\\']).any(|part| part == "..")
    {
        return Err(Failure("files outside the workspace"));
    }
    Ok(q)
}

/// The engine's matches that are really inside `root`, at most `limit`, and whether more exist.
/// A symlink out of the folder, a parent path or an absolute path is dropped.
fn scoped(root: &FsPath, entries: &Value, limit: usize) -> (Vec<Value>, bool) {
    let mut rows = Vec::new();
    for e in entries.as_array().into_iter().flatten() {
        let (Some(path), Some(kind)) = (e["path"].as_str(), e["kind"].as_str()) else {
            continue;
        };
        let rel = FsPath::new(path);
        if !matches!(kind, "file" | "directory")
            || e["ignored"] == true
            || rel.components().any(|c| !matches!(c, Component::Normal(_)))
        {
            continue;
        }
        if !root
            .join(rel)
            .canonicalize()
            .is_ok_and(|real| real.starts_with(root))
        {
            continue;
        }
        if rows.len() == limit {
            return (rows, true);
        }
        rows.push(json!({"path":path,"kind":kind}));
    }
    (rows, false)
}

/// `GET /v3/chat/composer/files`: files and folders for an `@` mention.
pub(super) async fn files(
    State(s): State<App>,
    axum::extract::Query(q): axum::extract::Query<Scope>,
) -> Result<Json<Value>> {
    let query = file_query(&q.query)?;
    let Some(root) = root(&s, &q).await? else {
        return Ok(Json(json!({"entries":[],"truncated":false})));
    };
    let found = s
        .rpc()
        .await?
        .unary(
            "projects.searchEntries",
            &json!({"cwd":root,"query":query,"limit":FILE_LIMIT + 1}),
        )
        .await?;
    let (entries, more) = scoped(&root, &found["entries"], FILE_LIMIT);
    Ok(Json(
        json!({"entries":entries,"truncated":more || found["truncated"] == true}),
    ))
}

/// What a provider offers in `/`: its slash commands and the skills a person may invoke.
fn catalog_rows(p: &Value, commands: &Value, skills: &Value) -> Value {
    let commands = commands
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|c| {
            let name = c["name"].as_str()?;
            Some(json!({"name":name,"description":c["description"],"hint":c["input"]["hint"]}))
        })
        .collect::<Vec<_>>();
    let skills = skills
        .as_array()
        .into_iter()
        .flatten()
        // Claude `user-invocable: false` skills are for the agent only (T3 hides them too).
        .filter(|k| k["enabled"] == true && k["userInvocable"] != false)
        .filter_map(|k| {
            let name = k["name"].as_str()?;
            let label = k["displayName"].as_str().unwrap_or(name);
            // The menu shows the whole description under its list; the short one is a fallback.
            let nonblank = |v: &Value| v.as_str().is_some_and(|s| !s.trim().is_empty());
            let about = if nonblank(&k["description"]) {
                &k["description"]
            } else {
                &k["shortDescription"]
            };
            Some(json!({"name":name,"label":label,"description":about}))
        })
        .collect::<Vec<_>>();
    json!({"provider":p["instanceId"],"driver":p["driver"],"commands":commands,"skills":skills})
}

/// `GET /v3/chat/composer/commands`: the chosen provider's slash commands and skills, as the
/// engine scanned them for this folder, else its machine-wide lists.
pub(super) async fn commands(
    State(s): State<App>,
    axum::extract::Query(q): axum::extract::Query<Scope>,
) -> Result<Json<Value>> {
    let root = root(&s, &q).await?;
    let rpc = s.rpc().await?;
    let cfg = rpc.unary("server.getConfig", &json!({})).await?;
    let providers = cfg["providers"]
        .as_array()
        .ok_or(Failure("invalid provider catalog"))?;
    let chosen = providers
        .iter()
        .find(|p| {
            q.provider
                .as_deref()
                .is_some_and(|id| p["instanceId"] == id)
        })
        .or_else(|| providers.iter().find(|p| picker::can_run(p)));
    let Some(p) = chosen else {
        return Ok(Json(json!({"commands":[],"skills":[]})));
    };
    if let Some(cwd) = root {
        let scan = rpc
            .unary(
                "server.refreshProviders",
                &json!({"instanceId":p["instanceId"],"cwd":cwd,"workspaceSnapshotsOnDemand":true}),
            )
            .await;
        if let Ok(reply) = scan
            && let Some(snapshot) = reply["providers"][0]["workspaceSnapshots"]
                .as_array()
                .and_then(|a| a.first())
        {
            return Ok(Json(catalog_rows(
                p,
                &snapshot["slashCommands"],
                &snapshot["skills"],
            )));
        }
    }
    Ok(Json(catalog_rows(p, &p["slashCommands"], &p["skills"])))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn file_search_keeps_only_paths_inside_the_folder_and_caps_them() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().join("worktree");
        let outside = temp.path().join("secrets");
        std::fs::create_dir_all(root.join("src")).unwrap();
        std::fs::create_dir(&outside).unwrap();
        std::fs::write(outside.join("key.txt"), "x").unwrap();
        for i in 0..5 {
            std::fs::write(root.join(format!("src/f{i}.rs")), "").unwrap();
        }
        std::os::unix::fs::symlink(&outside, root.join("escape")).unwrap();
        let root = root.canonicalize().unwrap();
        let entries = json!([
            {"path":"src","kind":"directory"},
            {"path":"../secrets/key.txt","kind":"file"},
            {"path":outside.join("key.txt"),"kind":"file"},
            {"path":"escape/key.txt","kind":"file"},
            {"path":"escape","kind":"directory"},
            {"path":"./src/f0.rs","kind":"file"},
            {"path":"node_modules/x.js","kind":"file","ignored":true},
            {"path":"src/f0.rs","kind":"file"},
            {"path":"src/f1.rs","kind":"file"},
            {"path":"src/f2.rs","kind":"file"},
            {"path":"gone.rs","kind":"file"},
        ]);
        let (rows, more) = scoped(&root, &entries, 10);
        let paths: Vec<_> = rows.iter().map(|r| r["path"].as_str().unwrap()).collect();
        assert_eq!(paths, ["src", "src/f0.rs", "src/f1.rs", "src/f2.rs"]);
        assert!(!more);
        // The cap: three of four in-scope matches, and the caller learns more exist.
        let (rows, more) = scoped(&root, &entries, 3);
        assert_eq!(rows.len(), 3);
        assert!(more);
    }

    #[test]
    fn a_query_for_a_path_outside_the_folder_is_refused() {
        for outside in [
            "/etc/passwd",
            "../secrets",
            "src/../../x",
            "~/.ssh",
            "\\\\server",
        ] {
            assert!(file_query(outside).is_err(), "{outside}");
        }
        assert_eq!(file_query("  src/main  ").unwrap(), "src/main");
        assert_eq!(file_query("").unwrap(), "");
        assert!(file_query(&"a".repeat(257)).is_err());
    }

    #[test]
    fn the_menu_shows_commands_and_only_skills_a_person_may_invoke() {
        let p = json!({"instanceId":"claude","driver":"claudeAgent"});
        let rows = catalog_rows(
            &p,
            &json!([{"name":"review","description":"Review the diff","input":{"hint":"[target]"}},{"description":"no name"}]),
            &json!([
                {"name":"deploy","displayName":"Deploy","shortDescription":"Ship it","description":"Ship the build once every check passes","enabled":true,"path":"/s/deploy"},
                {"name":"off","enabled":false,"path":"/s/off"},
                {"name":"agent-only","enabled":true,"userInvocable":false,"path":"/s/a"},
                {"name":"plain","description":"Plain skill","enabled":true,"path":"/s/p"},
                {"name":"brief","shortDescription":"Only a short one","enabled":true,"path":"/s/b"},
                {"name":"blank","description":"  ","shortDescription":"Short instead","enabled":true,"path":"/s/blank"}
            ]),
        );
        // The full description, since the menu shows all of it; the short one only without it.
        assert_eq!(
            rows,
            json!({"provider":"claude","driver":"claudeAgent",
                "commands":[{"name":"review","description":"Review the diff","hint":"[target]"}],
                "skills":[{"name":"deploy","label":"Deploy","description":"Ship the build once every check passes"},
                    {"name":"plain","label":"plain","description":"Plain skill"},
                    {"name":"brief","label":"brief","description":"Only a short one"},
                    {"name":"blank","label":"blank","description":"Short instead"}]})
        );
    }
}
