//! Forwards three authenticated chat operations to the same router used by Electron.
use axum::{
    Json, Router,
    body::{Body, to_bytes},
    http::{Request, StatusCode},
    routing::post,
};
use futures_util::{SinkExt, StreamExt};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::LazyLock,
    time::{Duration, Instant},
};
use tokio::{
    sync::{broadcast, mpsc, watch},
    task::JoinSet,
};
use tokio_tungstenite::{
    connect_async,
    tungstenite::{Message, client::IntoClientRequest},
};
use tower::ServiceExt;

const DEFAULT_RELAY: &str = "wss://arca-phone-link-test.arca-labs.workers.dev/host";
static EVENTS: LazyLock<broadcast::Sender<Value>> = LazyLock::new(|| broadcast::channel(128).0);

/// Called only by the desktop-chat process for this account. Never copy engine payload text.
pub fn observe(kind: &str, thread: &str, payload: &Value) {
    let notification = match (kind, payload["status"].as_str()) {
        ("run.updated", Some("completed" | "cancelled" | "failed" | "interrupted")) => "finished",
        ("runtime-request.created" | "runtime-request.updated", Some("pending"))
            if payload["responseCapability"]["type"] == "live" =>
        {
            "approval"
        }
        _ => return,
    };
    let Some(event) = payload["id"].as_str() else {
        return;
    };
    let _ = EVENTS.send(json!({"type":"event","kind":notification,"thread":thread,"event":event}));
}

#[derive(Clone, Deserialize)]
struct Lease {
    token: String,
    account: String,
    #[serde(skip)]
    refreshed: Option<Instant>,
}

/// Mount behind the existing caller-bearer middleware, on the account-specific desktop-chat instance.
pub fn routes(chat: Router, owner: String) -> Router {
    let (tx, rx) = watch::channel(None);
    tokio::spawn(run(chat.clone(), owner.clone(), rx));
    Router::new().route("/phone-link/session",post(move |Json(input):Json<Option<Lease>>| async move {
        if input.as_ref().is_some_and(|l| l.account != owner || owner=="local" || !l.token.starts_with("d1.") || l.token.len()>512) {
            return StatusCode::FORBIDDEN
        }
        tx.send_replace(input.map(|l|Lease{refreshed:Some(Instant::now()),..l})); StatusCode::NO_CONTENT
    })).route("/phone-link/test-finished",post(move ||async move{
        let Ok(rows)=read_json(&chat,"/v3/chat/threads").await else {return StatusCode::SERVICE_UNAVAILABLE};
        let Some(id)=rows.get(0).and_then(|r|r["id"].as_str()) else{return StatusCode::NOT_FOUND};
        if EVENTS.send(json!({"type":"event","thread":id,"kind":"finished","event":uuid::Uuid::new_v4().to_string()})).is_err(){
            return StatusCode::SERVICE_UNAVAILABLE
        }
        StatusCode::ACCEPTED
    }))
}

fn credential(rx: &watch::Receiver<Option<Lease>>) -> Option<String> {
    rx.borrow()
        .as_ref()
        .filter(|l| {
            l.refreshed
                .is_some_and(|at| at.elapsed() < Duration::from_secs(45))
        })
        .map(|l| l.token.clone())
}

