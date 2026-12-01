use super::*;
use axum::extract::{DefaultBodyLimit, Query};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    fs,
    path::Path as FsPath,
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

mod capture;
mod inference;
mod notes;

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Preferences {
    #[serde(default)]
    disabled: bool,
}
#[derive(Clone, Default, Serialize, Deserialize)]
struct Choice {
    provider: Option<String>,
    model: Option<String>,
    #[serde(default)]
    timezone: String,
    #[serde(default)]
    date: String,
}
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Segment {
    start_ms: i64,
    end_ms: i64,
    channel: Option<String>,
    text: String,
}
#[derive(Clone, Serialize, Deserialize)]
struct Topic {
    title: String,
    body: String,
}
#[derive(Clone, Serialize, Deserialize)]
struct Promise {
    who: String,
    what: String,
    beneficiary: Option<String>,
    due: Option<String>,
    segment: usize,
    #[serde(default)]
    receipt: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
struct Notes {
    title: String,
    tldr: String,
    topics: Vec<Topic>,
    decisions: Vec<String>,
    promises: Vec<Promise>,
}
#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Phase {
    Queued,
    Downloading,
    Transcribing,
    TranscriptReady,
    Writing,
    Saving,
    Complete,
    Failed,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Meeting {
    id: Uuid,
    created_at: i64,
    phase: Phase,
    choice: Choice,
    segments: Vec<Segment>,
    provider: Option<String>,
    model: Option<String>,
    thread: Option<String>,
    notes: Option<Notes>,
    transcription_ms: u64,
    notes_ms: u64,
    duration_ms: u64,
    error: Option<String>,
}
struct Meetings {
    chat: App,
    dir: PathBuf,
    model_dir: PathBuf,
    recent: std::sync::RwLock<std::collections::BTreeMap<(i64, Uuid), Value>>,
    unreadable: std::sync::atomic::AtomicBool,
    worker: Mutex<()>,
    talk_worker: Mutex<Option<inference::TalkDecoder>>,
    capture: Mutex<Option<capture::Active>>,
}
type MeetingsApp = Arc<Meetings>;
fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}
fn read<T: DeserializeOwned>(path: &FsPath) -> Result<T> {
    serde_json::from_slice(&fs::read(path)?).map_err(|_| Failure("could not read meeting data"))
}
fn write(path: &FsPath, value: &impl Serialize) -> Result<()> {
    let temp = path.with_extension(format!("{}.tmp", Uuid::new_v4()));
    fs::write(
        &temp,
        serde_json::to_vec(value).map_err(|_| Failure("could not serialize meeting"))?,
    )?;
    fs::rename(temp, path)?;
    Ok(())
}
fn meeting_row(m: &Meeting) -> Value {
    json!({"id":m.id,"createdAt":m.created_at,"phase":m.phase,"title":m.notes.as_ref().map(|n|&n.title),"tldr":m.notes.as_ref().map(|n|&n.tldr),"durationMs":m.duration_ms,"provider":m.provider,"model":m.model})
}
impl Meetings {
    fn folder(&self, id: Uuid) -> PathBuf {
        self.dir.join(id.to_string())
    }
    fn save(&self, m: &Meeting) -> Result<()> {
        let mut rows = self
            .recent
            .write()
            .map_err(|_| Failure("could not index local meetings"))?;
        write(&self.folder(m.id).join("meeting.json"), m)?;
        rows.insert((m.created_at, m.id), meeting_row(m));
        Ok(())
    }
    fn get(&self, id: Uuid) -> Result<Meeting> {
        read(&self.folder(id).join("meeting.json"))
    }
    fn prefs(&self) -> Result<Preferences> {
        let path = self.dir.join("preferences.json");
        if path.try_exists()? {
            read(&path)
        } else {
            Ok(Preferences::default())
        }
    }
    fn ids(&self) -> Result<Vec<Uuid>> {
        Ok(fs::read_dir(&self.dir)?
            .filter_map(|e| Uuid::parse_str(e.ok()?.file_name().to_str()?).ok())
            .collect())
    }
    fn queue(self: &Arc<Self>, id: Uuid) {
        let app = self.clone();
        tokio::spawn(async move {
            let _guard = app.worker.lock().await;
            let Ok(mut meeting) = app.get(id) else { return };
            if !matches!(
                meeting.phase,
                Phase::Queued | Phase::Downloading | Phase::Transcribing | Phase::Saving
            ) {
                return;
            }
            if let Err(e) = process(&app, &mut meeting).await {
                meeting.phase = Phase::Failed;
                meeting.error = Some(e.0.into());
                if app.save(&meeting).is_err() {
                    eprintln!("Could not persist meeting failure");
                }
            }
        });
    }
    fn enqueue(self: &Arc<Self>, id: Uuid, choice: Choice) -> Result<()> {
        self.save(&Meeting {
            id,
            created_at: now(),
            phase: Phase::Queued,
            choice,
            segments: vec![],
            provider: None,
            model: None,
            thread: None,
            notes: None,
            transcription_ms: 0,
            notes_ms: 0,
            duration_ms: 0,
            error: None,
        })?;
        self.queue(id);
        Ok(())
    }
    fn brain(&self) -> &arca_brain::BrainStore {
        &self.chat.memory.store
    }
}
pub(super) fn router(chat: App) -> std::result::Result<Router, Error> {
    let dir = chat.state.join("meetings");
    fs::create_dir_all(&dir)?;
    let model_dir = chat
        .state
        .parent()
        .unwrap_or(&chat.state)
        .join("speech-models");
    let app = Arc::new(Meetings {
        chat,
        dir,
        model_dir,
        recent: Default::default(),
        unreadable: Default::default(),
        worker: Mutex::new(()),
        talk_worker: Mutex::new(None),
        capture: Mutex::new(None),
    });
    if let Ok(ids) = app.ids() {
        for id in ids {
            if !app.folder(id).join("meeting.json").is_file() {
                continue;
            }
            if let Ok(mut m) = app.get(id) {
                app.recent
                    .write()
                    .map_err(|_| Error::Config("could not index local meetings".into()))?
                    .insert((m.created_at, m.id), meeting_row(&m));
                if m.phase == Phase::Writing {
                    m.phase = Phase::Failed;
                    m.error=Some("Notes interrupted. Check the saved AI thread before requesting another run.".into());
                    app.save(&m)
                        .map_err(|_| Error::Config("could not recover meeting".into()))?;
                } else {
                    if matches!(
                        m.phase,
                        Phase::Queued | Phase::Downloading | Phase::Transcribing | Phase::Saving
                    ) {
                        app.queue(id);
                    }
                }
            } else {
                app.unreadable
                    .store(true, std::sync::atomic::Ordering::Relaxed);
            }
        }
    } else {
        app.unreadable
            .store(true, std::sync::atomic::Ordering::Relaxed);
    }
    Ok(Router::new()
        .route("/v3/talk/prepare", post(inference::prepare))
        .route(
            "/v3/talk/transcribe",
            post(inference::talk).layer(DefaultBodyLimit::max(520_000)),
        )
        .route("/v3/meetings", get(list))
        .route("/v3/meetings/recent", get(recent))
        .route(
            "/v3/meetings/import",
            post(import).layer(DefaultBodyLimit::max(128 * 1024 * 1024)),
        )
        .route("/v3/meetings/settings", get(settings).post(set_settings))
        .route("/v3/meetings/{id}", get(detail))
        .route("/v3/meetings/{id}/retry", post(retry))
        .route("/v3/meetings/capture/{action}", post(capture::command))
        .with_state(app))
}
async fn settings(State(s): State<MeetingsApp>) -> Result<Json<Preferences>> {
    Ok(Json(s.prefs()?))
}
async fn set_settings(
    State(s): State<MeetingsApp>,
    Json(p): Json<Preferences>,
) -> Result<Json<Preferences>> {
    write(&s.dir.join("preferences.json"), &p)?;
    Ok(Json(p))
}
async fn recent(State(s): State<MeetingsApp>) -> Result<Json<Vec<Value>>> {
    if s.unreadable.load(std::sync::atomic::Ordering::Relaxed) {
        return Err(Failure("could not read local meetings"));
    }
    Ok(Json(
        s.recent
            .read()
            .map_err(|_| Failure("could not read local meetings"))?
            .values()
            .rev()
            .take(3)
            .cloned()
            .collect(),
    ))
}
async fn list(State(s): State<MeetingsApp>) -> Result<Json<Value>> {
    let mut rows = vec![];
    let mut open = vec![];
    for id in s.ids()? {
        if !s.folder(id).join("meeting.json").is_file() {
            continue;
        }
        let m = s.get(id)?;
        if let Some(n) = &m.notes {
            for p in &n.promises {
                if let Some(receipt) = &p.receipt {
                    open.push((
                        receipt.clone(),
                        json!({"id":id,"createdAt":m.created_at,"promise":p}),
                    ));
                }
            }
        }
        rows.push(meeting_row(&m));
    }
    rows.sort_by_key(|v| std::cmp::Reverse(v["createdAt"].as_i64()));
    if !open.is_empty() {
        let ids = s
            .brain()
            .list_promises(None)
            .map_err(|_| Failure("could not read promise states"))?
            .into_iter()
            .filter(|p| p.status == arca_brain::PromiseStatus::Open)
            .map(|p| p.id)
            .collect::<std::collections::HashSet<_>>();
        open.retain(|(id, _)| ids.contains(id));
    }
    Ok(Json(
        json!({"meetings":rows,"promises":open.into_iter().map(|(_,v)|v).collect::<Vec<_>>()}),
    ))
}
async fn detail(State(s): State<MeetingsApp>, Path(id): Path<Uuid>) -> Result<Json<Value>> {
    let m = s.get(id)?;
    let downloaded = fs::metadata(s.model_dir.join("download.part")).map_or(0, |m| m.len());
    Ok(Json(
        json!({"meeting":m,"downloaded":downloaded,"total":inference::MODEL_BYTES}),
    ))
}
async fn import(
    State(s): State<MeetingsApp>,
    Query(choice): Query<Choice>,
    body: axum::body::Bytes,
) -> Result<Json<Uuid>> {
    let duration = inference::wav_duration(&body)?;
    if duration == 0 {
        return Err(Failure("empty audio"));
    }
    let id = Uuid::new_v4();
    let dir = s.folder(id);
    fs::create_dir(&dir)?;
    fs::write(dir.join("import.wav"), body)?;
    s.enqueue(id, choice)?;
    Ok(Json(id))
}
async fn retry(
    State(s): State<MeetingsApp>,
    Path(id): Path<Uuid>,
    Json(choice): Json<Choice>,
) -> Result<Json<Uuid>> {
    let _guard = s
        .worker
        .try_lock()
        .map_err(|_| Failure("a meeting is processing"))?;
    let mut m = s.get(id)?;
    if !matches!(m.phase, Phase::Failed | Phase::TranscriptReady) {
        return Err(Failure("meeting is already processing"));
    }
    m.choice.provider = choice.provider;
    m.choice.model = choice.model;
    m.phase = if m.notes.is_some() {
        Phase::Saving
    } else {
        Phase::Queued
    };
    m.error = None;
    s.save(&m)?;
    s.queue(id);
    Ok(Json(id))
}
async fn process(s: &MeetingsApp, m: &mut Meeting) -> Result<()> {
    if m.segments.is_empty() {
        inference::transcribe(s, m).await?;
    }
    if m.notes.is_none() {
        if s.prefs()?.disabled {
            m.phase = Phase::TranscriptReady;
            return s.save(m);
        }
        m.phase = Phase::Writing;
        s.save(m)?;
        let started = std::time::Instant::now();
        notes::generate(s, m).await?;
        m.notes_ms = started.elapsed().as_millis() as u64;
        m.phase = Phase::Saving;
        s.save(m)?;
    }
    notes::persist(s, m)?;
    m.phase = Phase::Complete;
    s.save(m)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn service(path: &FsPath) -> MeetingsApp {
        let memory = Arc::new(
            super::super::brain::Memory::open(
                &path.join("brain.sqlite3"),
                path.join("memory-thread"),
            )
            .unwrap(),
        );
        let chat = Arc::new(Service {
            voice_sessions: Default::default(),
            state: path.to_owned(),
            owner: "local".into(),
            binary: path.join("unused"),
            git_card_engine: false,
            checkpoint_writes: Default::default(),
            turns: Default::default(),
            engine: Mutex::new(None),
            idle: Default::default(),
            briefing: super::super::briefing::Briefing::for_tests(path, memory.clone(), "local"),
            memory,
        });
        Arc::new(Meetings {
            chat,
            dir: path.to_owned(),
            model_dir: path.join("models"),
            recent: Default::default(),
            unreadable: Default::default(),
            worker: Mutex::new(()),
            talk_worker: Mutex::new(None),
            capture: Mutex::new(None),
        })
    }
    fn fixture(s: &MeetingsApp) -> Meeting {
        let id = Uuid::new_v4();
        fs::create_dir(s.folder(id)).unwrap();
        Meeting {
            id,
            created_at: now(),
            phase: Phase::Saving,
            choice: Choice::default(),
            segments: vec![Segment {
                start_ms: 1200,
                end_ms: 4300,
                channel: None,
                text: "I will send the report.".into(),
            }],
            provider: Some("codex".into()),
            model: Some("example".into()),
            thread: None,
            notes: Some(Notes {
                title: "Review".into(),
                tldr: "Release this week.".into(),
                topics: vec![],
                decisions: vec!["We decided to ship.".into()],
                promises: vec![Promise {
                    who: "Mina".into(),
                    what: "Send report".into(),
                    beneficiary: Some("Alex".into()),
                    due: Some("2026-12-04".into()),
                    segment: 0,
                    receipt: None,
                }],
            }),
            transcription_ms: 10,
            notes_ms: 30,
            duration_ms: 5000,
            error: None,
        }
    }

    #[test]
    fn repeated_save_returns_one_receipted_promise_with_the_original_audio_span() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let mut m = fixture(&s);
        notes::persist(&s, &mut m).unwrap();
        let first = m.notes.as_ref().unwrap().promises[0]
            .receipt
            .clone()
            .unwrap();
        notes::persist(&s, &mut m).unwrap();
        let rows = s.brain().list_promises(None).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, first);
        assert_eq!(
            rows[0].source_span,
            arca_brain::SourceSpan::Audio {
                start_ms: 1200,
                end_ms: 4300
            }
        );
        assert_eq!(rows[0].due_local_date.as_deref(), Some("2026-12-04"));
    }

    #[tokio::test]
    async fn disabling_automatic_notes_preserves_the_transcript_without_an_engine() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let mut m = fixture(&s);
        m.notes = None;
        assert!(!s.prefs().unwrap().disabled);
        write(
            &s.dir.join("preferences.json"),
            &Preferences { disabled: true },
        )
        .unwrap();
        process(&s, &mut m).await.unwrap();
        let saved = s.get(m.id).unwrap();
        assert!(saved.phase == Phase::TranscriptReady);
        assert_eq!(saved.segments.len(), 1);
        assert!(s.chat.engine.lock().await.is_none());
    }
    #[test]
    fn only_import_mono_pcm16_wav_with_complete_data() {
        let mut wav = arca_audio::transcribe::encode_wav(&[0; 16000]).unwrap();
        assert_eq!(inference::wav_duration(&wav).unwrap(), 1000);
        wav[22] = 2;
        assert!(inference::wav_duration(&wav).is_err());
        wav[22] = 1;
        wav.pop();
        assert!(inference::wav_duration(&wav).is_err());
    }
}
