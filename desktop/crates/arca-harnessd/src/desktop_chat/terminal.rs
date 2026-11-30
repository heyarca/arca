//! The thread's terminal: the engine's own PTY sessions (terminal.attach/write/resize), relayed
//! to the renderer as Server-Sent Events. One terminal per chat thread, in the thread's folder.
use super::*;
use axum::extract::Query;
use axum::response::sse::{Event, KeepAlive, Sse};
use std::convert::Infallible;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

const TERMINAL: &str = "arca";
/// Terminals opened with no chat open run in the scratch folder under this engine thread id.
const SCRATCH: &str = "scratch";

/// The engine thread id and folder for a terminal: the chat thread's folder, or Scratch.
async fn place(s: &App, id: &str) -> Result<(String, String)> {
    if id == SCRATCH {
        let scratch = s
            .rpc()
            .await?
            .unary("projects.ensureScratch", &json!({}))
            .await?;
        let shell = s.engine().await?.read("/api/orchestration/shell").await?;
        let root = shell["projects"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|p| p["id"] == scratch["projectId"])
            .and_then(|p| p["workspaceRoot"].as_str())
            .ok_or(Failure("scratch folder unavailable"))?
            .to_owned();
        return Ok((format!("arca-{SCRATCH}"), root));
    }
    let p = s.detail(id).await?;
    Ok((id.to_owned(), projects::folder(s, &p).await?))
}

#[derive(Deserialize)]
pub(super) struct Size {
    cols: u16,
    rows: u16,
}

pub(super) async fn stream(
    State(s): State<App>,
    Path(id): Path<String>,
    Query(size): Query<Size>,
) -> Result<Response> {
    let (thread, cwd) = place(&s, &id).await?;
    let mut rpc = s
        .rpc()
        .await?
        .stream(
            "terminal.attach",
            &json!({"threadId":thread,"terminalId":TERMINAL,"cwd":cwd,"cols":size.cols.clamp(20, 400),"rows":size.rows.clamp(5, 200),"restartIfNotRunning":true}),
        )
        .await?;
    let (tx, rx) = mpsc::channel::<std::result::Result<Event, Infallible>>(256);
    tokio::spawn(async move {
        while let Some(item) = rpc.next().await {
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

#[derive(Deserialize)]
pub(super) struct Write {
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
    let (thread, _) = place(&s, &id).await?;
    s.rpc()
        .await?
        .unary(
            "terminal.write",
            &json!({"threadId":thread,"terminalId":TERMINAL,"data":input.data}),
        )
        .await?;
    Ok(Json(Value::Null))
}

pub(super) async fn resize(
    State(s): State<App>,
    Path(id): Path<String>,
    Json(size): Json<Size>,
) -> Result<Json<Value>> {
    let (thread, _) = place(&s, &id).await?;
    s.rpc()
        .await?
        .unary(
            "terminal.resize",
            &json!({"threadId":thread,"terminalId":TERMINAL,"cols":size.cols.clamp(20, 400),"rows":size.rows.clamp(5, 200)}),
        )
        .await?;
    Ok(Json(Value::Null))
}