async fn run(chat: Router, owner: String, mut lease: watch::Receiver<Option<Lease>>) {
    let url = std::env::var("ARCA_PHONE_RELAY_WSS").unwrap_or_else(|_| DEFAULT_RELAY.into());
    if !url.starts_with("wss://") {
        return;
    }
    let mut events = EVENTS.subscribe();
    let mut pending = HashMap::<String, (Value, Instant)>::new();
    loop {
        let Some(token) = credential(&lease) else {
            pending.clear();
            events = EVENTS.subscribe();
            if lease.changed().await.is_err() {
                return;
            }
            continue;
        };
        let Ok(mut req) = url.as_str().into_client_request() else {
            return;
        };
        let (Ok(header), Ok(account)) = (token.parse(), owner.parse()) else {
            return;
        };
        req.headers_mut().insert("x-arca-device", header);
        req.headers_mut().insert("x-expected-account", account);
        if let Ok(Ok((mut ws, _))) =
            tokio::time::timeout(Duration::from_secs(10), connect_async(req)).await
        {
            let mut tick = tokio::time::interval(Duration::from_secs(5));
            let start = Instant::now();
            let (tx, mut rx) = mpsc::channel::<Value>(64);
            let mut tasks = JoinSet::new();
            let mut replay = pending
                .values()
                .filter(|(_, at)| at.elapsed() < Duration::from_secs(900))
                .map(|(v, _)| v.clone())
                .collect::<Vec<_>>();
            loop {
                if credential(&lease).as_deref() != Some(&token)
                    || start.elapsed() >= Duration::from_secs(285)
                {
                    break;
                }
                let frame = if let Some(v) = replay.pop() {
                    v
                } else {
                    tokio::select! {
                        _=tick.tick()=>{pending.retain(|_,(_,at)|at.elapsed()<Duration::from_secs(900));continue},
                        change=lease.changed()=>{if change.is_err(){return}continue},
                        Some(_)=tasks.join_next()=>continue,
                        Some(frame)=rx.recv()=>frame,
                        event=events.recv()=>match event{Ok(e)=>{
                            if pending.len()<1024 {pending.insert(e["event"].to_string(),(e.clone(),Instant::now()));}
                            e
                        },Err(_) =>continue},
                        received=ws.next()=>match received{
                            Some(Ok(Message::Text(raw)))=>{
                                let Ok(msg)=serde_json::from_str::<Value>(&raw)else{break};
                                if msg["type"]=="queued"{pending.remove(&msg["event"].to_string());continue}
                                if msg["type"]=="leave"{continue}
                                if tasks.len()>=32{json!({"type":"error","channel":msg["channel"],"request":msg["request"]})}
                                else{
                                    let chat=chat.clone();let tx=tx.clone();
                                    tasks.spawn(async move {if respond(&chat,&msg,&tx).await.is_err(){
                                        let _=tx.send(json!({"type":"error","channel":msg["channel"],"request":msg["request"]})).await;
                                    }});
                                    continue
                                }
                            },
                            Some(Ok(Message::Ping(_)|Message::Pong(_)))=>continue, _=>break
                        }
                    }
                };
                if credential(&lease).as_deref() != Some(&token)
                    || ws.send(Message::text(frame.to_string())).await.is_err()
                {
                    break;
                }
            }
            let _ = ws.close(None).await;
        }
        tokio::select! {_=tokio::time::sleep(Duration::from_secs(3))=>{},change=lease.changed()=>if change.is_err(){return}}
    }
}

async fn read_json(chat: &Router, path: &str) -> Result<Value, ()> {
    let resp = chat
        .clone()
        .oneshot(Request::get(path).body(Body::empty()).map_err(|_| ())?)
        .await
        .unwrap();
    if !resp.status().is_success() {
        return Err(());
    }
    serde_json::from_slice(
        &to_bytes(resp.into_body(), 8 * 1024 * 1024)
            .await
            .map_err(|_| ())?,
    )
    .map_err(|_| ())
}

