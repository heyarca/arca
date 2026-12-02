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
        // Where production keeps them (`<state>/meetings`), which is also
        // where Memory reads a meeting back for its pages.
        let dir = path.join("meetings");
        fs::create_dir_all(&dir).unwrap();
        Arc::new(Meetings {
            chat,
            dir,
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

    fn set_promise(m: &mut Meeting, who: &str, beneficiary: Option<&str>, what: &str) {
        let p = &mut m.notes.as_mut().unwrap().promises[0];
        p.who = who.into();
        p.beneficiary = beneficiary.map(str::to_owned);
        p.what = what.into();
    }

    #[test]
    fn a_later_meeting_that_writes_a_name_in_another_case_saves_to_the_same_person() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let mut first = fixture(&s);
        notes::persist(&s, &mut first).unwrap();
        let mut second = fixture(&s);
        set_promise(&mut second, "mina", Some("alex"), "Book the venue");
        notes::persist(&s, &mut second).unwrap();
        let mut third = fixture(&s);
        set_promise(&mut third, "김 민아", None, "회의록 공유");
        notes::persist(&s, &mut third).unwrap();
        let mut fourth = fixture(&s);
        set_promise(&mut fourth, "김  민아 ", None, "견적서 보내기");
        notes::persist(&s, &mut fourth).unwrap();
        let rows = s.brain().list_promises(None).unwrap();
        assert_eq!(rows.len(), 4);
        let by_action = |a: &str| rows.iter().find(|r| r.action == a).unwrap();
        assert_eq!(
            by_action("Send report").promisor_id,
            by_action("Book the venue").promisor_id
        );
        assert_eq!(
            by_action("Send report").beneficiary_id,
            by_action("Book the venue").beneficiary_id
        );
        assert_eq!(
            by_action("회의록 공유").promisor_id,
            by_action("견적서 보내기").promisor_id
        );
        let people = s.brain().list_people().unwrap();
        let named = |n: &str| {
            people
                .iter()
                .filter(|e| e.display_name.to_lowercase() == n)
                .count()
        };
        assert_eq!(named("mina"), 1);
        assert_eq!(named("alex"), 1);
        assert_eq!(named("김 민아"), 1);
        // The owner page plus Mina, Alex and 김 민아; nothing else.
        assert_eq!(people.len(), 4);
    }

    #[test]
    fn a_meeting_promise_lands_on_the_person_page_chat_memory_already_built() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let memory = &s.chat.memory;
        let (event, body) = memory
            .ingest_turn(
                "t1",
                "m1",
                "Mina Lee from Example Studio leads Pilot.",
                "Noted.",
                1_000,
            )
            .unwrap();
        let x = super::super::brain::parse_extraction(
            r#"{"people":[{"name":"Mina Lee","org":"Example Studio","role":"Design lead"}],
                "projects":[{"name":"Pilot","people":["Mina Lee"]}]}"#,
        )
        .unwrap();
        memory.apply(&event, &body, x).unwrap();
        let mut m = fixture(&s);
        set_promise(&mut m, "Mina Lee", Some("Alex"), "Send report");
        notes::persist(&s, &mut m).unwrap();
        let people = s.brain().list_people().unwrap();
        let minas: Vec<_> = people
            .iter()
            .filter(|e| e.display_name == "Mina Lee")
            .collect();
        assert_eq!(minas.len(), 1, "one Living Dossier page for Mina Lee");
        let page = memory.entity_json(&minas[0].id).unwrap();
        let owed = page["owedBy"].as_array().unwrap();
        assert_eq!(owed.len(), 1);
        assert_eq!(owed[0]["action"], "Send report");
        assert_eq!(owed[0]["dueLocalDate"], "2026-12-04");
        assert_eq!(page["facts"].as_array().unwrap().len(), 3);
        let links: Vec<_> = page["links"]
            .as_array()
            .unwrap()
            .iter()
            .map(|l| l["name"].as_str().unwrap().to_owned())
            .collect();
        assert!(links.contains(&"Example Studio".to_owned()));
        assert!(links.contains(&"Pilot".to_owned()));
        assert_eq!(page["events"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn a_first_person_promisor_in_a_meeting_is_never_routed_to_the_owner() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        for (who, to) in [("Me", Some("나")), ("I", None), ("나", Some("Alex"))] {
            let mut m = fixture(&s);
            set_promise(&mut m, who, to, &format!("Task from {who}"));
            notes::persist(&s, &mut m).unwrap();
        }
        let owner = s.chat.memory.owner.clone();
        let rows = s.brain().list_promises(None).unwrap();
        assert_eq!(rows.len(), 3);
        assert!(
            rows.iter()
                .all(|r| r.promisor_id != owner && r.beneficiary_id != owner)
        );
    }

    #[test]
    fn a_beneficiary_that_is_the_promisor_after_normalizing_goes_to_participants() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let mut m = fixture(&s);
        set_promise(&mut m, "Mina  Lee", Some(" mina lee"), "Send report");
        notes::persist(&s, &mut m).unwrap();
        let rows = s.brain().list_promises(None).unwrap();
        assert_eq!(rows.len(), 1);
        let to = s.brain().get_entity(&rows[0].beneficiary_id).unwrap();
        assert_eq!(to.display_name, "Meeting participants");
        assert_eq!(
            s.brain()
                .list_people()
                .unwrap()
                .iter()
                .filter(|e| e
                    .display_name
                    .to_lowercase()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    == ["mina", "lee"])
                .count(),
            1
        );
    }

    #[test]
    fn two_existing_pages_with_one_name_are_not_merged_by_a_meeting() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let brain = s.brain();
        let seed = |tag: &str, name: &str| {
            brain
                .create_entity(
                    &arca_brain::Commit::new("seed", tag, tag),
                    arca_brain::EntityKind::Person,
                    name,
                )
                .unwrap()
                .value
                .id
        };
        let first = seed("a", "Alex Kim");
        let second = seed("b", "alex kim");
        // An exact spelling picks that page.
        let mut m = fixture(&s);
        set_promise(&mut m, "alex kim", None, "Call the vendor");
        notes::persist(&s, &mut m).unwrap();
        // A third spelling is ambiguous: a separate page, not either seed,
        // and the save still succeeds on a replay.
        let mut n = fixture(&s);
        set_promise(&mut n, "ALEX KIM", None, "Book the room");
        notes::persist(&s, &mut n).unwrap();
        notes::persist(&s, &mut n).unwrap();
        let rows = brain.list_promises(None).unwrap();
        assert_eq!(rows.len(), 2);
        let by_action = |a: &str| rows.iter().find(|r| r.action == a).unwrap();
        assert_eq!(by_action("Call the vendor").promisor_id, second);
        let third = &by_action("Book the room").promisor_id;
        assert!(*third != first && *third != second);
        assert_eq!(brain.list_people().unwrap().len(), 4);
    }

    #[test]
    fn a_retry_after_chat_adds_a_same_name_page_keeps_the_saved_promise() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let mut m = fixture(&s);
        notes::persist(&s, &mut m).unwrap();
        let saved = s.brain().list_promises(None).unwrap();
        let memory = &s.chat.memory;
        let (event, body) = memory
            .ingest_turn("t1", "m1", "Mina joined.", "ok", 1_000)
            .unwrap();
        let x = super::super::brain::parse_extraction(r#"{"people":[{"name":"Mina"}]}"#).unwrap();
        memory.apply(&event, &body, x).unwrap();
        // The receipt never reached meeting.json before a crash.
        m.notes.as_mut().unwrap().promises[0].receipt = None;
        notes::persist(&s, &mut m).unwrap();
        assert_eq!(
            m.notes.as_ref().unwrap().promises[0].receipt.as_deref(),
            Some(saved[0].id.as_str())
        );
        let rows = s.brain().list_promises(None).unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].id, saved[0].id);
        assert_eq!(rows[0].promisor_id, saved[0].promisor_id);
        assert_eq!(rows[0].beneficiary_id, saved[0].beneficiary_id);
        // The retry adds no page: the owner, both Mina pages and Alex.
        assert_eq!(s.brain().list_people().unwrap().len(), 4);
    }

    /// A chat that already built the project Pilot; returns its page id.
    fn pilot(s: &MeetingsApp) -> String {
        let memory = &s.chat.memory;
        let (event, body) = memory
            .ingest_turn("t1", "m1", "Pilot is our launch project.", "Noted.", 1_000)
            .unwrap();
        let x =
            super::super::brain::parse_extraction(r#"{"projects":[{"name":"Pilot","people":[]}]}"#)
                .unwrap();
        memory.apply(&event, &body, x).unwrap();
        s.brain()
            .memory_index()
            .unwrap()
            .entries
            .into_iter()
            .find(|e| e.entity.kind == arca_brain::EntityKind::Project)
            .unwrap()
            .entity
            .id
    }

    /// Pilot, then one saved meeting whose only segment says `line`.
    fn pilot_then_meeting(s: &MeetingsApp, line: &str) -> (Meeting, String) {
        let pilot = pilot(s);
        let mut m = fixture(s);
        m.segments[0].text = line.into();
        s.save(&m).unwrap();
        notes::persist(s, &mut m).unwrap();
        (m, pilot)
    }

    #[test]
    fn a_meeting_shows_on_the_project_it_discusses_and_dates_its_people() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let (m, pilot) = pilot_then_meeting(&s, "Mina will send the Pilot report to Alex.");
        let memory = &s.chat.memory;
        let index = memory.index_json().unwrap();
        let promise = &index["promises"].as_array().unwrap()[0];
        assert_eq!(promise["projectIds"], json!([pilot.clone()]));
        let event = s.brain().list_promises(None).unwrap()[0]
            .source_event_id
            .clone();
        let project = memory.entity_json(&pilot).unwrap();
        let events: Vec<_> = project["events"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["channel"] == "recording")
            .map(|e| e["eventId"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            events,
            vec![event.clone()],
            "the meeting is on the Pilot page"
        );
        assert_eq!(
            s.brain().get_event(&event).unwrap().source_ref["meetingId"],
            json!(m.id.to_string())
        );
        for name in ["Mina", "Alex"] {
            let row = index["entries"]
                .as_array()
                .unwrap()
                .iter()
                .find(|e| e["name"] == name)
                .unwrap();
            assert_eq!(
                row["lastAt"],
                json!(m.created_at),
                "{name} was last seen in the meeting"
            );
        }
        // The owner is never linked to a meeting it was not shown to be part of.
        let linked = s.brain().event_entities(&event).unwrap();
        assert!(linked.iter().all(|e| e.id != memory.owner));
        assert_eq!(linked.len(), 3, "Mina, Alex and Pilot");
    }

    #[test]
    fn a_meeting_that_never_names_a_project_is_not_put_on_it_and_replays_cleanly() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let (mut m, pilot) =
            pilot_then_meeting(&s, "Turn on autopilot and send the pilots a note.");
        let index = s.chat.memory.index_json().unwrap();
        assert_eq!(index["promises"][0]["projectIds"], json!([]));
        let project = s.chat.memory.entity_json(&pilot).unwrap();
        assert!(
            project["events"]
                .as_array()
                .unwrap()
                .iter()
                .all(|e| e["channel"] != "recording")
        );
        let event = s.brain().list_promises(None).unwrap()[0]
            .source_event_id
            .clone();
        let before = s.brain().event_entities(&event).unwrap().len();
        // A retry whose receipt never reached meeting.json links nothing twice.
        m.notes.as_mut().unwrap().promises[0].receipt = None;
        notes::persist(&s, &mut m).unwrap();
        notes::persist(&s, &mut m).unwrap();
        assert_eq!(s.brain().event_entities(&event).unwrap().len(), before);
        assert_eq!(before, 2, "Mina and Alex only");
    }

    #[test]
    fn a_korean_meeting_finds_the_project_before_a_particle() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let memory = &s.chat.memory;
        let (event, body) = memory
            .ingest_turn("t1", "m1", "파일럿 프로젝트를 시작했어.", "네.", 1_000)
            .unwrap();
        let x = super::super::brain::parse_extraction(
            r#"{"projects":[{"name":"파일럿","people":[]}]}"#,
        )
        .unwrap();
        memory.apply(&event, &body, x).unwrap();
        let mut m = fixture(&s);
        m.segments[0].text = "민아가 파일럿에서 쓸 견적서를 금요일까지 보낼게요.".into();
        s.save(&m).unwrap();
        notes::persist(&s, &mut m).unwrap();
        let index = memory.index_json().unwrap();
        assert_eq!(
            index["promises"][0]["projectIds"].as_array().unwrap().len(),
            1
        );
    }

    #[test]
    fn korean_particles_after_a_name_count_and_longer_words_do_not() {
        use super::super::brain::says;
        for yes in [
            "파일럿에서",
            "파일럿에서도",
            "파일럿을",
            "파일럿, 그리고",
            "파일럿",
            "파일럿에서.",
            "(파일럿에서)",
        ] {
            assert!(says(yes, "파일럿"), "{yes}");
        }
        for no in [
            "파일럿프로젝트",
            "파일럿이름",
            "파일럿가방",
            "파일럿가요",
            "파일럿이요",
            "파일럿이에요",
            "파일럿이",
            "파일럿가",
            "파일럿에서2",
            "파일럿에서ABC",
            "파일럿2",
            "자동파일럿",
            "autopilot",
            "pilots",
        ] {
            assert!(!says(no, "파일럿") && !says(no, "pilot"), "{no}");
        }
    }

    #[test]
    fn a_one_character_name_counts_only_as_a_standalone_token() {
        use super::super::brain::says;
        for yes in ["X", "the X launch", "(X)", "X, then"] {
            assert!(says(yes, "X"), "{yes}");
        }
        for yes in ["봄", "봄 프로젝트", "이번 봄, 정리"] {
            assert!(says(yes, "봄"), "{yes}");
        }
        assert!(says("ship X today", "x"));
        for no in [
            "Xbox", "max", "X2", "2X", "봄이", "봄에", "보미", "새봄", "봄X",
        ] {
            assert!(!says(no, "X") && !says(no, "봄"), "{no}");
        }
        assert!(!says("anything", "  "));
    }

    #[test]
    fn a_name_does_not_match_into_a_decomposed_or_joined_word() {
        use super::super::brain::says;
        // "e" + combining acute = the first letter of "éclair", not "e".
        assert!(!says("e\u{301}clair", "e"));
        assert!(!says("cafe\u{301}", "cafe"));
        assert!(!says("x\u{301}", "x"));
        // A mark before the name belongs to the previous word.
        assert!(!says("e\u{301}pilot", "pilot"));
        // Conjoining jamo continue a syllable ("파일럿" + final ㄴ jamo).
        assert!(!says("파일럿\u{11ab}", "파일럿"));
        assert!(!says("pilot\u{200d}x", "pilot"));
        // A vowel sign in another script continues the word too.
        assert!(!says("रामा", "राम"));
        assert!(says("राम।", "राम") && says("राम जी", "राम"));
        // Punctuation, including CJK and full-width, still ends a word.
        for yes in [
            "pilot。",
            "「pilot」",
            "pilot！",
            "pilot…",
            "“pilot”",
            "pilot·x",
        ] {
            assert!(says(yes, "pilot"), "{yes}");
        }
        // Precomposed and standalone uses still count.
        assert!(says("café opens", "café"));
        assert!(says("the e class", "e"));
        assert!(says("pilot, then", "pilot"));
    }

    #[test]
    fn a_suffix_that_also_ends_a_longer_word_does_not_count() {
        use super::super::brain::says;
        // 아틀리 + 에 is 아틀리에 ("atelier"), not a particle.
        for no in ["아틀리에", "아틀리에 가서", "아틀리의"] {
            assert!(!says(no, "아틀리"), "{no}");
        }
        assert!(says("파일럿을", "파일럿") && !says("파일럿에", "파일럿"));
        for no in ["고양이", "고양이랑", "고양이에요", "고양이가", "고양이나"] {
            assert!(!says(no, "고양"), "{no}");
        }
        for no in [
            "전문가",
            "전문가가",
            "사진가",
            "전기로",
            "전기로 교체",
            "전기과",
            "전기도",
            "전기만",
            "전기와",
            "전기랑",
        ] {
            assert!(
                !says(no, "전문") && !says(no, "사진") && !says(no, "전기"),
                "{no}"
            );
        }
        for no in ["전문의", "전문의 상담", "전문은", "고양에서", "고양을"] {
            assert!(!says(no, "전문") && !says(no, "고양"), "{no}");
        }
        for yes in ["고양 지점", "전문 분야", "(전문)", "고양, 그리고"] {
            assert!(says(yes, "고양") || says(yes, "전문"), "{yes}");
        }
    }

    #[test]
    fn two_segments_in_one_span_put_the_promise_on_no_project() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let pilot = pilot(&s);
        let mut m = fixture(&s);
        m.segments[0].text = "Mina will send the report to Alex.".into();
        let (start_ms, end_ms) = (m.segments[0].start_ms, m.segments[0].end_ms);
        m.segments.push(Segment {
            start_ms,
            end_ms,
            channel: Some("system".into()),
            text: "Pilot is going well.".into(),
        });
        s.save(&m).unwrap();
        notes::persist(&s, &mut m).unwrap();
        let index = s.chat.memory.index_json().unwrap();
        assert_eq!(index["promises"][0]["projectIds"], json!([]));
        // The meeting itself still said Pilot, so it is on the Pilot page.
        let page = s.chat.memory.entity_json(&pilot).unwrap();
        assert_eq!(
            page["events"].as_array().unwrap().len(),
            2,
            "chat and meeting"
        );
    }

    #[test]
    fn another_channel_talking_over_the_promise_puts_it_on_no_project() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let pilot = pilot(&s);
        let mut m = fixture(&s);
        m.segments[0].text = "Pilot: Mina will send the report to Alex.".into();
        let (start_ms, end_ms) = (m.segments[0].start_ms, m.segments[0].end_ms);
        m.segments.push(Segment {
            start_ms: start_ms - 100,
            end_ms: end_ms + 100,
            channel: Some("system".into()),
            text: "Something else entirely.".into(),
        });
        s.save(&m).unwrap();
        notes::persist(&s, &mut m).unwrap();
        let index = s.chat.memory.index_json().unwrap();
        assert_eq!(index["promises"][0]["projectIds"], json!([]));
        let page = s.chat.memory.entity_json(&pilot).unwrap();
        assert_eq!(
            page["events"].as_array().unwrap().len(),
            2,
            "chat and meeting"
        );
    }

    #[test]
    fn a_retry_does_not_link_a_project_created_after_the_meeting_was_recorded() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let mut m = fixture(&s);
        m.segments[0].text = "Mina will send the Pilot report to Alex.".into();
        s.save(&m).unwrap();
        notes::persist(&s, &mut m).unwrap();
        let event = s.brain().list_promises(None).unwrap()[0]
            .source_event_id
            .clone();
        let before = s.brain().event_entities(&event).unwrap().len();
        let pilot = pilot(&s);
        notes::persist(&s, &mut m).unwrap();
        assert_eq!(s.brain().event_entities(&event).unwrap().len(), before);
        let index = s.chat.memory.index_json().unwrap();
        assert_eq!(index["promises"][0]["projectIds"], json!([]));
        let page = s.chat.memory.entity_json(&pilot).unwrap();
        assert_eq!(page["events"].as_array().unwrap().len(), 1, "chat only");
    }

    #[test]
    fn a_korean_compound_word_is_not_the_project_it_starts_with() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let memory = &s.chat.memory;
        let (event, body) = memory
            .ingest_turn("t1", "m1", "파일럿 프로젝트를 시작했어.", "네.", 1_000)
            .unwrap();
        let x = super::super::brain::parse_extraction(
            r#"{"projects":[{"name":"파일럿","people":[]}]}"#,
        )
        .unwrap();
        memory.apply(&event, &body, x).unwrap();
        let mut m = fixture(&s);
        m.segments[0].text = "민아가 파일럿프로그램 견적을 금요일까지 보낼게요.".into();
        s.save(&m).unwrap();
        notes::persist(&s, &mut m).unwrap();
        let index = memory.index_json().unwrap();
        assert_eq!(index["promises"][0]["projectIds"], json!([]));
        let event = s.brain().list_promises(None).unwrap()[0]
            .source_event_id
            .clone();
        assert!(
            s.brain()
                .event_entities(&event)
                .unwrap()
                .iter()
                .all(|e| e.kind != arca_brain::EntityKind::Project)
        );
    }

    #[test]
    fn only_the_promise_said_with_the_project_is_put_on_it() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let pilot = pilot(&s);
        let mut m = fixture(&s);
        m.segments[0].text = "Mina will send the Pilot report to Alex.".into();
        m.segments.push(Segment {
            start_ms: 5000,
            end_ms: 7000,
            channel: None,
            text: "Alex will book the venue for the offsite.".into(),
        });
        m.notes.as_mut().unwrap().promises.push(Promise {
            who: "Alex".into(),
            what: "Book the venue".into(),
            beneficiary: Some("Mina".into()),
            due: None,
            segment: 1,
            receipt: None,
        });
        s.save(&m).unwrap();
        notes::persist(&s, &mut m).unwrap();
        let index = s.chat.memory.index_json().unwrap();
        let ids = |action: &str| {
            index["promises"]
                .as_array()
                .unwrap()
                .iter()
                .find(|p| p["action"] == action)
                .unwrap()["projectIds"]
                .clone()
        };
        assert_eq!(ids("Send report"), json!([pilot]));
        assert_eq!(ids("Book the venue"), json!([]), "not said with Pilot");
    }
}
