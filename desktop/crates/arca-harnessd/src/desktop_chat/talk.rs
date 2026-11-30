//! Talk owns a tool-free conversation. Project messages always use the ordinary chat route.
use super::*;
use axum::response::sse::{Event, KeepAlive, Sse};
use std::{collections::HashMap, convert::Infallible, process::Stdio};
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines},
    process::{Child, ChildStdin, ChildStdout, Command},
    sync::{mpsc, watch},
};
use tokio_stream::wrappers::ReceiverStream;

pub(super) type Sessions = Mutex<HashMap<String, Session>>;
pub(super) struct Session {
    voice: Arc<Mutex<Voice>>,
    close: watch::Sender<()>,
}
pub(super) struct Voice {
    process: Child,
    input: ChildStdin,
    output: Lines<BufReader<ChildStdout>>,
}
impl Voice {
    async fn read(&mut self) -> Result<Value> {
        let line = tokio::time::timeout(Duration::from_secs(60), self.output.next_line())
            .await
            .map_err(|_| Failure("voice provider timed out"))??
            .ok_or(Failure("voice provider disconnected"))?;
        serde_json::from_str(&line).map_err(|_| Failure("invalid voice response"))
    }
}

#[derive(Default, Deserialize)]
pub(super) struct Open {
    #[serde(default)]
    provider: Option<String>,
    #[serde(default)]
    model: Option<String>,
    #[serde(default, rename = "reasoningLevel")]
    effort: Option<String>,
}

pub(super) async fn open(State(s): State<App>, input: Option<Json<Open>>) -> Result<Json<Value>> {
    // Only the user's native Codex login is shared with the tool-free helper.
    let rpc = s.rpc().await?;
    let saved = input.map(|Json(input)| input).unwrap_or_default();
    let mut candidates = vec![("gpt-6-luna", Some("low"))];
    if saved.provider.as_deref() == Some("codex")
        && let Some(model) = saved
            .model
            .as_deref()
            .filter(|model| *model != "gpt-6-luna")
    {
        candidates.push((model, saved.effort.as_deref()));
    }
    let id = random_id();
    for (model, effort) in candidates {
        let selection = Selection {
            provider: Some("codex".into()),
            model: Some(model.into()),
            reasoning: effort.map(str::to_owned),
            subscription_only: true,
            ..Default::default()
        };
        if choose(&rpc, &selection).await.is_err() {
            continue;
        }
        let (mut voice, ready) = match start(&id, &s.state, model, effort).await {
            Ok(voice) => voice,
            Err(Failure("voice subscription unavailable")) => continue,
            Err(error) => return Err(error),
        };
        if voice.process.try_wait()?.is_some() {
            continue;
        }
        let mut sessions = s.voice_sessions.lock().await;
        sessions.retain(|_, entry| {
            entry.voice.try_lock().map_or(true, |mut voice| {
                matches!(voice.process.try_wait(), Ok(None))
            })
        });
        let (close, _) = watch::channel(());
        sessions.insert(
            id.clone(),
            Session {
                voice: Arc::new(Mutex::new(voice)),
                close,
            },
        );
        return Ok(Json(json!({"id":id,"warmup":ready})));
    }
    Err(Failure("voice subscription unavailable"))
}

async fn start(
    id: &str,
    state: &std::path::Path,
    model: &str,
    effort: Option<&str>,
) -> Result<(Voice, Value)> {
    let helper = std::env::current_exe()?.with_file_name("arca-talk-model");
    let mut child = Command::new(helper)
        .arg(id)
        .arg(model)
        .args(effort)
        .current_dir(state)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| Failure("install the Talk model helper"))?;
    let mut voice = Voice {
        input: child
            .stdin
            .take()
            .ok_or(Failure("voice input unavailable"))?,
        output: BufReader::new(
            child
                .stdout
                .take()
                .ok_or(Failure("voice output unavailable"))?,
        )
        .lines(),
        process: child,
    };
    let ready = voice.read().await?;
    if ready["ready"] != true {
        return Err(Failure("voice subscription unavailable"));
    }
    Ok((voice, ready))
}

pub(super) async fn close(State(s): State<App>, Path(id): Path<String>) -> Json<Value> {
    // Dropping the sole sender wakes any in-flight read; idle children die on drop.
    s.voice_sessions.lock().await.remove(&id);
    Json(Value::Null)
}

#[derive(Deserialize)]
pub(super) struct Utterance {
    text: String,
    #[serde(rename = "summaryLanguage")]
    summary_language: Option<String>,
}

pub(super) async fn turn(
    State(s): State<App>,
    Path(id): Path<String>,
    Json(input): Json<Utterance>,
) -> Result<Response> {
    let turn = s.admit_turn()?;
    if input.text.trim().is_empty() || input.text.len() > 8192 {
        return Err(Failure("invalid voice message"));
    }
    let (voice, mut closed) = {
        let sessions = s.voice_sessions.lock().await;
        let session = sessions.get(&id).ok_or(Failure("Talk session closed"))?;
        (Arc::clone(&session.voice), session.close.subscribe())
    };
    let mut voice = voice
        .try_lock_owned()
        .map_err(|_| Failure("Talk is already answering"))?;
    voice
        .input
        .write_all(
            (json!({"text":input.text, "summaryLanguage":input.summary_language}).to_string()
                + "\n")
                .as_bytes(),
        )
        .await?;
    voice.input.flush().await?;
    let (tx, rx) = mpsc::channel::<std::result::Result<Event, Infallible>>(16);
    tokio::spawn(async move {
        let _turn = turn;
        loop {
            let packet = tokio::select! {
                _ = tx.closed() => break,
                _ = closed.changed() => break,
                packet = voice.read() => packet,
            };
            let (kind, data) = match packet {
                Ok(p) if p["done"] == true && p["work"] == true => ("work", Value::Null),
                Ok(p) if p["done"] == true => ("done", Value::Null),
                Ok(p) if p["delta"].is_string() => ("text", p["delta"].clone()),
                _ => ("failure", Value::Null),
            };
            if tx
                .send(Ok(Event::default().event(kind).data(data.to_string())))
                .await
                .is_err()
            {
                break;
            }
            if matches!(kind, "done" | "work") {
                return;
            }
            if kind == "failure" {
                break;
            }
        }
        let _ = voice.process.start_kill();
        drop(voice);
        s.voice_sessions.lock().await.remove(&id);
    });
    Ok(Sse::new(ReceiverStream::new(rx))
        .keep_alive(KeepAlive::default())
        .into_response())
}
