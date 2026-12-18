//! Explicit, per-skill links from a project's Codex catalog into Claude's catalog.
mod files;

use super::*;
use axum::extract::Query;
use files::Workspace;
use projects::VisibleWorkspaceError;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Project {
    project_id: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Skill {
    name: String,
}

async fn in_workspace<T: Send + 'static>(
    root: String,
    failure: &'static str,
    operation: impl FnOnce(Workspace) -> rustix::io::Result<T> + Send + 'static,
) -> std::result::Result<T, VisibleWorkspaceError> {
    tokio::task::spawn_blocking(move || {
        let workspace =
            Workspace::open(root.into()).map_err(|_| VisibleWorkspaceError::RootUnavailable)?;
        operation(workspace).map_err(|_| Failure(failure).into())
    })
    .await
    .map_err(|_| Failure(failure))?
}

pub(super) async fn list(
    State(s): State<App>,
    Query(project): Query<Project>,
) -> std::result::Result<Response, VisibleWorkspaceError> {
    let root = projects::visible_workspace(&s, &project.project_id).await?;
    let catalog = in_workspace(root, "could not read project skill links", |workspace| {
        workspace.list()
    })
    .await?;
    Ok(Json(catalog).into_response())
}

pub(super) async fn link(
    State(s): State<App>,
    Query(project): Query<Project>,
    Json(skill): Json<Skill>,
) -> std::result::Result<Response, VisibleWorkspaceError> {
    if !files::valid_name(&skill.name) {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({"code":"badRequest","message":"invalid skill name"})),
        )
            .into_response());
    }
    let root = projects::visible_workspace(&s, &project.project_id).await?;
    let catalog = in_workspace(root, "could not link project skill", move |workspace| {
        workspace.link(&skill.name)
    })
    .await?;
    Ok(match catalog {
        Some(catalog) => Json(catalog).into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({"code":"notFound","message":"project skill not found"})),
        )
            .into_response(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn skill_links_do_not_run_if_the_project_root_cannot_open() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap().join("missing");
        let error = in_workspace(
            root.to_str().unwrap().into(),
            "test operation",
            |_| -> rustix::io::Result<()> { panic!("operation must not run without a workspace") },
        )
        .await
        .unwrap_err();
        let response = error.into_response();
        assert_eq!(response.status(), StatusCode::CONFLICT);
        let body = axum::body::to_bytes(response.into_body(), 256)
            .await
            .unwrap();
        assert_eq!(
            serde_json::from_slice::<Value>(&body).unwrap(),
            json!({"code":"unavailable","message":"project folder unavailable"})
        );
    }
}
