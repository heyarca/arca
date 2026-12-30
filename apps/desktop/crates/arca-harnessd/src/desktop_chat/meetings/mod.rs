use super::*;
use axum::{
    Extension,
    extract::{DefaultBodyLimit, Query},
};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    fs,
    path::Path as FsPath,
    time::{SystemTime, UNIX_EPOCH},
};
use uuid::Uuid;

mod actions;
mod auto_yes;
mod capture;
mod corrections;
mod decisions;
mod device;
mod diagram;
mod draft;
mod gateway;
mod gmail;
mod inference;
mod language;
mod live;
mod live_event;
mod notes;
mod ownership;
mod participants;
use participants::Participant;
mod promises;
mod recording_tools;
mod retention;
mod scribe;
mod share;
pub(super) use share::calendars;
mod snapshots;
mod speakers;
mod swift_import;
mod sync;

#[derive(Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct Preferences {
    #[serde(default)]
    disabled: bool,
    /// Recording audio retention in days; 0 keeps audio until cleanup runs.
    #[serde(default)]
    audio_retention_days: u32,
    /// The language to transcribe in. Unset means Automatic: the one heard in the recording.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    transcription_language: Option<String>,
    /// The language Arca is shown in, as its window last reported it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    app_language: Option<String>,
    /// The name on this account's profile, as the window last read it. The phone writes it
    /// on the owner's lines and action items.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    owner_name: Option<String>,
}
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NoteModel {
    provider: String,
    model: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    allow_metered: bool,
}
const DEFAULT_NOTE_MODEL: &str = "claude-opus-5-5";
const NOTE_MODEL_CHANGED: &str = "The meeting model changed. Review it before trying again.";
const NOTE_MODEL_NOT_READY: &str =
    "The selected meeting model is not ready. Check its account in Settings and try again.";
const NOTES_NEED_AI: &str = "Connect an AI subscription to write notes from this transcript.";
const NOTES_NOT_WRITTEN: &str = "The notes could not be written. Try again.";
const RECORDING_CHANGED: &str = "The recording changed. Reopen it before trying again.";
const METERED_NOTES_MANUAL: &str =
    "Transcript saved. Generate notes manually to use the selected model. Usage may be billed.";

// Distinguish an explicitly confirmed default from a legacy request with no model echo.
fn supplied_note_model<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> std::result::Result<Option<Option<NoteModel>>, D::Error> {
    Option::<NoteModel>::deserialize(d).map(Some)
}

