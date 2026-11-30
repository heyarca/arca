//! The thread's terminal: the engine's own PTY sessions (terminal.attach/write/resize), relayed
//! to the renderer as Server-Sent Events. Up to eight PTYs in the thread's folder.
use super::*;
use axum::extract::Query;
use axum::response::sse::{Event, KeepAlive, Sse};
use std::convert::Infallible;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

/// Fixed slots bound the number of PTYs even across concurrent clients and daemon restarts.
fn terminal_id(slot: u8) -> Result<String> {
    match slot {
        0 => Ok("arca".into()), // Reattach terminals from older clients.
        1..=7 => Ok(format!("arca-{slot}")),
        _ => Err(Failure("invalid terminal tab")),
    }
}
/// Terminals opened with no chat open run in the scratch folder under this engine thread id.
const SCRATCH: &str = "scratch";

/// The engine thread id and folder for a terminal: the chat thread's folder, or Scratch.
async fn place(s: &App, id: &str) -> Result<(String, String)> {
    if id == SCRATCH || id.starts_with("project:") {
        let project_id = if let Some(project) = id.strip_prefix("project:") {
            json!(project)
        } else {
            s.rpc()
                .await?
                .unary("projects.ensureScratch", &json!({}))
                .await?["projectId"]
                .clone()
        };
        let shell = s.engine().await?.read("/api/orchestration/shell").await?;
        let root = shell["projects"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|p| p["id"] == project_id)
            .and_then(|p| p["workspaceRoot"].as_str())
            .ok_or(Failure("project folder unavailable"))?
            .to_owned();
        return Ok((format!("arca-{id}"), root));
    }
    let p = s.detail(id).await?;
    Ok((id.to_owned(), projects::folder(s, &p).await?))
}

#[derive(Deserialize)]
pub(super) struct Size {
    #[serde(default)]
    slot: u8,
    #[serde(default)]
    resume: bool,
    cols: u16,
    rows: u16,
}

pub(super) async fn stream(
    State(s): State<App>,
    Path(id): Path<String>,
    Query(size): Query<Size>,
) -> Result<Response> {
    let terminal = terminal_id(size.slot)?;
    let (thread, cwd) = place(&s, &id).await?;
    let mut rpc = s
        .rpc()
        .await?
        .stream(
            "terminal.attach",
            &json!({"threadId":thread,"terminalId":terminal,"cwd":cwd,"cols":size.cols.clamp(20, 400),"rows":size.rows.clamp(5, 200),"resume":size.resume,"restartIfNotRunning":!size.resume}),
        )
        .await?;
    let (tx, rx) = mpsc::channel::<std::result::Result<Event, Infallible>>(256);
    tokio::spawn(async move {
        loop {
            let Some(item) = next_attached(&tx, rpc.next()).await else {
                return;
            };
            let frame = match item {
                Ok(v) => Event::default().event("terminal").data(v.to_string()),
                Err(_) => Event::default()
                    .event("failure")
                    .data("\"terminal stream failed\""),
            };
            // The renderer went away: dropping the stream interrupts the attach.
            if tx.send(Ok(frame)).await.is_err() {
                return;
            }
        }
    });
    Ok(Sse::new(ReceiverStream::new(rx))
        .keep_alive(KeepAlive::default())
        .into_response())
}

async fn next_attached<T, U>(
    tx: &mpsc::Sender<T>,
    next: impl Future<Output = Option<U>>,
) -> Option<U> {
    tokio::select! {
        _ = tx.closed() => None,
        item = next => item,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn threads_have_eight_distinct_slots_including_the_legacy_pty() {
        let ids: std::collections::HashSet<_> =
            (0..=u8::MAX).filter_map(|n| terminal_id(n).ok()).collect();
        assert_eq!(ids.len(), 8);
        assert!(ids.contains("arca"));
        assert!(terminal_id(8).is_err());
    }

    #[tokio::test]
    async fn closing_a_quiet_terminal_releases_the_forwarder() {
        let (tx, rx) = mpsc::channel::<()>(1);
        let join = tokio::spawn(async move {
            next_attached(&tx, std::future::pending::<Option<Value>>()).await
        });
        tokio::task::yield_now().await;
        assert!(!join.is_finished());
        drop(rx);
        assert!(
            tokio::time::timeout(Duration::from_secs(1), join)
                .await
                .unwrap()
                .unwrap()
                .is_none()
        );
    }
}

#[derive(Deserialize)]
pub(super) struct Write {
    #[serde(default)]
    slot: u8,
    data: String,
}

pub(super) async fn write(
    State(s): State<App>,
    Path(id): Path<String>,
    Json(input): Json<Write>,
) -> Result<Json<Value>> {
    if input.data.is_empty() || input.data.len() > 64 * 1024 {
        return Err(Failure("invalid terminal input"));
    }
    let terminal = terminal_id(input.slot)?;
    let (thread, _) = place(&s, &id).await?;
    s.rpc()
        .await?
        .unary(
            "terminal.write",
            &json!({"threadId":thread,"terminalId":terminal,"data":input.data}),
        )
        .await?;
    Ok(Json(Value::Null))
}

pub(super) async fn resize(
    State(s): State<App>,
    Path(id): Path<String>,
    Json(size): Json<Size>,
) -> Result<Json<Value>> {
    let terminal = terminal_id(size.slot)?;
    let (thread, _) = place(&s, &id).await?;
    s.rpc()
        .await?
        .unary(
            "terminal.resize",
            &json!({"threadId":thread,"terminalId":terminal,"cols":size.cols.clamp(20, 400),"rows":size.rows.clamp(5, 200)}),
        )
        .await?;
    Ok(Json(Value::Null))
}

#[derive(Deserialize)]
pub(super) struct Close {
    slot: u8,
}

pub(super) async fn close(
    State(s): State<App>,
    Path(id): Path<String>,
    Json(input): Json<Close>,
) -> Result<Json<Value>> {
    let terminal = terminal_id(input.slot)?;
    let (thread, _) = place(&s, &id).await?;
    s.rpc()
        .await?
        .unary(
            "terminal.close",
            &json!({
                "threadId":thread,"terminalId":terminal,"deleteHistory":true
            }),
        )
        .await?;
    Ok(Json(Value::Null))
}