async fn respond(chat: &Router, msg: &Value, tx: &mpsc::Sender<Value>) -> Result<(), ()> {
    let frame = |kind: &str, mut body: Value| {
        body["channel"] = msg["channel"].clone();
        body["request"] = msg["request"].clone();
        body["type"] = kind.into();
        body
    };
    let thread = msg["thread"].as_str().unwrap_or_default();
    if msg["type"] != "list"
        && (thread.len() != 64 || !thread.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err(());
    }
    let path = format!("/v3/chat/threads/{thread}");
    let value = match msg["type"].as_str() {
        Some("list") => {
            let rows = read_json(chat, "/v3/chat/threads").await?;
            let threads = rows
                .as_array()
                .ok_or(())?
                .iter()
                .map(|r| json!({"id":r["id"],"title":r["title"].as_str().unwrap_or("Mac chat")}))
                .collect::<Vec<_>>();
            frame("threads", json!({"threads":threads}))
        }
        Some("open") => {
            let row = read_json(chat, &path).await?;
            let messages = row["messages"]
                .as_array()
                .ok_or(())?
                .iter()
                .map(|m| json!({"id":m["id"],"role":m["role"],"text":m["markdown"]}))
                .collect::<Vec<_>>();
            frame("snapshot", json!({"messages":messages}))
        }
        Some("send") => {
            let req = Request::post(format!("{path}/messages"))
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"text":msg["text"],"messageId":msg["request"]}).to_string(),
                ))
                .map_err(|_| ())?;
            let res = chat.clone().oneshot(req).await.unwrap();
            if !res.status().is_success() {
                return Err(());
            }
            let mut stream = res.into_body().into_data_stream();
            let mut bytes = Vec::new();
            while let Some(chunk) = stream.next().await {
                bytes.extend_from_slice(&chunk.map_err(|_| ())?);
                if bytes.len() > 1024 * 1024 {
                    return Err(());
                }
                while let Some(end) = bytes.windows(2).position(|b| b == b"\n\n") {
                    let block = bytes.drain(..end + 2).collect::<Vec<_>>();
                    let text = std::str::from_utf8(&block).map_err(|_| ())?;
                    let kind = text
                        .lines()
                        .find_map(|l| l.strip_prefix("event:"))
                        .map(str::trim);
                    let Some(data) = text.lines().find_map(|l| l.strip_prefix("data:")) else {
                        continue;
                    };
                    match kind {
                        Some("done" | "reply") => {
                            let value: Value = serde_json::from_str(data).map_err(|_| ())?;
                            tx.send(frame("reply", json!({"text":value["markdown"]})))
                                .await
                                .map_err(|_| ())?;
                            if kind == Some("done") {
                                tx.send(frame("done", json!({}))).await.map_err(|_| ())?;
                                return Ok(());
                            }
                        }
                        Some("failure") => return Err(()),
                        _ => {}
                    }
                }
            }
            return Err(());
        }
        _ => return Err(()),
    };
    tx.send(value).await.map_err(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::routing::get;

    #[tokio::test]
    async fn translates_engine_routes_and_streams_complete_revisions() {
        let id = "a".repeat(64);
        let thread = id.clone();
        let chat = Router::new()
            .route("/v3/chat/threads", get(move || async move {
                Json(json!([{"id":thread,"title":"Synthetic"}]))
            }))
            .route("/v3/chat/threads/{id}", get(||async {
                Json(json!({"messages":[{"id":"m1","role":"user","markdown":"Hi"}]}))
            }))
            .route("/v3/chat/threads/{id}/messages",post(|Json(body):Json<Value>|async move {
                assert_eq!(body["messageId"],"r");
                assert_eq!(body["text"],"Hi");
                "event: reply\ndata: {\"markdown\":\"O\"}\n\nevent: done\ndata: {\"markdown\":\"OK\"}\n\n"
            }));
        let (tx, mut rx) = mpsc::channel(8);
        for kind in ["list", "open", "send"] {
            respond(
                &chat,
                &json!({"type":kind,"request":"r","channel":"c","thread":id,"text":"Hi"}),
                &tx,
            )
            .await
            .unwrap();
        }
        assert_eq!(rx.recv().await.unwrap()["threads"][0]["id"], id);
        assert_eq!(rx.recv().await.unwrap()["messages"][0]["text"], "Hi");
        for text in ["O", "OK"] {
            assert_eq!(rx.recv().await.unwrap()["text"], text);
        }
        assert_eq!(rx.recv().await.unwrap()["type"], "done");
    }

    #[test]
    fn only_terminal_runs_and_live_pending_requests_emit_private_events() {
        let mut rx = EVENTS.subscribe();
        for (name, status, kind) in [
            ("run.updated", "completed", "finished"),
            ("runtime-request.created", "pending", "approval"),
        ] {
            observe(
                name,
                "thread",
                &json!({"id":"event","status":status,"responseCapability":{"type":"live"},"text":"private"}),
            );
            assert_eq!(
                rx.try_recv().unwrap(),
                json!({"type":"event","kind":kind,"event":"event","thread":"thread"})
            );
        }
        observe(
            "message.updated",
            "thread",
            &json!({"id":"message","text":"private"}),
        );
        assert!(rx.try_recv().is_err());
    }
}