#[derive(Clone, Default, Serialize, Deserialize)]
struct Choice {
    #[serde(default)]
    timezone: String,
    #[serde(default)]
    date: String,
    #[serde(default, skip_serializing)]
    transcription: scribe::Mode,
    #[serde(default, skip_serializing, rename = "scribeScope")]
    scribe_scope: Option<String>,
    #[serde(default, skip_serializing, rename = "expectedSessionId")]
    expected_session_id: Option<Uuid>,
    #[serde(
        default,
        skip_serializing_if = "std::ops::Not::not",
        rename = "omitDraft"
    )]
    omit_draft: bool,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Segment {
    start_ms: i64,
    end_ms: i64,
    channel: Option<String>,
    text: String,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Topic {
    title: String,
    body: String,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Promise {
    who: String,
    what: String,
    beneficiary: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    proposed_owner: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) voice_promisor: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) voice_name: Option<String>,
    due: Option<String>,
    #[serde(
        default,
        rename = "dueSegment",
        skip_serializing_if = "Option::is_none"
    )]
    due_segment: Option<usize>,
    segment: usize,
    #[serde(default)]
    receipt: Option<String>,
}
#[derive(Clone, Serialize, Deserialize)]
struct Notes {
    #[serde(
        default,
        rename = "writerModel",
        skip_serializing_if = "Option::is_none"
    )]
    writer_model: Option<String>,
    title: String,
    tldr: String,
    topics: Vec<Topic>,
    decisions: Vec<String>,
    promises: Vec<Promise>,
}
/// A part of the recording that has audio but no transcript.
#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Gap {
    start_ms: i64,
    end_ms: i64,
    channel: Option<String>,
}
impl Gap {
    fn new(start_ms: i64, samples: u64, channel: Option<&str>) -> Self {
        Self {
            start_ms,
            end_ms: start_ms + (samples / 16) as i64,
            channel: channel.map(str::to_owned),
        }
    }
}
/// What the person can do about a transcript without notes.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum NextStep {
    /// No AI subscription is signed in.
    ConnectAi,
    /// The saved meeting model cannot be used, and Arca never replaces it by itself.
    ChooseModel,
    TryAgain,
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
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
enum Origin {
    SwiftArchive { source_key: String },
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Meeting {
    /// Nothing from it goes to Arca's server. The person's own iPhone still has it.
    #[serde(default)]
    device_only: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    origin: Option<Origin>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    relay: Option<sync::Replica>,
    id: Uuid,
    created_at: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    recording_window: Option<arca_audio::RecordingWindow>,
    phase: Phase,
    choice: Choice,
    segments: Vec<Segment>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    participants: Option<Vec<Participant>>,
    provider: Option<String>,
    model: Option<String>,
    thread: Option<String>,
    notes: Option<Notes>,
    /// These notes' decisions belong in Memory (decisions.rs). Saved with the notes, so a write
    /// Memory refused is still known to be owed. Unset on notes older than that.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    decisions_filed: bool,
    transcription_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    transcription: Option<scribe::Processing>,
    notes_ms: u64,
    duration_ms: u64,
    /// The language this Mac transcribed in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    language: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    missing: Vec<Gap>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    next_step: Option<NextStep>,
    error: Option<String>,
}
impl Meeting {
    /// Older versions marked the whole recording failed when only its notes were missing.
    /// Reading one shows its transcript as ready; the file changes with the next real edit.
    fn with_transcript_ready(mut self) -> Self {
        if self.phase == Phase::Failed && self.notes.is_none() && !self.segments.is_empty() {
            self.phase = Phase::TranscriptReady;
            self.next_step.get_or_insert(NextStep::TryAgain);
        }
        self
    }
    /// The transcript is saved and only the notes are missing.
    fn wait_for_notes(&mut self, step: NextStep, reason: &str) {
        self.phase = Phase::TranscriptReady;
        self.next_step = Some(step);
        self.error = Some(reason.to_owned());
    }
    fn is_swift_import(&self) -> bool {
        matches!(self.origin, Some(Origin::SwiftArchive { .. }))
    }
}
struct Meetings {
    chat: App,
    dir: PathBuf,
    model_dir: PathBuf,
    recent: std::sync::RwLock<std::collections::BTreeMap<(i64, Uuid), IndexedMeeting>>,
    unreadable: std::sync::atomic::AtomicBool,
    worker: Arc<Mutex<()>>,
    /// A manual recording action must not dispatch twice while its provider call is in flight.
    recording_action: Arc<Mutex<()>>,
    talk_worker: Mutex<Option<inference::TalkDecoder>>,
    speaker_worker: Mutex<()>,
    /// Whether this Mac can run the Nano speech model. Asked once (inference/nano.rs).
    nano: tokio::sync::OnceCell<bool>,
    nano_retry: Arc<Mutex<Option<std::time::Instant>>>,
    /// Automatic passes that outlived the first summary's waiting budget.
    separating: std::sync::Mutex<std::collections::HashSet<Uuid>>,
    capture: Mutex<Option<capture::Active>>,
    scribe_binding: std::sync::Mutex<()>,
    #[cfg(test)]
    scribe_test_key: std::sync::Mutex<Option<String>>,
    devices: Mutex<device::Pending>,
    /// Live-capture projections the status endpoint reads without touching
    /// audio, plus the test hook for its recognizer (meetings/live.rs).
    live: live::Shared,
    share: share::Share,
    gmail: gmail::StateData,
    /// Meetings whose diagram is being drawn right now.
    drawing: std::sync::Mutex<std::collections::HashSet<Uuid>>,
    /// Tests replace the subscription call with a fixture reply.
    model_call: std::sync::OnceLock<ModelCall>,
    /// Tests replace the capture sources with fixtures.
    capture_recorder: std::sync::OnceLock<capture::RecorderFactory>,
    /// Tests replace the engine's list of signed-in providers.
    #[cfg(test)]
    note_catalog: std::sync::Mutex<Option<Value>>,
    #[cfg(test)]
    meeting_events: std::sync::Mutex<Vec<String>>,
    /// The optional access token of the configured AI Gateway, keyed by owner.
    gateway_tokens: Arc<dyn gateway::TokenStore>,
    #[cfg(test)]
    gateway_call: std::sync::OnceLock<GatewayCall>,
}
#[cfg(test)]
/// Test fixture for a gateway request: the model, the prompt, and the origin and token it goes to.
type GatewayCall =
    Box<dyn Fn(&NoteModel, &str, &str, Option<&str>) -> Result<String> + Send + Sync>;
type ModelCall = Arc<dyn Fn(String) -> Result<String> + Send + Sync>;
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
struct IndexedMeeting {
    local_only: bool,
    replica: Option<sync::Index>,
    row: Value,
    text: String,
}
impl IndexedMeeting {
    fn new(s: &Meetings, m: &Meeting) -> Self {
        let row = meeting_row(m);
        let mut text = String::new();
        if let Some(notes) = &m.notes {
            for value in [&notes.title, &notes.tldr]
                .into_iter()
                .chain(notes.topics.iter().flat_map(|t| [&t.title, &t.body]))
                .chain(notes.decisions.iter())
                .chain(notes.promises.iter().flat_map(|p| [&p.who, &p.what]))
            {
                text.push_str(value);
                text.push('\n');
            }
        }
        for person in m.participants.iter().flatten() {
            text.push_str(&person.name);
            text.push('\n');
        }
        for segment in &m.segments {
            text.push_str(&segment.text);
            text.push('\n');
        }
        Self {
            row,
            text: text.to_lowercase(),
            local_only: m.is_swift_import(),
            replica: sync::index(s, m),
        }
    }
}
fn meeting_row(m: &Meeting) -> Value {
    let mut people: std::collections::BTreeSet<_> = m
        .participants
        .iter()
        .flatten()
        .map(|p| p.name.as_str())
        .collect();
    let mut projects = std::collections::BTreeSet::new();
    if let Some(notes) = &m.notes {
        for topic in &notes.topics {
            let names = match topic.title.trim() {
                "참석자" | "Participants" if m.participants.is_none() => &mut people,
                "프로젝트" | "Projects" => &mut projects,
                _ => continue,
            };
            names.extend(topic.body.lines().map(str::trim).filter(|s| !s.is_empty()));
        }
    }
    json!({"people":people,"projects":projects,"id":m.id,"createdAt":m.created_at,"phase":m.phase,"title":m.notes.as_ref().map(|n|n.title.as_str()).or_else(||sync::given_title(m)),"tldr":m.notes.as_ref().map(|n|&n.tldr),"durationMs":m.duration_ms,"provider":m.provider,"model":m.model})
}
impl Meetings {
    fn note_model(&self) -> Result<Option<NoteModel>> {
        let path = self.dir.join("note-model.json");
        if path.try_exists()? {
            Ok(Some(read(&path)?))
        } else {
            Ok(None)
        }
    }
    fn manual_note_model(&self, expected: Option<Option<NoteModel>>) -> Result<Option<NoteModel>> {
        let saved = self.note_model()?;
        let matches = match expected {
            Some(expected) => expected == saved,
            None => !saved.as_ref().is_some_and(|model| model.allow_metered),
        };
        if !matches {
            return Err(Failure(NOTE_MODEL_CHANGED));
        }
        Ok(saved)
    }
    fn folder(&self, id: Uuid) -> PathBuf {
        self.dir.join(id.to_string())
    }
    fn save(&self, m: &Meeting) -> Result<()> {
        let mut rows = self
            .recent
            .write()
            .map_err(|_| Failure("could not index local meetings"))?;
        write(&self.folder(m.id).join("meeting.json"), m)?;
        rows.insert((m.created_at, m.id), IndexedMeeting::new(self, m));
        self.chat.briefing.cloud_changed.notify_one();
        Ok(())
    }
    fn refresh_index(&self, m: &Meeting) -> Result<()> {
        self.recent
            .write()
            .map_err(|_| Failure("could not index local meetings"))?
            .insert((m.created_at, m.id), IndexedMeeting::new(self, m));
        Ok(())
    }
    fn get(&self, id: Uuid) -> Result<Meeting> {
        read::<Meeting>(&self.folder(id).join("meeting.json")).map(Meeting::with_transcript_ready)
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
    fn queue(self: &Arc<Self>, id: Uuid, once: Option<String>, labels: Vec<live::Label>) {
        let app = self.clone();
        tokio::spawn(async move {
            let _guard = app.worker.lock().await;
            let Ok(mut meeting) = app.get(id) else { return };
            if meeting.is_swift_import()
                || !matches!(
                    meeting.phase,
                    Phase::Queued | Phase::Downloading | Phase::Transcribing | Phase::Saving
                )
            {
                return;
            }
            let approval = scribe::take(&app, id, meeting.phase, once);
            let run = match approval {
                scribe::Approval::Local if labels.is_empty() => NotesRun::Automatic,
                approval => NotesRun::Captured { approval, labels },
            };
            run_job(&app, &mut meeting, run).await;
            diagram::ensure(&app, &meeting, false);
        });
    }
    fn report(&self, id: Uuid, outcome: &str) {
        let line = meeting_signal(id, Uuid::new_v4(), outcome);
        #[cfg(test)]
        self.meeting_events.lock().unwrap().push(line.clone());
        println!("{line}");
        super::agent_loop::recording_finished(&self.chat, id, outcome);
    }
    fn enqueue(
        self: &Arc<Self>,
        id: Uuid,
        choice: Choice,
        created_at: i64,
        recording_window: Option<arca_audio::RecordingWindow>,
        approval: scribe::Approval,
        labels: Vec<live::Label>,
    ) -> Result<()> {
        self.save(&Meeting {
            device_only: false,
            origin: None,
            relay: None,
            participants: None,
            id,
            created_at,
            recording_window,
            phase: Phase::Queued,
            choice,
            segments: vec![],
            provider: None,
            model: None,
            thread: None,
            notes: None,
            decisions_filed: false,
            transcription_ms: 0,
            transcription: None,
            notes_ms: 0,
            duration_ms: 0,
            language: None,
            missing: vec![],
            next_step: None,
            error: None,
        })?;
        let once = scribe::queue(self, id, approval)?;
        self.queue(id, once, labels);
        Ok(())
    }
    fn brain(&self) -> &arca_brain::BrainStore {
        &self.chat.memory.store
    }
    /// One toolless subscription turn (no thread, no tools).
    async fn call(&self, prompt: &str) -> Result<String> {
        if let Some(call) = self.model_call.get() {
            return call(prompt.to_owned());
        }
        super::turns::toolless(&self.chat, prompt).await
    }
    #[cfg(test)]
    fn set_model_call(&self, call: impl Fn(String) -> Result<String> + Send + Sync + 'static) {
        let mut catalog = self.note_catalog.lock().unwrap();
        if catalog.is_none() {
            *catalog = Some(json!({"providers": [{
                "instanceId":"claudeAgent","driver":"claudeAgent","enabled":true,"installed":true,"status":"ready",
                "auth":{"status":"authenticated","type":"max"},
                "models":[{"slug":DEFAULT_NOTE_MODEL,"isDefault":true}]
            }]}));
        }
        let _ = self.model_call.set(Arc::new(call));
    }
}
/// The AI Gateway origin meeting notes use for this profile.
pub(super) fn gateway_origin(state: &FsPath) -> Result<String> {
    gateway::origin(&state.join("meetings"))
}
#[cfg(test)]
pub(super) fn router(chat: App) -> std::result::Result<Router, Error> {
    let account = chat.state.clone();
    account_router(chat, &account)
}
/// `account` names the profile and holds the speech models every account shares. The
/// recordings are in `chat.state`, which can be elsewhere (see `serve`).
pub(super) fn account_router(chat: App, account: &FsPath) -> std::result::Result<Router, Error> {
    let dir = chat.state.join("meetings");
    fs::create_dir_all(&dir)?;
    let model_dir = account.parent().unwrap_or(account).join("speech-models");
    let share = share::Share::for_owner(&chat.owner, account);
    let app = Arc::new(Meetings {
        chat,
        dir,
        model_dir,
        recent: Default::default(),
        unreadable: Default::default(),
        worker: Default::default(),
        recording_action: Default::default(),
        talk_worker: Mutex::new(None),
        speaker_worker: Mutex::new(()),
        nano: Default::default(),
        nano_retry: Default::default(),
        separating: Default::default(),
        capture: Mutex::new(None),
        scribe_binding: Default::default(),
        #[cfg(test)]
        scribe_test_key: Default::default(),
        devices: Default::default(),
        live: Default::default(),
        share,
        gmail: Default::default(),
        drawing: Default::default(),
        model_call: Default::default(),
        capture_recorder: Default::default(),
        #[cfg(test)]
        note_catalog: Default::default(),
        #[cfg(test)]
        meeting_events: Default::default(),
        gateway_tokens: gateway::token_store(),
        #[cfg(test)]
        gateway_call: Default::default(),
    });
    language::clear_workspaces(&app.dir);
    if let Err(e) = recording_tools::resume_deletions(&app) {
        eprintln!(
            "Arca meetings: could not resume recording cleanup ({})",
            e.0
        );
    }
    if let Ok(ids) = app.ids() {
        for id in ids {
            speakers::remove_work_files(&app.folder(id));
            if !app.folder(id).join("meeting.json").is_file() {
                continue;
            }
            if let Ok(mut m) = app.get(id) {
                app.recent
                    .write()
                    .map_err(|_| Error::Config("could not index local meetings".into()))?
                    .insert((m.created_at, m.id), IndexedMeeting::new(&app, &m));
                if m.is_swift_import() {
                    continue;
                }
                decisions::follow(&app, &m);
                if m.phase == Phase::Writing {
                    let reason = if m.thread.is_some() {
                        "Notes interrupted. Check the saved AI thread before requesting another run."
                    } else {
                        "Notes interrupted. Try again to use the saved transcript."
                    };
                    m.wait_for_notes(NextStep::TryAgain, reason);
                    app.save(&m)
                        .map_err(|_| Error::Config("could not recover meeting".into()))?;
                    eprintln!("Arca meetings: {id} was interrupted while writing notes");
                    app.report(id, "transcript");
                } else if matches!(
                    m.phase,
                    Phase::Queued | Phase::Downloading | Phase::Transcribing | Phase::Saving
                ) {
                    app.queue(id, None, Vec::new());
                } else {
                    sync::announce(&app, &mut m);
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
    // The saved audio-retention policy applies on its own, like the Swift app's janitor.
    if let Err(error) = ownership::backfill(&app) {
        eprintln!(
            "Arca meetings: could not classify existing promise ownership ({})",
            error.0
        );
    }
    let recovery = app.clone();
    tokio::spawn(async move {
        let _guard = recovery.worker.lock().await;
        let worker = recovery.clone();
        match tokio::task::spawn_blocking(move || ownership::recover_notes(&worker)).await {
            Ok(Ok(())) => {}
            _ => eprintln!("Arca meetings: could not finish ownership recovery"),
        }
    });
    sync::filing::library(&app, false);
    retention::autorun(&app);
    gmail::autorun(&app);
    let gmail = gmail::router(app.clone());
    Ok(Router::new()
        .route("/v3/connections/{action}", post(calendars::route))
        .route("/v3/talk/prepare", post(inference::prepare))
        .route(
            "/v3/talk/transcribe",
            post(inference::talk).layer(DefaultBodyLimit::max(520_000)),
        )
        .route(
            "/v3/meetings/auto-yes",
            get(auto_yes::settings).post(auto_yes::update),
        )
        .route("/v3/meetings/auto-yes/choices", get(auto_yes::choices))
        .route(
            "/v3/meetings/{id}/exclude",
            get(auto_yes::exclusion).post(auto_yes::exclude),
        )
        .route("/v3/meetings/{id}/device-only", post(device_only))
        .route("/v3/meetings", get(list))
        .route("/v3/meetings/sync", post(sync::exchange))
        .route(
            "/v3/meetings/devices",
            get(device::get)
                .post(device::update)
                .layer(DefaultBodyLimit::max(2048)),
        )
        .route(
            "/v3/meetings/devices/once",
            post(device::once).layer(DefaultBodyLimit::max(2048)),
        )
        .route(
            "/v3/meetings/devices/exchange",
            post(device::exchange).layer(DefaultBodyLimit::max(4096)),
        )
        .route("/v3/meetings/recent", get(recent))
        .route("/v3/meetings/library", get(library))
        .route(
            "/v3/meetings/import",
            post(import).layer(DefaultBodyLimit::max(128 * 1024 * 1024)),
        )
        .route(
            "/v3/meetings/import-swift",
            post(swift_import::import).layer(DefaultBodyLimit::max(swift_import::JSON_LIMIT)),
        )
        .route("/v3/meetings/model", get(note_model).post(set_note_model))
        .route("/v3/meetings/gateway", get(gateway::get).post(gateway::set))
        .route("/v3/meetings/settings", get(settings).post(set_settings))
        .route("/v3/meetings/summary-length", post(notes::set_length))
        .route("/v3/meetings/storage", get(retention::measure))
        .route("/v3/meetings/storage/clean", post(retention::clean))
        .route("/v3/meetings/{id}", get(detail))
        .route(
            "/v3/meetings/{id}/ownership",
            post(ownership::answer).layer(DefaultBodyLimit::max(64 * 1024)),
        )
        .route(
            "/v3/meetings/{id}/recording-text",
            get(recording_tools::text),
        )
        .route("/v3/meetings/{id}/delete", post(recording_tools::delete))
        .route(
            "/v3/meetings/{id}/retry",
            post(retry).layer(DefaultBodyLimit::max(2048)),
        )
        .route("/v3/meetings/{id}/live/history", post(live::history))
        .route("/v3/meetings/{id}/live/prepare", post(live::prepare))
        .route(
            "/v3/meetings/{id}/live",
            post(live::assist::assist).layer(DefaultBodyLimit::max(32 * 1024)),
        )
        .route(
            "/v3/meetings/{id}/conversation",
            get(actions::conversation)
                .post(actions::ask)
                .layer(DefaultBodyLimit::max(32 * 1024)),
        )
        .route(
            "/v3/meetings/{id}/resummarize",
            post(actions::resummarize).layer(DefaultBodyLimit::max(2048)),
        )
        .route(
            "/v3/meetings/{id}/notes/correct",
            post(corrections::correct).layer(DefaultBodyLimit::max(32 * 1024)),
        )
        .route(
            "/v3/meetings/{id}/notes/apply",
            post(corrections::apply).layer(DefaultBodyLimit::max(64 * 1024)),
        )
        .route(
            "/v3/meetings/{id}/notes/undo",
            post(corrections::undo).layer(DefaultBodyLimit::max(512)),
        )
        .route(
            "/v3/meetings/{id}/participants/edit",
            post(participants::edit).layer(DefaultBodyLimit::max(4 * 1024)),
        )
        .route(
            "/v3/meetings/{id}/participants/remove",
            post(participants::remove).layer(DefaultBodyLimit::max(4 * 1024)),
        )
        .route(
            "/v3/meetings/{id}/promises/due",
            post(promises::edit_due).layer(DefaultBodyLimit::max(1024)),
        )
        .route("/v3/meetings/{id}/speakers/rename", post(speakers::rename))
        .route(
            "/v3/meetings/{id}/speakers/turn",
            post(speakers::correct_turn).layer(DefaultBodyLimit::max(4096)),
        )
        .route(
            "/v3/meetings/{id}/speakers/resplit",
            post(speakers::resplit),
        )
        .route("/v3/meetings/{id}/diagram", post(diagram::redraw))
        .route(
            "/v3/meetings/sharing",
            get(share::get_settings).post(share::set_settings),
        )
        .route("/v3/meetings/sharing/connect", post(share::connect))
        .route("/v3/meetings/sharing/slack", get(share::slack))
        .route(
            "/v3/meetings/{id}/share",
            get(share::state)
                .post(share::approve)
                .layer(DefaultBodyLimit::max(share::MAX_APPROVAL_BYTES)),
        )
        .route(
            "/v3/meetings/{id}/offer",
            get(share::offer::read).layer(DefaultBodyLimit::max(1024)),
        )
        .route(
            "/v3/meetings/{id}/offer/shown",
            post(share::offer::shown).layer(DefaultBodyLimit::max(1024)),
        )
        .route(
            "/v3/meetings/{id}/offer/send",
            post(share::offer::send).layer(DefaultBodyLimit::max(32 * 1024)),
        )
        .route(
            "/v3/meetings/{id}/offer/status",
            get(share::offer::status).layer(DefaultBodyLimit::max(1024)),
        )
        .route(
            "/v3/meetings/{id}/offer/slack",
            post(share::offer::slack).layer(DefaultBodyLimit::max(1024)),
        )
        .route(
            "/v3/meetings/capture/snapshot",
            post(snapshots::upload).layer(DefaultBodyLimit::max(snapshots::MAX_BODY)),
        )
        .route("/v3/meetings/capture/{action}", post(capture::command_http))
        .route("/v3/meetings/{id}/event", get(live_event::read))
        .route(
            "/v3/meetings/people/name",
            post(live_event::name).layer(DefaultBodyLimit::max(4 * 1024)),
        )
        .route(
            "/v3/meetings/{id}/draft",
            get(draft::read)
                .post(draft::save_http)
                .layer(DefaultBodyLimit::max(draft::MAX_BYTES * 6 + 1024)),
        )
        .route(
            "/v3/meetings/{id}/snapshots/{at}",
            get(snapshots::read_image),
        )
        .route(
            "/v3/meetings/{id}/snapshots/delete",
            post(snapshots::remove),
        )
        .with_state(app)
        .merge(gmail))
}
async fn note_model(State(s): State<MeetingsApp>) -> Result<Json<Option<NoteModel>>> {
    Ok(Json(s.note_model()?))
}
async fn set_note_model(
    State(s): State<MeetingsApp>,
    phone: Option<Extension<super::idle::FromPhone>>,
    Json(model): Json<Option<NoteModel>>,
) -> Result<Json<Option<NoteModel>>> {
    require_local(phone)?;
    let _gmail_selection = s
        .gmail
        .analysis_selection
        .try_lock()
        .map_err(|_| Failure("Gmail analysis is already running"))?;
    let _action = s
        .recording_action
        .try_lock()
        .map_err(|_| Failure("a recording action is already running"))?;
    let path = s.dir.join("note-model.json");
    if let Some(model) = &model {
        if [&model.provider, &model.model]
            .into_iter()
            .any(|value| value.is_empty() || value.len() > 256 || value.trim() != value)
        {
            return Err(Failure("invalid meeting provider or model"));
        }
        let _turn = s.chat.admit_turn()?;
        let rpc = s
            .chat
            .rpc()
            .await
            .map_err(|_| Failure(NOTE_MODEL_NOT_READY))?;
        if model.allow_metered {
            let catalog = super::catalog(&rpc)
                .await
                .map_err(|_| Failure(NOTE_MODEL_NOT_READY))?;
            if !gateway_model_ready(&catalog, model, &gateway::origin(&s.dir)?) {
                return Err(Failure(NOTE_MODEL_NOT_READY));
            }
        } else {
            super::choose(&rpc, &notes::subscription_selection(Some(model)))
                .await
                .map_err(|_| Failure(NOTE_MODEL_NOT_READY))?;
        }
        write(&path, model)?;
    } else if let Err(err) = fs::remove_file(path)
        && err.kind() != std::io::ErrorKind::NotFound
    {
        return Err(err.into());
    }
    Ok(Json(model))
}
fn gateway_model_ready(catalog: &Value, model: &NoteModel, origin: &str) -> bool {
    catalog["providers"]
        .as_array()
        .into_iter()
        .flatten()
        .any(|provider| {
            provider["instanceId"] == model.provider
                && super::turns::meeting_gateway_model(provider, &model.model, origin)
        })
}
fn require_local(phone: Option<Extension<super::idle::FromPhone>>) -> Result<()> {
    if phone.is_some() {
        return Err(Failure(
            "this recording action is available on this Mac only",
        ));
    }
    Ok(())
}
/// The saved notes preferences and available audio transcription choices.
async fn settings(State(s): State<MeetingsApp>) -> Result<Json<Value>> {
    let prefs = s.prefs()?;
    let mut view = json!(prefs);
    view["scribe"] = scribe::settings(&s);
    view["transcriptionLanguages"] = json!(language::choices(&prefs));
    Ok(Json(view))
}
/// A write merges into the saved settings, so a caller updating one switch
/// never resets the other (the automatic-notes toggle and audio retention
/// share this file).
async fn set_settings(
    State(s): State<MeetingsApp>,
    Json(p): Json<Value>,
) -> Result<Json<Preferences>> {
    let mut merged = s.prefs()?;
    let known_name = merged.owner_name.clone();
    let fields = p.as_object().ok_or(Failure("invalid meeting settings"))?;
    for (key, value) in fields {
        match key.as_str() {
            "disabled" => {
                merged.disabled = value.as_bool().ok_or(Failure("invalid meeting settings"))?;
            }
            "audioRetentionDays" => merged.audio_retention_days = retention::days(value)?,
            "transcriptionLanguage" => merged.transcription_language = language_setting(value)?,
            "appLanguage" => merged.app_language = language_setting(value)?,
            "ownerName" => {
                let name = value
                    .as_str()
                    .map(str::trim)
                    .filter(|name| !name.is_empty());
                if name.is_some_and(|name| name.chars().count() > 254) {
                    return Err(Failure("invalid meeting settings"));
                }
                merged.owner_name = name.map(str::to_owned);
            }
            _ => return Err(Failure("unknown meeting setting")),
        }
    }
    write(&s.dir.join("preferences.json"), &merged)?;
    if merged.owner_name.is_some() && merged.owner_name != known_name {
        sync::filing::library(&s, true);
    }
    Ok(Json(merged))
}
/// A language code, or `auto` or null to clear the setting.
fn language_setting(value: &Value) -> Result<Option<String>> {
    match value {
        Value::Null => Ok(None),
        Value::String(tag) if tag == language::AUTOMATIC => Ok(None),
        Value::String(tag) => language::code(tag)
            .map(|code| Some(code.to_owned()))
            .ok_or(Failure("unknown transcription language")),
        _ => Err(Failure("invalid meeting settings")),
    }
}
#[derive(Deserialize)]
struct RecentQuery {
    #[serde(default)]
    offers: bool,
}
async fn recent(
    State(s): State<MeetingsApp>,
    Query(query): Query<RecentQuery>,
) -> Result<Json<Vec<Value>>> {
    if !query.offers {
        return indexed_rows(&s, 3, "");
    }
    let at = now();
    let rows = s
        .recent
        .read()
        .map_err(|_| Failure("could not read local meetings"))?;
    let mut candidates = vec![];
    for (&(created, id), entry) in rows.iter().rev() {
        if created < at - share::offer::FRESH_FOR {
            break;
        }
        if !entry.local_only
            && entry.row["phase"] == "complete"
            && share::offer::blocked(&s, id, at).is_none()
            && !s.folder(id).join("share.json").try_exists()?
        {
            candidates.push(entry.row.clone());
            if candidates.len() == 32 {
                break;
            }
        }
    }
    Ok(Json(candidates))
}
#[derive(Default, Deserialize)]
struct LibraryQuery {
    #[serde(default)]
    q: String,
}
async fn library(
    State(s): State<MeetingsApp>,
    Query(query): Query<LibraryQuery>,
) -> Result<Json<Vec<Value>>> {
    indexed_rows(&s, usize::MAX, &query.q.trim().to_lowercase())
}
fn indexed_rows(s: &MeetingsApp, limit: usize, query: &str) -> Result<Json<Vec<Value>>> {
    if s.unreadable.load(std::sync::atomic::Ordering::Relaxed) {
        return Err(Failure("could not read local meetings"));
    }
    Ok(Json(
        s.recent
            .read()
            .map_err(|_| Failure("could not read local meetings"))?
            .values()
            .rev()
            .filter(|entry| entry.text.contains(query))
            .take(limit)
            .map(|entry| entry.row.clone())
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
        if m.notes.is_some() {
            for p in sync::effective_actions(&m, &Default::default()) {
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
        // The ledger is the effective deadline: a corrected or cleared due date
        // must reach the strip and the week view without rewriting the note.
        let ledger: std::collections::HashMap<String, arca_brain::Promise> = s
            .brain()
            .list_promises(None)
            .map_err(|_| Failure("could not read promise states"))?
            .into_iter()
            .map(|p| (p.id.clone(), p))
            .collect();
        let reviews = s.chat.memory.review_ids();
        open.retain(|(receipt, _)| {
            reviews.as_ref().is_some_and(|ids| !ids.contains(receipt))
                && ledger
                    .get(receipt)
                    .is_some_and(|p| p.status == arca_brain::PromiseStatus::Open)
        });
        for (receipt, row) in open.iter_mut() {
            if let Some(saved) = ledger.get(receipt.as_str()) {
                row["promise"]["due"] = json!(saved.due_local_date);
                let mine = saved.promisor_id == s.chat.memory.owner;
                row["promise"]["ownerConfirmed"] = json!(mine);
                if mine {
                    row["promise"]["who"] = json!("Me");
                } else if let Ok(person) = s.brain().get_entity(&saved.promisor_id) {
                    row["promise"]["who"] = json!(person.display_name);
                }
            }
        }
    }
    Ok(Json(
        json!({"meetings":rows,"promises":open.into_iter().map(|(_,v)|v).collect::<Vec<_>>()}),
    ))
}
#[derive(Deserialize)]
struct DeviceOnly {
    on: bool,
}

async fn device_only(
    State(s): State<MeetingsApp>,
    Path(id): Path<Uuid>,
    phone: Option<Extension<super::idle::FromPhone>>,
    Json(change): Json<DeviceOnly>,
) -> Result<Json<Value>> {
    require_local(phone)?;
    let _guard = s.worker.lock().await;
    let mut m = s.get(id)?;
    m.device_only = change.on;
    s.save(&m)?;
    Ok(Json(json!({"deviceOnly":m.device_only})))
}

async fn detail(
    State(s): State<MeetingsApp>,
    Path(id): Path<Uuid>,
    phone: Option<Extension<super::idle::FromPhone>>,
) -> Result<Json<Value>> {
    let m = s.get(id)?;
    let (downloaded, total) = inference::progress(&s.model_dir);
    // Finished notes get their one diagram in the background (a no-op once it is cached).
    diagram::ensure(&s, &m, false);
    let (diagram, drawing, diagram_stale, needs_draw) = diagram::for_detail(&s, &m);
    let speakers = speakers::display(&s, &m, phone.is_none()).ok();
    let action_revision = actions::revision(&m)?;
    let heads = promises::heads(&s, &m)?;
    let mut meeting = json!(m);
    meeting.as_object_mut().unwrap().remove("origin");
    if m.notes.is_some() {
        meeting["notes"]["promises"] =
            json!(promises::effective_notes(&s, &m)?.map(|notes| notes.promises));
    }
    if let Some(view) = &speakers {
        meeting["segments"] = view.segments(&m);
    }
    let mut detail = json!({"meeting":meeting,"localOnly":m.is_swift_import(),"downloaded":downloaded,"total":total,"diagram":diagram,"diagramStale":diagram_stale,"diagramNeedsDraw":needs_draw,"drawing":drawing,"snapshots":snapshots::list(&s, id),"speakers":speakers,"actionRevision":action_revision,"canResummarize":actions::can_resummarize(&m),"canCorrectNotes":corrections::correctable(&m),"noteCorrectionUndoable":corrections::undoable(&s, &m)?,"promiseStates":heads});
    if m.notes.is_some() {
        detail["ownership"] = ownership::project(&s, &heads, &m, &mut detail["meeting"]);
    }
    if phone.is_none() && !m.is_swift_import() && m.notes.is_some() {
        detail["notesVersion"] = json!(share::notes_version(&meeting["notes"]));
        detail["summaryLength"] = json!(notes::length(&s));
    }
    // A malformed preference blocks model work, but must not hide the saved transcript.
    if let Ok(model) = s.note_model() {
        if matches!(m.phase, Phase::Transcribing)
            && let Ok(prefs) = s.prefs()
        {
            detail["automaticNotes"] =
                json!(!prefs.disabled && !model.as_ref().is_some_and(|n| n.allow_metered));
        }
        detail["noteModel"] = json!(model);
    }
    Ok(Json(detail))
}
async fn import(
    State(s): State<MeetingsApp>,
    Query(choice): Query<Choice>,
    phone: Option<Extension<super::idle::FromPhone>>,
    body: axum::body::Bytes,
) -> Result<Json<Uuid>> {
    require_local(phone)?;
    let transfer_admission = device::Admission::snapshot(&s);
    let duration = inference::wav_duration(&body)?;
    if duration == 0 {
        return Err(Failure("empty audio"));
    }
    let id = Uuid::new_v4();
    let approval = scribe::admit(&s, id, &choice)?;
    let dir = s.folder(id);
    fs::create_dir(&dir)?;
    if transfer_admission.persist(&s, id).is_err() {
        eprintln!("Could not persist private transfer admission");
    }
    fs::write(dir.join("import.wav"), body)?;
    s.enqueue(id, choice, now(), None, approval, Vec::new())?;
    Ok(Json(id))
}
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Retry {
    expected_revision: Option<String>,
    #[serde(default, deserialize_with = "supplied_note_model")]
    expected_note_model: Option<Option<NoteModel>>,
    // Compatibility with the previous renderer. Retries keep the stored recording timing.
    #[serde(rename = "date")]
    _date: Option<String>,
    #[serde(rename = "timezone")]
    _timezone: Option<String>,
}

async fn retry(
    State(s): State<MeetingsApp>,
    Path(id): Path<Uuid>,
    phone: Option<Extension<super::idle::FromPhone>>,
    Json(input): Json<Retry>,
) -> Result<Json<Uuid>> {
    require_local(phone)?;
    // Share the manual action gate with resummarize, then transfer the worker lock
    // to the task so nothing can change this transcript before the retry starts.
    let action = s
        .recording_action
        .clone()
        .try_lock_owned()
        .map_err(|_| Failure("a recording action is already running"))?;
    let guard = s
        .worker
        .clone()
        .try_lock_owned()
        .map_err(|_| Failure("a meeting is processing"))?;
    let mut m = s.get(id)?;
    if m.is_swift_import()
        || !sync::locally_authored(&m)
        || !matches!(m.phase, Phase::Failed | Phase::TranscriptReady)
    {
        return Err(Failure("meeting cannot be retried"));
    }
    let confirmed = if let Some(expected) = input.expected_revision {
        if actions::revision(&m)? != expected {
            return Err(Failure(RECORDING_CHANGED));
        }
        true
    } else {
        // Only the old Failed -> Retry flow lacked a revision and model echo.
        let failed = m.phase == Phase::Failed || m.next_step.is_some();
        if !failed || input.expected_note_model.is_some() {
            return Err(Failure(RECORDING_CHANGED));
        }
        false
    };
    // Reject a missing or stale model echo for metered notes, including legacy retry bodies.
    let model = s.manual_note_model(input.expected_note_model)?;
    if model.as_ref().is_some_and(|model| model.allow_metered) && speakers::separating(&s, id) {
        return Err(Failure("a meeting is processing"));
    }
    let retain_action = confirmed
        && m.notes.is_none()
        && !m.segments.is_empty()
        && model.as_ref().is_some_and(|m| m.allow_metered);
    m.phase = if m.notes.is_some() {
        Phase::Saving
    } else if m.segments.is_empty() {
        Phase::Queued
    } else {
        // A restart cannot resume a manual provider run. It recovers Writing as TranscriptReady.
        Phase::Writing
    };
    m.error = None;
    m.next_step = None;
    if retain_action {
        // A paid retry is stateless; a previously failed chat is not its provenance.
        m.thread = None;
        m.provider = None;
        m.model = None;
    }
    s.save(&m)?;
    let task = s.clone();
    let action = retain_action.then_some(action);
    tokio::spawn(async move {
        let _guard = guard;
        run_job(&task, &mut m, NotesRun::Retry { model, confirmed }).await;
        drop(action);
        diagram::ensure(&task, &m, false);
    });
    Ok(Json(id))
}
/// The shell supplies generic copy. Each attempt has its own dedupe key.
fn meeting_signal(id: Uuid, attempt: Uuid, outcome: &str) -> String {
    format!(
        "chat-event {}",
        json!({"kind": "meeting", "thread": id, "id": attempt, "outcome": outcome})
    )
}

enum NotesRun {
    Automatic,
    Captured {
        approval: scribe::Approval,
        labels: Vec<live::Label>,
    },
    Retry {
        model: Option<NoteModel>,
        confirmed: bool,
    },
}

async fn run_job(s: &MeetingsApp, m: &mut Meeting, run: NotesRun) {
    if m.is_swift_import() {
        return;
    }
    if let Err(e) = process_notes(s, m, run).await {
        if m.notes.is_none() && !m.segments.is_empty() {
            // The recording is finished: its transcript is saved and notes can come later.
            eprintln!("Arca meetings: {} has no notes yet ({})", m.id, e.log);
            m.wait_for_notes(e.step, e.reason);
        } else {
            eprintln!("Arca meetings: {} did not finish ({})", m.id, e.log);
            m.phase = Phase::Failed;
            m.error = Some(e.reason.into());
        }
        if s.save(m).is_err() {
            eprintln!("Could not persist meeting failure");
        }
    }
    match m.phase {
        Phase::Complete => s.report(m.id, "notes"),
        Phase::TranscriptReady => s.report(m.id, "transcript"),
        Phase::Failed => s.report(m.id, "failed"),
        _ => {}
    }
}

async fn process_notes(
    s: &MeetingsApp,
    m: &mut Meeting,
    run: NotesRun,
) -> std::result::Result<(), notes::Unfinished> {
    m.next_step = None;
    let saved_transcript = !m.segments.is_empty();
    if !saved_transcript || m.phase == Phase::Transcribing {
        let (approval, labels) = match &run {
            NotesRun::Captured { approval, labels } => (approval, labels.as_slice()),
            _ => (&scribe::Approval::Local, &[][..]),
        };
        // Recovery can find a durable transcript before the initial local
        // speaker pass. Never submit the audio a second time in that window.
        if !saved_transcript {
            inference::transcribe(s, m, approval).await?;
        }
        // The transcript is already durable. A missing or failed local helper
        // must never block access to it or trigger a paid fallback.
        if speakers::after_transcription(s, m, labels).await.is_err() {
            eprintln!("Local speaker separation unavailable, keeping channel labels");
        }
    }
    if m.notes.is_none() {
        let manual_notes = saved_transcript
            && matches!(
                &run,
                NotesRun::Retry {
                    confirmed: true,
                    ..
                }
            );
        let context = participants::Context::load(s, m).await?;
        context.check(&s.chat)?;
        context.collect(m, vec![]);
        participants::apply_user_overrides(m, &participants::load_overrides(s, m.id)?);
        if !manual_notes && s.prefs()?.disabled {
            notes::link_participants(s, m)?;
            m.phase = Phase::TranscriptReady;
            m.error = None;
            return Ok(s.save(m)?);
        }
        let model = match run {
            // An unreadable choice is not the same as none: the person has to choose again.
            NotesRun::Automatic | NotesRun::Captured { .. } => {
                s.note_model().map_err(|_| Failure(NOTE_MODEL_NOT_READY))?
            }
            NotesRun::Retry { model, .. } => model,
        };
        if !manual_notes && model.as_ref().is_some_and(|m| m.allow_metered) {
            notes::link_participants(s, m)?;
            m.phase = Phase::TranscriptReady;
            m.error = Some(METERED_NOTES_MANUAL.into());
            return Ok(s.save(m)?);
        }
        m.phase = Phase::Writing;
        s.save(m)?;
        let started = std::time::Instant::now();
        notes::generate(s, m, model.as_ref(), &context).await?;
        m.notes_ms = started.elapsed().as_millis() as u64;
        m.phase = Phase::Saving;
        s.save(m)?;
    }
    notes::persist(s, m)?;
    m.phase = Phase::Complete;
    m.error = None;
    Ok(s.save(m)?)
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use tempfile::tempdir;

    #[tokio::test]
    async fn saved_encounters_follow_email_through_person_join_and_undo() {
        use super::super::agent_loop::{promises::Signals, recordings};
        let folder = tempdir().unwrap();
        let s = service(folder.path());
        let save = |name, email: Option<&str>, source, confirmed| {
            let mut m = fixture(&s);
            m.phase = Phase::TranscriptReady;
            m.notes = None;
            m.segments[0].text = format!("Thanks, {name}.");
            m.participants = serde_json::from_value(json!([
                {"name":name,"email":email,"source":source,"confirmed":confirmed}
            ]))
            .unwrap();
            notes::link_participants(&s, &mut m).unwrap();
            s.save(&m).unwrap();
            let person = m.participants.unwrap()[0].person_id.clone().unwrap();
            (m.id.to_string(), person)
        };
        let (old_call, old_page) = save("Ari Finch", Some("old@example.test"), "typed", false);
        let (transcript, transcript_page) = save("Ari Finch", None, "transcript", false);
        let (_, new_page) = save("Ari Finch", Some("new@example.test"), "typed", false);
        let (confirmed, confirmed_page) =
            save("Ari Finch", Some("old@example.test"), "calendar", true);
        let (invited, _) = save("Ari Finch", Some("old@example.test"), "calendar", false);
        let mut conflict = fixture(&s);
        conflict.phase = Phase::TranscriptReady;
        conflict.participants = serde_json::from_value(json!([
            {"name":"Ari Finch","email":"new@example.test","source":"typed","personId":old_page}
        ]))
        .unwrap();
        s.save(&conflict).unwrap();
        assert_ne!(old_page, new_page);
        assert_eq!(transcript_page, old_page);
        assert_eq!(confirmed_page, old_page);
        let attended = || {
            let rows = recordings::all(folder.path());
            Signals::read(&s.chat.memory, &[], &rows).attended
        };
        let before = attended();
        assert_eq!(
            before[&old_call],
            std::collections::HashSet::from([old_page.clone()])
        );
        assert_eq!(before[&confirmed], before[&old_call]);
        assert!(!before.contains_key(&transcript));
        assert!(!before.contains_key(&invited));
        assert!(!before.contains_key(&conflict.id.to_string()));

        let brain = s.brain();
        let source = brain.list_aliases(&old_page).unwrap();
        brain
            .merge_entities(
                &notes::commit("join", "fixture"),
                &old_page,
                &new_page,
                &source[0].source_event_id,
            )
            .unwrap();
        let join = brain.latest_person_merge(&new_page).unwrap().unwrap();
        assert_eq!(
            attended()[&old_call],
            std::collections::HashSet::from([new_page.clone()])
        );
        brain
            .undo_person_merge(&notes::commit("undo", "fixture"), &new_page, join)
            .unwrap();
        assert_eq!(attended(), before);
    }

    fn service(path: &FsPath) -> MeetingsApp {
        service_with(path, share::Share::new(Arc::new(share::Offline)))
    }
    pub(super) fn service_with(path: &FsPath, share: share::Share) -> MeetingsApp {
        service_as(path, share, "local")
    }
    /// The same service for a signed-in owner: the only kind that can start connecting.
    pub(super) fn service_as(path: &FsPath, share: share::Share, owner: &str) -> MeetingsApp {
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
            owner: owner.into(),
            binary: path.join("unused"),
            git_card_engine: false,
            checkpoint_writes: Default::default(),
            turns: Default::default(),
            engine: Mutex::new(None),
            engine_child: Default::default(),
            idle: Default::default(),
            briefing: super::super::briefing::Briefing::for_tests(path, memory.clone(), "local"),
            memory,
            calendar: calendar::Calendar::with_provider(
                Arc::new(calendar::tests_support::Refusing),
                path.join("calendar-writes.json"),
            ),
        });
        service_with_chat(chat, share)
    }

    pub(super) fn service_with_chat(chat: App, share: share::Share) -> MeetingsApp {
        let path = &chat.state;
        // Where production keeps them (`<state>/meetings`), which is also
        // where Memory reads a meeting back for its pages.
        let dir = path.join("meetings");
        fs::create_dir_all(&dir).unwrap();
        let model_dir = path.join("models");
        Arc::new(Meetings {
            chat,
            dir,
            model_dir,
            recent: Default::default(),
            unreadable: Default::default(),
            worker: Default::default(),
            recording_action: Default::default(),
            talk_worker: Mutex::new(None),
            speaker_worker: Mutex::new(()),
            nano: Default::default(),
            nano_retry: Default::default(),
            separating: Default::default(),
            capture: Mutex::new(None),
            scribe_binding: Default::default(),
            scribe_test_key: Default::default(),
            devices: Default::default(),
            live: Default::default(),
            share,
            gmail: Default::default(),
            drawing: Default::default(),
            model_call: Default::default(),
            capture_recorder: Default::default(),
            note_catalog: Default::default(),
            meeting_events: Default::default(),
            gateway_tokens: Arc::new(gateway::MemoryTokens::default()),
            gateway_call: Default::default(),
        })
    }
    pub(super) fn fixture(s: &MeetingsApp) -> Meeting {
        let id = Uuid::new_v4();
        fs::create_dir(s.folder(id)).unwrap();
        Meeting {
            device_only: false,
            origin: None,
            relay: None,
            participants: None,
            id,
            created_at: now(),
            recording_window: None,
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
                writer_model: None,
                title: "Review".into(),
                tldr: "Release this week.".into(),
                topics: vec![],
                decisions: vec!["We decided to ship.".into()],
                promises: vec![Promise {
                    proposed_owner: None,
                    voice_promisor: None,
                    voice_name: None,
                    who: "Mina".into(),
                    what: "Send report".into(),
                    beneficiary: Some("Alex".into()),
                    due_segment: None,
                    due: Some("2026-12-04".into()),
                    segment: 0,
                    receipt: None,
                }],
            }),
            decisions_filed: false,
            transcription_ms: 10,
            transcription: None,
            notes_ms: 30,
            duration_ms: 5000,
            language: None,
            missing: vec![],
            next_step: None,
            error: None,
        }
    }

    pub(in crate::desktop_chat) fn save_test_decision(
        path: &FsPath,
        text: &str,
        private: bool,
    ) -> Uuid {
        let s = service(path);
        let mut m = fixture(&s);
        let notes = m.notes.as_mut().unwrap();
        notes.promises.clear();
        notes.decisions = vec![text.into()];
        m.device_only = private;
        notes::persist(&s, &mut m).unwrap();
        m.phase = Phase::Complete;
        s.save(&m).unwrap();
        m.id
    }

    #[tokio::test]
    async fn device_only_is_local_persistent_and_visible_in_detail() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let mut m = fixture(&s);
        m.phase = Phase::Complete;
        m.notes = None;
        s.save(&m).unwrap();
        let change = |phone| {
            device_only(
                State(s.clone()),
                Path(m.id),
                phone,
                Json(DeviceOnly { on: true }),
            )
        };
        assert!(
            change(Some(Extension(super::super::idle::FromPhone)))
                .await
                .is_err()
        );
        assert!(!s.get(m.id).unwrap().device_only);
        let _ = change(None).await.unwrap();
        let reloaded = service(dir.path());
        let kept = reloaded.get(m.id).unwrap();
        assert!(kept.device_only);
        // It is about the server. Refusing the person's own iPhone made every sync a conflict.
        assert!(sync::index(&reloaded, &kept).is_some());
        let detail = detail(State(reloaded), Path(m.id), None).await.unwrap();
        assert_eq!(detail.0["meeting"]["deviceOnly"], true);
    }

    #[tokio::test]
    async fn a_restart_removes_the_audio_an_interrupted_speaker_analysis_left() {
        let dir = tempdir().unwrap();
        let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
        let mut m = fixture(&s);
        m.phase = Phase::Complete;
        s.save(&m).unwrap();
        let folder = s.folder(m.id);
        let copy = folder.join("speaker-work-abcdefghijklmnopqrstuvwx.wav");
        let recording = folder.join("import.wav");
        for file in [&copy, &recording] {
            fs::write(file, b"audio").unwrap();
        }
        let _router = router(s.chat.clone()).unwrap();
        assert!(!copy.exists());
        assert!(recording.exists());
    }

    #[tokio::test]
    async fn offline_library_pages_chunk_replay_and_audio_preservation() {
        use base64::{Engine, engine::general_purpose::STANDARD};
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let mut first = fixture(&s);
        first.phase = Phase::Complete;
        first.notes.as_mut().unwrap().topics.push(Topic {
            title: "Projects".into(),
            body: "Cedar".into(),
        });
        let id = first.id;
        s.save(&first).unwrap();
        fs::write(s.folder(id).join("import.wav"), b"synthetic local audio").unwrap();
        for _ in 0..64 {
            let mut m = fixture(&s);
            m.phase = Phase::Complete;
            s.save(&m).unwrap();
        }
        let call = |mut q: Value| {
            q["shareAuthorityV1"] = json!(true);
            sync::exchange(State(s.clone()), Json(q))
        };
        let page = call(json!({"op":"list"})).await.unwrap().0;
        assert_eq!(page["rows"].as_array().unwrap().len(), 64);
        let tail = call(json!({"op":"list","after":page["rows"][63]["id"]}))
            .await
            .unwrap()
            .0;
        assert_eq!(tail["rows"].as_array().unwrap().len(), 1);
        let entry = page["rows"]
            .as_array()
            .unwrap()
            .iter()
            .chain(tail["rows"].as_array().unwrap())
            .find(|r| r["id"] == id.to_string())
            .unwrap();
        let response = call(json!({"op":"get","uid":entry["uid"],"rev":entry["rev"]}))
            .await
            .unwrap()
            .0;
        let mut wire: Value =
            serde_json::from_slice(&STANDARD.decode(response["data"].as_str().unwrap()).unwrap())
                .unwrap();
        assert_eq!(wire["topics"][0]["body"], "Cedar");
        assert!(
            !wire["summaryMarkdown"]
                .as_str()
                .unwrap()
                .contains("## Projects")
        );
        wire["roughMarkdown"] = "phone offline edit".repeat(9000).into();
        let data = serde_json::to_vec(&wire).unwrap();
        let transfer = Uuid::new_v4();
        let mut last = Value::Null;
        for (n, part) in data.chunks(96000).enumerate() {
            last=call(json!({"op":"put","uid":entry["uid"],"base":entry["rev"],"offset":n*96000,"upload":transfer,"size":data.len(),"data":STANDARD.encode(part)})).await.unwrap().0;
        }
        assert!(last["rev"].is_string());
        let stale = call(json!({"op":"put","uid":entry["uid"],"base":entry["rev"]}))
            .await
            .unwrap()
            .0;
        assert_eq!(stale["conflict"], true);
        let persisted = s.get(id).unwrap();
        assert_eq!(sync::manifest(&s, &persisted).unwrap()["rev"], last["rev"]);
        assert_eq!(
            sync::wire(&persisted).unwrap()["roughMarkdown"],
            wire["roughMarkdown"]
        );
        assert_eq!(persisted.notes.unwrap().topics[0].title, "Projects");
        assert_eq!(s.ids().unwrap().len(), 65);
        assert_eq!(
            fs::read(s.folder(id).join("import.wav")).unwrap(),
            b"synthetic local audio"
        );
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
    async fn processing_failure_and_each_retry_report_one_terminal_outcome() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let mut m = fixture(&s);
        m.notes = None;
        m.phase = Phase::Queued;
        s.save(&m).unwrap();
        run_job(&s, &mut m, NotesRun::Automatic).await;
        assert!(m.phase == Phase::TranscriptReady);
        assert_eq!(m.next_step, Some(NextStep::TryAgain));
        let paid = gateway_preference();
        save_preference(&s, &paid);
        let calls = AtomicUsize::new(0);
        assert!(s.gateway_call.set(Box::new(move |_, _, _, _| {
            if calls.fetch_add(1, Ordering::SeqCst) == 0 {
                return Err(Failure("synthetic failure"));
            }
            Ok(json!({"title":"Review","tldr":"Review is complete.","topics":[],"decisions":[],"promises":[]}).to_string())
        })).is_ok());
        for _ in 0..2 {
            let saved = s.get(m.id).unwrap();
            let _ = retry(
                State(s.clone()),
                Path(m.id),
                None,
                retry_request(&saved, Some(paid.clone())),
            )
            .await
            .unwrap();
            drop(s.worker.lock().await);
        }
        let events: Vec<Value> = s
            .meeting_events
            .lock()
            .unwrap()
            .iter()
            .map(|line| serde_json::from_str(line.strip_prefix("chat-event ").unwrap()).unwrap())
            .collect();
        assert_eq!(
            events
                .iter()
                .map(|event| event["outcome"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["transcript", "transcript", "notes"]
        );
        assert!(
            events
                .iter()
                .all(|event| event["kind"] == "meeting" && event["thread"] == json!(m.id))
        );
        assert_eq!(
            events
                .iter()
                .map(|event| event["id"].as_str().unwrap())
                .collect::<std::collections::HashSet<_>>()
                .len(),
            events.len()
        );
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
            &Preferences {
                disabled: true,
                ..Default::default()
            },
        )
        .unwrap();
        process_notes(&s, &mut m, NotesRun::Automatic)
            .await
            .unwrap();
        let saved = s.get(m.id).unwrap();
        assert!(saved.phase == Phase::TranscriptReady);
        assert_eq!(saved.segments.len(), 1);
        assert!(s.chat.engine.lock().await.is_none());
    }
    fn gateway_preference() -> NoteModel {
        NoteModel {
            provider: "named-owner-gateway".into(),
            model: "gpt-6.1-terra".into(),
            allow_metered: true,
        }
    }

    fn save_preference(s: &MeetingsApp, model: &NoteModel) {
        write(&s.dir.join("note-model.json"), model).unwrap();
    }

    fn retry_request(m: &Meeting, model: Option<NoteModel>) -> Json<Retry> {
        Json(Retry {
            expected_revision: Some(actions::revision(m).unwrap()),
            expected_note_model: Some(model),
            _date: None,
            _timezone: None,
        })
    }

    #[tokio::test]
    async fn meeting_model_defaults_to_opus_legacy_pref_confers_no_consent_and_null_resets() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let default = notes::subscription_selection(s.note_model().unwrap().as_ref());
        assert_eq!(default.model.as_deref(), Some(DEFAULT_NOTE_MODEL));
        assert!(default.provider.is_none());
        assert!(default.subscription_only && default.meeting_notes);
        assert!(!default.permits_metered());

        let legacy = json!({"provider":"named-owner-gateway","model":"gpt-6.1-terra"});
        write(&s.dir.join("note-model.json"), &legacy).unwrap();
        let reopened = service(dir.path());
        let stored = reopened.manual_note_model(None).unwrap().unwrap();
        assert!(!stored.allow_metered);
        assert_eq!(json!(&stored), legacy);
        let selected = notes::subscription_selection(Some(&stored));
        assert_eq!(selected.provider.as_deref(), Some("named-owner-gateway"));
        assert_eq!(selected.model.as_deref(), Some("gpt-6.1-terra"));
        assert!(!selected.permits_metered());

        let reset = set_note_model(State(reopened.clone()), None, Json(None))
            .await
            .unwrap()
            .0;
        assert!(reset.is_none());
        assert!(reopened.note_model().unwrap().is_none());
        assert!(reopened.chat.engine.lock().await.is_none());
    }

    #[tokio::test]
    async fn resumed_transcription_never_runs_saved_metered_notes_automatically() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        save_preference(&s, &gateway_preference());
        let mut m = fixture(&s);
        m.notes = None;
        m.phase = Phase::Transcribing;
        // Capture and import inputs still accept recording time, not model authorization.
        m.choice = serde_json::from_value(json!({"date":"2026-10-01","timezone":"UTC",
            "provider":"payload-route","model":"gpt-taking-billing","allowMetered":true}))
        .unwrap();
        assert_eq!(
            json!(&m.choice),
            json!({"date":"2026-10-01","timezone":"UTC"})
        );
        s.save(&m).unwrap();
        let reopened = service(dir.path());
        assert!(
            reopened
                .gateway_call
                .set(Box::new(|_, _, _, _| panic!(
                    "automatic job must not run inference"
                )))
                .is_ok()
        );
        run_job(&reopened, &mut m, NotesRun::Automatic).await;
        let saved = reopened.get(m.id).unwrap();
        assert!(saved.phase == Phase::TranscriptReady);
        assert_eq!(saved.error.as_deref(), Some(METERED_NOTES_MANUAL));
        assert_eq!(saved.transcription_ms, 10);
        assert_eq!(saved.segments.len(), 1);

        // A crash after dispatch begins is recovered as interrupted, never resumed or billed.
        m.phase = Phase::Writing;
        m.thread = None;
        reopened.save(&m).unwrap();
        let _router = router(reopened.chat.clone()).unwrap();
        let restored = reopened.get(m.id).unwrap();
        assert!(restored.phase == Phase::TranscriptReady);
        assert_eq!(restored.next_step, Some(NextStep::TryAgain));
        assert_eq!(
            restored.error.as_deref(),
            Some("Notes interrupted. Try again to use the saved transcript.")
        );
        assert_eq!(restored.transcription_ms, 10);
        assert!(reopened.chat.engine.lock().await.is_none());
    }

    #[tokio::test]
    async fn retry_requires_the_rendered_recording_and_metered_preference_before_dispatch() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let paid = gateway_preference();
        save_preference(&s, &paid);
        let mut m = fixture(&s);
        m.notes = None;
        m.phase = Phase::Failed;
        s.save(&m).unwrap();
        let revision = actions::revision(&s.get(m.id).unwrap()).unwrap();
        for body in [
            json!({"expectedRevision":revision}),
            json!({"expectedRevision":revision,"expectedNoteModel":null}),
            json!({"expectedRevision":revision,"expectedNoteModel":{"provider":paid.provider,"model":paid.model}}),
            json!({"expectedRevision":revision,"expectedNoteModel":{"provider":"different-provider","model":paid.model,"allowMetered":true}}),
            json!({"expectedRevision":revision,"expectedNoteModel":{"provider":paid.provider,"model":"different-model","allowMetered":true}}),
        ] {
            let input = serde_json::from_value(body).unwrap();
            let error = retry(State(s.clone()), Path(m.id), None, Json(input))
                .await
                .unwrap_err();
            assert_eq!(error.0, NOTE_MODEL_CHANGED);
        }
        let mut stale = retry_request(&s.get(m.id).unwrap(), Some(paid)).0;
        stale.expected_revision = Some("out of date".into());
        assert_eq!(
            retry(State(s.clone()), Path(m.id), None, Json(stale))
                .await
                .unwrap_err()
                .0,
            RECORDING_CHANGED
        );
        assert_eq!(actions::revision(&s.get(m.id).unwrap()).unwrap(), revision);
        assert!(s.chat.engine.lock().await.is_none());
    }

    #[tokio::test]
    async fn legacy_retry_payload_is_native_only_and_preserves_recording_metadata() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let mut m = fixture(&s);
        m.notes = None;
        m.phase = Phase::Failed;
        m.choice.date = "2026-10-01".into();
        m.choice.timezone = "Asia/Seoul".into();
        s.save(&m).unwrap();
        let legacy =
            || Json(serde_json::from_value(json!({"date":"2026-12-03","timezone":"UTC"})).unwrap());
        save_preference(&s, &gateway_preference());
        assert_eq!(
            retry(State(s.clone()), Path(m.id), None, legacy())
                .await
                .unwrap_err()
                .0,
            NOTE_MODEL_CHANGED
        );
        let reset = set_note_model(State(s.clone()), None, Json(None))
            .await
            .unwrap();
        assert!(reset.0.is_none());
        write(
            &s.dir.join("preferences.json"),
            &Preferences {
                disabled: true,
                ..Default::default()
            },
        )
        .unwrap();
        let accepted = retry(State(s.clone()), Path(m.id), None, legacy())
            .await
            .unwrap();
        assert_eq!(accepted.0, m.id);
        let _finished = s.worker.lock().await;
        let saved = s.get(m.id).unwrap();
        assert!(saved.phase == Phase::TranscriptReady);
        assert_eq!(saved.choice.date, "2026-10-01");
        assert_eq!(saved.choice.timezone, "Asia/Seoul");
        assert_eq!(saved.transcription_ms, m.transcription_ms);
        assert!(s.chat.engine.lock().await.is_none());
    }

