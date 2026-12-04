//! Explicit, per-skill links from a project's Codex catalog into Claude's catalog.
mod files;

use super::*;
use axum::extract::Query;
use files::Workspace;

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

pub(super) async fn list(State(s): State<App>, Query(project): Query<Project>) -> Result<Response> {
    let root = projects::visible_workspace(&s, &project.project_id).await?;
    let failure = "could not read project skill links";
    let catalog = tokio::task::spawn_blocking(move || Workspace::open(root.into())?.list())
        .await
        .map_err(|_| Failure(failure))?
        .map_err(|_| Failure(failure))?;
    Ok(Json(catalog).into_response())
}

pub(super) async fn link(
    State(s): State<App>,
    Query(project): Query<Project>,
    Json(skill): Json<Skill>,
) -> Result<Response> {
    if !files::valid_name(&skill.name) {
        return Ok((
            StatusCode::BAD_REQUEST,
            Json(json!({"code":"badRequest","message":"invalid skill name"})),
        )
            .into_response());
    }
    let root = projects::visible_workspace(&s, &project.project_id).await?;
    let catalog =
        tokio::task::spawn_blocking(move || Workspace::open(root.into())?.link(&skill.name))
            .await
            .map_err(|_| Failure("could not link project skill"))?
            .map_err(|_| Failure("could not link project skill"))?;
    Ok(match catalog {
        Some(catalog) => Json(catalog).into_response(),
        None => (
            StatusCode::NOT_FOUND,
            Json(json!({"code":"notFound","message":"project skill not found"})),
        )
            .into_response(),
    })
}