    const GATEWAY: &str = super::super::turns::MEETING_GATEWAY_DEFAULT;

    #[test]
    fn gateway_preference_validation_rejects_missing_wrong_unready_or_unverified_pairs() {
        let model = gateway_preference();
        let provider = json!({"instanceId":model.provider, "driver":"codex", "enabled":true,
            "installed":true,"status":"ready","auth":{"status":"authenticated","endpoint":"http://127.0.0.1:8787/v1"},
            "models":[{"slug":model.model}],"meetingGateway":true});
        let catalog = |p| json!({"providers":[p]});
        assert!(gateway_model_ready(
            &catalog(provider.clone()),
            &model,
            GATEWAY
        ));
        assert!(!gateway_model_ready(
            &json!({"providers":[]}),
            &model,
            GATEWAY
        ));
        for (key, value) in [
            ("instanceId", json!("wrong-owner-route")),
            ("status", json!("checking")),
            ("models", json!([{ "slug": "gpt-stronger" }])),
            (
                "auth",
                json!({"status":"authenticated","endpoint":"https://unverified.example"}),
            ),
        ] {
            let mut changed = provider.clone();
            changed[key] = value;
            assert!(
                !gateway_model_ready(&catalog(changed), &model, GATEWAY),
                "{key}"
            );
        }
        assert!(!super::super::picker::meeting_subscription(&provider));
    }

    #[tokio::test]
    async fn metered_retry_uses_the_exact_pair_for_every_chunk_without_transcribing_again() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let paid = gateway_preference();
        save_preference(&s, &paid);
        let mut m = fixture(&s);
        m.notes = None;
        m.phase = Phase::Failed;
        m.thread = Some("previous-attempt".into());
        m.choice.date = "2026-10-01".into();
        for (i, marker) in ['a', 'b'].into_iter().enumerate() {
            let segment = Segment {
                start_ms: 5_000 * i as i64,
                end_ms: 5_000 * (i + 1) as i64,
                channel: None,
                text: marker.to_string().repeat(68 * 1024),
            };
            if i == 0 {
                m.segments[0] = segment;
            } else {
                m.segments.push(segment);
            }
        }
        s.save(&m).unwrap();
        let calls = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = calls.clone();
        let exact = paid.clone();
        // The paid retry goes to the configured gateway with that gateway's token.
        gateway::set_for_test(
            &s,
            "http://studio.tail1234.ts.net:8787",
            Some("fixture-token"),
        );
        assert!(s.gateway_call.set(Box::new(move |model, text, origin, token| {
            assert!(*model == exact);
            assert_eq!((origin, token), ("http://studio.tail1234.ts.net:8787", Some("fixture-token")));
            let i = count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            assert!(text.len() <= 128 * 1024 && text.contains("2026-10-01"));
            assert!(text.contains(&format!("\"index\":{i}")));
            assert!(!text.contains("Calendar event JSON") && !text.contains("Screen text JSON"));
            Ok(json!({"title":"Synthetic", "tldr":format!("Chunk {i}."),"topics":[],"decisions":[],"promises":[]}).to_string())
        })).is_ok());
        let accepted = retry(
            State(s.clone()),
            Path(m.id),
            None,
            retry_request(&s.get(m.id).unwrap(), Some(paid.clone())),
        )
        .await
        .unwrap();
        assert_eq!(accepted.0, m.id);
        let _finished = s.worker.lock().await;
        let saved = s.get(m.id).unwrap();
        assert!(saved.phase == Phase::Complete);
        assert_eq!(saved.notes.as_ref().unwrap().tldr, "Chunk 0.\nChunk 1.");
        assert_eq!(saved.transcription_ms, m.transcription_ms);
        assert_eq!(json!(saved.segments), json!(m.segments));
        assert_eq!(saved.provider.as_deref(), Some(paid.provider.as_str()));
        assert_eq!(saved.model.as_deref(), Some(paid.model.as_str()));
        assert!(saved.thread.is_none());
        assert!(diagram::for_detail(&s, &saved).3);
        assert!(s.chat.engine.lock().await.is_none());
        assert_eq!(calls.load(std::sync::atomic::Ordering::Relaxed), 2);
    }

    #[tokio::test]
    async fn changed_metered_preference_stops_a_retry_before_the_next_chunk() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let paid = gateway_preference();
        save_preference(&s, &paid);
        let mut m = fixture(&s);
        m.notes = None;
        m.phase = Phase::Failed;
        m.segments[0].text = "a".repeat(68 * 1024);
        m.segments.push(m.segments[0].clone());
        s.save(&m).unwrap();
        let path = s.dir.join("note-model.json");
        assert!(s.gateway_call.set(Box::new(move |model, text, _, _| {
            assert!(text.contains("\"index\":0"), "second chunk must not dispatch");
            let replacement = NoteModel { model: "gpt-stronger".into(), ..model.clone() };
            write(&path, &replacement).unwrap();
            Ok(json!({"title":"Synthetic","tldr":"First chunk.","topics":[],"decisions":[],"promises":[]}).to_string())
        })).is_ok());
        let accepted = retry(
            State(s.clone()),
            Path(m.id),
            None,
            retry_request(&s.get(m.id).unwrap(), Some(paid)),
        )
        .await
        .unwrap();
        assert_eq!(accepted.0, m.id);
        let _finished = s.worker.lock().await;
        let saved = s.get(m.id).unwrap();
        assert!(saved.phase == Phase::TranscriptReady);
        assert_eq!(saved.next_step, Some(NextStep::ChooseModel));
        assert_eq!(saved.error.as_deref(), Some(NOTE_MODEL_CHANGED));
        assert!(saved.notes.is_none());
    }

    #[tokio::test]
    async fn paid_retry_preserves_transport_errors_and_warns_for_an_invalid_note() {
        for (returned, expected) in [
            (
                Err(Failure("Synthetic sanitized transport failure.")),
                "Synthetic sanitized transport failure.",
            ),
            (
                Ok("not a meeting note".to_owned()),
                "The AI Gateway returned notes Arca could not use. Usage may have been billed.",
            ),
        ] {
            let dir = tempdir().unwrap();
            let s = service(dir.path());
            let paid = gateway_preference();
            save_preference(&s, &paid);
            let mut m = fixture(&s);
            m.notes = None;
            m.phase = Phase::Failed;
            s.save(&m).unwrap();
            let result = std::sync::Mutex::new(Some(returned));
            assert!(
                s.gateway_call
                    .set(Box::new(move |_, _, _, _| result
                        .lock()
                        .unwrap()
                        .take()
                        .expect("no retry")))
                    .is_ok()
            );
            let accepted = retry(
                State(s.clone()),
                Path(m.id),
                None,
                retry_request(&s.get(m.id).unwrap(), Some(paid)),
            )
            .await
            .unwrap();
            assert_eq!(accepted.0, m.id);
            let _finished = s.worker.lock().await;
            let saved = s.get(m.id).unwrap();
            assert!(saved.phase == Phase::TranscriptReady);
            assert_eq!(saved.next_step, Some(NextStep::TryAgain));
            assert_eq!(saved.error.as_deref(), Some(expected));
            assert!(saved.notes.is_none());
        }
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
        let reviews = s.brain().list_open_reviews(Some(ownership::KIND)).unwrap();
        assert_eq!(reviews.len(), 3);
        assert!(
            rows.iter()
                .all(|r| reviews.iter().any(|review| review.target_id == r.id))
        );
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
    fn a_retry_after_chat_uses_the_same_person_and_keeps_the_saved_promise() {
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
        assert!(
            s.brain()
                .event_entities(&event)
                .unwrap()
                .iter()
                .any(|person| person.id == saved[0].promisor_id)
        );
        // The owner, Mina shared across both sources, and Alex.
        assert_eq!(s.brain().list_people().unwrap().len(), 3);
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
            proposed_owner: None,
            voice_promisor: None,
            voice_name: None,
            who: "Alex".into(),
            what: "Book the venue".into(),
            beneficiary: Some("Mina".into()),
            due_segment: None,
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

    #[tokio::test]
    async fn an_unreadable_gateway_setting_stops_a_paid_retry_before_any_request() {
        let dir = tempdir().unwrap();
        let s = service(dir.path());
        let paid = gateway_preference();
        save_preference(&s, &paid);
        fs::write(s.dir.join("gateway.json"), b"{not json").unwrap();
        let mut m = fixture(&s);
        m.notes = None;
        m.phase = Phase::Failed;
        s.save(&m).unwrap();
        assert!(
            s.gateway_call
                .set(Box::new(|_, _, _, _| panic!(
                    "no request without a readable gateway"
                )))
                .is_ok()
        );
        let accepted = retry(
            State(s.clone()),
            Path(m.id),
            None,
            retry_request(&s.get(m.id).unwrap(), Some(paid)),
        )
        .await
        .unwrap();
        assert_eq!(accepted.0, m.id);
        let _finished = s.worker.lock().await;
        let saved = s.get(m.id).unwrap();
        assert!(saved.phase == Phase::TranscriptReady);
        assert_eq!(saved.next_step, Some(NextStep::ChooseModel));
        assert_eq!(
            saved.error.as_deref(),
            Some("could not read the AI Gateway setting")
        );
    }
}

#[cfg(test)]
mod ownership_tests;
