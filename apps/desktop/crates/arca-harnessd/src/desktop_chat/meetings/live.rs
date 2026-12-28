//! Speech recognized while a recording runs. Kept strictly apart from the
//! saved transcript: these temporary captions never feed the final
//! transcription pass. Only a person's explicit request can quote them.
//!
//! The background job never holds the capture lock: it reads the phase, drops
//! the lock, then reads PCM and decodes outside it. A round publishes only
//! when the capture slot still shows the same recording, so a stop, a new
//! recording or a different capture discards the lines instead of marking
//! stale text live.

use super::*;
use arca_audio::{OwnerSessions, transcribe::RecordingPcm};
use std::sync::Mutex;

pub(super) mod assist;
mod voices;

const SAMPLES_PER_MS: u64 = 16; // Capture PCM is 16 kHz mono.
/// A completed window can yield several timed, non-overlapping phrases.
const CHUNK: u64 = 12 * 1000 * SAMPLES_PER_MS;
/// New audio before an unfinished chunk is decoded again as provisional text.
const MIN_NEW: u64 = 2200 * SAMPLES_PER_MS;
/// A paused partial chunk shorter than this stays undecoded.
const FLUSH_MIN: u64 = 600 * SAMPLES_PER_MS;
/// Round cadence; also how often the provisional window is re-decoded.
const ROUND: Duration = Duration::from_millis(2400);
/// Consecutive failed windows before the recognizer steps back. Capture
/// itself is never pinned on recognition; this only pauses live text.
const MAX_FAILURES: u32 = 3;
/// After a long unseen stretch, follow only this much of the newest audio.
const MAX_CATCHUP_CHUNKS: u64 = 4;
/// Lines the status payload carries; older text stays out of every poll.
const STATUS_LINES: usize = 40;
const _: () = assert!(STATUS_LINES <= 40); // The bundled --live helper's limit.
/// The local decoder refuses windows over 16 s (16000 * 16 * 2 bytes).
const MAX_WINDOW: u64 = 16 * 1000 * SAMPLES_PER_MS;
const _: () = assert!(CHUNK <= MAX_WINDOW);

/// One recognized window: the decode hook of tests, the local engine otherwise.
pub(super) type Decode = Arc<dyn Fn(&[i16]) -> Result<String> + Send + Sync>;

#[derive(Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Line {
    channel: &'static str,
    start_ms: u64,
    end_ms: u64,
    text: String,
}

/// The only live data handed to the first saved speaker pass, in memory.
/// No caption text, model identities or audio survive stop in this value.
#[derive(Clone)]
pub(super) struct Label {
    pub channel: &'static str,
    pub start_ms: i64,
    pub end_ms: i64,
    pub number: usize,
}

#[derive(Default)]
struct State {
    id: Option<Uuid>,
    follower: Option<LiveJob>,
    voices: voices::Labels,
    speaker: voices::Worker,
    lines: Vec<Line>,
    /// Numbers people saw on lines that no longer fit. The saved transcript
    /// covers the whole recording and keeps the same ones.
    earlier: Vec<Label>,
    clipped: bool,
    provisional: Vec<Line>,
    active: bool,
    /// No recognizer can run (no local speech model, or it stepped back
    /// after failures): live text is off, so the panel stops promising it.
    unavailable: bool,
    download_bytes: Option<u64>,
    /// What the recognizer is told to hear.
    language: Option<&'static str>,
}

// The worker may be awaiting an unresponsive local helper. Abort on
// capture replacement as well as on stop, before another session reuses the slot.
struct LiveJob(tokio::task::AbortHandle);
impl Drop for LiveJob {
    fn drop(&mut self) {
        self.0.abort();
    }
}

fn numbered(voices: &voices::Labels, lines: &[Line]) -> impl Iterator<Item = Label> {
    lines.iter().filter_map(|line| {
        let number = voices.get(line.channel, [line.start_ms, line.end_ms])?;
        Some(Label {
            channel: line.channel,
            start_ms: line.start_ms.try_into().ok()?,
            end_ms: line.end_ms.try_into().ok()?,
            number,
        })
    })
}

impl State {
    fn recent(&self) -> &[Line] {
        &self.lines[self.lines.len().saturating_sub(STATUS_LINES)..]
    }

    fn display(&self, line: &Line) -> Value {
        let mut value = json!(line);
        if let Some(n) = self.voices.get(line.channel, [line.start_ms, line.end_ms]) {
            value["speakerNumber"] = json!(n);
        }
        value
    }

    fn append(&mut self, lines: Vec<Line>) {
        if lines.is_empty() {
            return;
        }
        self.lines.extend(lines);
        self.lines.sort_by_key(|line| (line.start_ms, line.end_ms));
        // Keep a bounded local context for an explicit question. Audio, the
        // speaker helper and the polling response each have their own bounds.
        let mut bytes = 0;
        let keep = self
            .lines
            .iter()
            .rev()
            .take(1024)
            .take_while(|line| {
                bytes += line.text.len();
                bytes <= 128 * 1024
            })
            .count()
            .max(STATUS_LINES);
        let cut = self.lines.len().saturating_sub(keep);
        if cut > 0 {
            self.clipped = true;
            self.earlier
                .extend(numbered(&self.voices, &self.lines[..cut]));
            self.lines.drain(..cut);
            self.voices.retain(&self.lines);
        }
    }
}

/// Follows the language of one recording the way its transcript will: the saved choice, or
/// what is heard, asked again as the recording grows and until it is long enough to trust.
#[derive(Default)]
struct Listener {
    language: Option<&'static str>,
    ask_at: u64,
}
const FIRST_QUESTION: u64 = 8 * 1000 * SAMPLES_PER_MS;
const LAST_QUESTION: u64 = 120 * 1000 * SAMPLES_PER_MS;

impl Listener {
    async fn hear(&mut self, s: &MeetingsApp, tracks: &[RecordingPcm]) -> &'static str {
        let prefs = s.prefs().unwrap_or_default();
        if let Some(saved) = prefs.transcription_language.as_deref() {
            return language::code(saved).unwrap_or("en");
        }
        let usual = language::spoken_here(&prefs);
        let heard = tracks.iter().map(|pcm| pcm.total_samples()).max();
        let heard = heard.unwrap_or_default();
        if heard >= self.ask_at.max(FIRST_QUESTION) && self.ask_at <= LAST_QUESTION {
            self.ask_at = heard * 2;
            let audio: Vec<&dyn language::Audio> = tracks.iter().map(|pcm| pcm as _).collect();
            let answer = language::heard(s, &inference::model_path(s), &audio, &usual).await;
            self.language = answer.unwrap_or_default().or(self.language);
        }
        self.language.unwrap_or(usual[0])
    }
}

/// What the status endpoint reads (a cached projection, never audio or disk
/// scans), the decode hook of tests, and the worker slot of the local engine.
#[derive(Default)]
pub(super) struct Shared {
    state: Mutex<State>,
    model: std::sync::OnceLock<Decode>,
    worker: tokio::sync::Mutex<Option<inference::TalkDecoder>>,
}

impl Shared {
    /// The cached projection, or `None` before the first round and after the
    /// recording it belonged to ended.
    pub(super) fn snapshot(&self, id: Uuid) -> Option<Value> {
        let state = self.state.lock().ok()?;
        if state.id != Some(id)
            || (!state.active
                && !state.unavailable
                && state.lines.is_empty()
                && state.provisional.is_empty())
        {
            return None;
        }
        let lines = state
            .recent()
            .iter()
            .map(|line| state.display(line))
            .collect::<Vec<_>>();
        let mut view = json!({
            "active": state.active,
            "unavailable": state.unavailable,
            "lines": lines,
            "provisional": state.provisional,
        });
        if state.lines.len() > STATUS_LINES {
            view["priorLines"] = json!(state.lines.len() - STATUS_LINES);
        }
        if state.clipped {
            view["clipped"] = json!(true);
        }
        if state.unavailable
            && let Some(bytes) = state.download_bytes
        {
            view["downloadBytes"] = json!(bytes);
        }
        Some(view)
    }

    fn edit(&self, f: impl FnOnce(&mut State)) {
        if let Ok(mut state) = self.state.lock() {
            f(&mut state);
        }
    }

    pub(super) fn begin(&self, id: Uuid) {
        self.edit(|state| {
            *state = State {
                id: Some(id),
                ..State::default()
            }
        });
    }

    fn attach(&self, id: Uuid, job: tokio::task::AbortHandle) {
        let job = LiveJob(job);
        self.edit(move |state| {
            if state.id == Some(id) {
                state.follower = Some(job);
            }
        });
    }

    pub(super) fn pause(&self, id: Uuid) {
        self.edit(|state| {
            if state.id == Some(id) {
                state.provisional.clear();
                state.active = false;
            }
        });
    }

    pub(super) fn finish(&self, id: Uuid) -> Vec<Label> {
        let mut stopped = State::default();
        self.edit(|state| {
            if state.id == Some(id) {
                stopped = std::mem::take(state);
            }
        });
        let mut labels = std::mem::take(&mut stopped.earlier);
        labels.extend(numbered(&stopped.voices, &stopped.lines));
        labels
    }

    pub(super) fn clear(&self, id: Uuid) {
        self.edit(|state| {
            if state.id == Some(id) {
                *state = State::default();
            }
        });
    }

    fn publish(
        &self,
        id: Uuid,
        lines: Vec<Line>,
        provisional: Vec<Line>,
        active: bool,
        unavailable: bool,
    ) {
        self.edit(move |state| {
            if state.id != Some(id) {
                return;
            }
            state.append(lines);
            state.provisional = if active { provisional } else { Vec::new() };
            state.active = active;
            state.unavailable = unavailable;
        });
    }

    async fn engine_decode(&self, s: &MeetingsApp, pcm: &[u8]) -> Result<Value> {
        let language = self.state.lock().ok().and_then(|state| state.language);
        let mut slot = self.worker.lock().await;
        let mut worker = inference::TalkDecoder::installed(s, slot.take(), language).await?;
        let value = match worker.transcribe(pcm).await {
            Ok(value) => value,
            Err(_) => {
                // The idle expiry can win the race between try_wait and write.
                drop(worker);
                worker = inference::TalkDecoder::installed(s, None, language).await?;
                worker.transcribe(pcm).await?
            }
        };
        *slot = Some(worker);
        Ok(value)
    }

    #[cfg(test)]
    pub(super) fn set_decode(&self, decode: Decode) {
        let _ = self.model.set(decode);
    }
}

pub(super) fn spawn(app: MeetingsApp, id: Uuid) {
    let s = app.clone();
    let job = tokio::spawn(async move {
        // Account for decoding time instead of adding it to every caption interval.
        let mut ticks = tokio::time::interval_at(tokio::time::Instant::now() + ROUND, ROUND);
        ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut progress = [0u64; 2];
        let mut failures = 0u32;
        let mut listener = Listener::default();
        loop {
            ticks.tick().await;
            if matches!(
                round(&s, id, &mut progress, &mut failures, &mut listener).await,
                Round::Ended
            ) {
                s.live.clear(id);
                return;
            }
        }
    });
    app.live.attach(id, job.abort_handle());
}

/// What the capture slot says about this recording. The lock is held only for
/// this read; PCM reading and decoding happen outside it.
enum Watch {
    Busy,
    Ended,
    Phase(arca_audio::Phase),
}

fn watch(s: &MeetingsApp, id: Uuid) -> Watch {
    let Ok(guard) = s.capture.try_lock() else {
        return Watch::Busy;
    };
    match guard.as_ref() {
        Some(active) if active.id() == id => Watch::Phase(active.phase()),
        _ => Watch::Ended,
    }
}

enum Round {
    Published,
    Discarded,
    Ended,
}

/// Read the bounded local transcript when opening a long recording. The
/// ordinary capture poll continues to carry only its last few lines.
pub(super) async fn history(
    axum::extract::State(s): axum::extract::State<MeetingsApp>,
    Path(id): Path<Uuid>,
    phone: Option<Extension<super::super::idle::FromPhone>>,
) -> Result<Json<Vec<Value>>> {
    require_local(phone)?;
    assist::current(&s, id).await?;
    let state = s
        .live
        .state
        .lock()
        .map_err(|_| Failure("live text unavailable"))?;
    if state.id != Some(id) {
        return Err(Failure("this recording has ended"));
    }
    Ok(Json(
        state.lines.iter().map(|line| state.display(line)).collect(),
    ))
}

/// Only a local, explicit action may install the live recognizer. Recheck
/// the recording after the shared model lock/download, never block stop.
pub(super) async fn prepare(
    axum::extract::State(s): axum::extract::State<MeetingsApp>,
    Path(id): Path<Uuid>,
    phone: Option<Extension<super::super::idle::FromPhone>>,
) -> Result<Json<bool>> {
    require_local(phone)?;
    assist::current(&s, id).await?;
    inference::prepare_live(&s).await?;
    assist::current(&s, id).await?;
    Ok(Json(true))
}

async fn round(
    s: &MeetingsApp,
    id: Uuid,
    progress: &mut [u64; 2],
    failures: &mut u32,
    listener: &mut Listener,
) -> Round {
    let phase = match watch(s, id) {
        Watch::Busy => return Round::Discarded,
        Watch::Ended => return Round::Ended,
        Watch::Phase(phase) => phase,
    };
    let paused = phase == arca_audio::Phase::Paused;
    if phase != arca_audio::Phase::Recording && !paused {
        return Round::Discarded;
    }
    let mut lines = Vec::new();
    let mut provisional = Vec::new();
    let mut clipped = false;
    let unavailable = !inference::local_ready(s) || *failures >= MAX_FAILURES;
    let download = if unavailable {
        inference::live_download(s)
    } else {
        None
    };
    if !unavailable && let Some(session) = session_dir(s, id) {
        let tracks = tracks(&session);
        let pcm: Vec<_> = tracks
            .iter()
            .filter_map(|(_, files)| RecordingPcm::on_timeline(files.clone()).ok())
            .collect();
        let language = listener.hear(s, &pcm).await;
        s.live.edit(|state| {
            if state.id == Some(id) {
                state.language = Some(language);
            }
        });
        for (channel, files) in tracks {
            if *failures >= MAX_FAILURES {
                break;
            }
            clipped |= follow(
                s,
                channel,
                files,
                progress,
                failures,
                paused,
                &mut lines,
                &mut provisional,
            )
            .await;
        }
    }
    // Only the cached publication takes the slot lock. An old decoder cannot
    // publish a line into a newer recording or mark a paused capture live.
    let guard = s.capture.lock().await;
    let Some(capture) = guard.as_ref().filter(|capture| capture.id() == id) else {
        return Round::Ended;
    };
    let unavailable = unavailable || *failures >= MAX_FAILURES;
    let active = capture.phase() == arca_audio::Phase::Recording && !unavailable;
    let mut changed = [false; 2];
    for line in &lines {
        changed[index_of(line.channel)] = true;
    }
    if unavailable || clipped {
        s.live.edit(|state| {
            if state.id == Some(id) {
                state.clipped |= clipped;
                state.download_bytes = download;
            }
        });
    }
    s.live.publish(id, lines, provisional, active, unavailable);
    drop(guard);
    if changed.contains(&true) {
        drop(voices::refresh(s, id, changed));
    }
    Round::Published
}

/// Find a pause near the right edge of a caption window. A fixed cut through
/// a name or a date can make Whisper guess the end and miss the next word.
fn utterance_end(samples: &[i16]) -> usize {
    inference::speech_boundary(samples)
}

/// Follows one channel of the recording: completed windows become final lines, the
/// unfinished chunk is re-decoded as provisional text, or flushed to a final
/// line on pause so pause never leaves text marked live.
#[allow(clippy::too_many_arguments)]
async fn follow(
    s: &MeetingsApp,
    channel: &'static str,
    files: Track,
    progress: &mut [u64; 2],
    failures: &mut u32,
    paused: bool,
    lines: &mut Vec<Line>,
    provisional: &mut Vec<Line>,
) -> bool {
    // A torn trailing write is transient: skip this round and read it whole later.
    let Ok(pcm) = RecordingPcm::on_timeline(files) else {
        return false;
    };
    let total = pcm.total_samples();
    let cursor = &mut progress[index_of(channel)];
    // A temporarily missing part must not move the cursor backwards.
    let earliest = total.saturating_sub(MAX_CATCHUP_CHUNKS * CHUNK);
    let skipped = pcm
        .next_recorded(*cursor)
        .is_some_and(|frame| frame < earliest);
    if *cursor < earliest {
        *cursor = pcm.next_recorded(earliest).unwrap_or(total);
    }
    let mut at = *cursor;
    while total.saturating_sub(at) >= CHUNK {
        let Ok(audio) = inference::read_capture(&pcm, at, CHUNK, true).await else {
            *cursor = at;
            return skipped;
        };
        let samples = audio.samples;
        // If the only speech arrived at the very end of this window,
        // keep it for the next one. Skip exact zeroes only, with 500 ms
        // of lead-in. A pause still flushes this same pending reply.
        if let Some(first) = samples.iter().position(|&x| x != 0)
            && samples.len() - first < MIN_NEW as usize
        {
            at += first as u64 - 500 * SAMPLES_PER_MS;
            continue;
        }
        let samples = &samples[..utterance_end(&samples)];
        match decode_window(s, samples).await {
            Ok(reply) => {
                lines.extend(phrases(&reply, channel, at, samples));
                *failures = 0;
            }
            Err(_) => {
                *failures += 1;
                *cursor = at;
                return skipped;
            }
        }
        at += samples.len() as u64;
    }
    let tail = total.saturating_sub(at);
    if *failures < MAX_FAILURES
        && tail > 0
        && (tail >= MIN_NEW && !paused || tail >= FLUSH_MIN && paused)
    {
        let Ok(audio) = inference::read_capture(&pcm, at, tail, true).await else {
            *cursor = at;
            return skipped;
        };
        let samples = audio.samples;
        // Automatic language detection guesses on a single syllable.
        // Count context between the first and last nonzero samples. Do
        // not advance this cursor until a full window or pause.
        let onset = samples.iter().position(|&x| x != 0);
        if !paused
            && let Some(first) = onset
            && samples[first..].iter().rposition(|&x| x != 0).unwrap_or(0) + 1 < 1200 * 16
        {
            *cursor = at;
            return skipped;
        }
        match decode_window(s, &samples).await {
            Ok(reply) => {
                if paused {
                    lines.extend(phrases(&reply, channel, at, &samples));
                    at = total;
                } else if let Some(text) = reply["text"]
                    .as_str()
                    .filter(|t| t.chars().any(char::is_alphanumeric))
                {
                    // The other channel may already have a committed turn
                    // during this window's leading digital silence.
                    provisional.push(Line {
                        channel,
                        start_ms: (at + onset.unwrap_or(0) as u64) / SAMPLES_PER_MS,
                        end_ms: total / SAMPLES_PER_MS,
                        text: text.to_owned(),
                    });
                }
                *failures = 0;
            }
            Err(_) => *failures += 1,
        }
    } else if paused && tail > 0 && tail < FLUSH_MIN {
        // A too-short tail keeps nothing live and never re-decodes on resume.
        at = total;
    }
    *cursor = at;
    skipped
}

fn index_of(channel: &str) -> usize {
    usize::from(channel == "system")
}

/// Preserve the full caption when an older helper has no segment timing,
/// or when even one offset would drop or reorder part of the text.
fn phrases(reply: &Value, channel: &'static str, at: u64, samples: &[i16]) -> Vec<Line> {
    let text = reply["text"].as_str().unwrap_or_default().trim();
    if text.is_empty() {
        return Vec::new();
    }
    let offset = at / SAMPLES_PER_MS;
    let duration = samples.len() as u64 / SAMPLES_PER_MS;
    let fallback = || {
        vec![Line {
            channel,
            start_ms: offset,
            end_ms: offset + duration,
            text: text.to_owned(),
        }]
    };
    let Some(items) = reply["segments"].as_array() else {
        return fallback();
    };
    let mut rows = Vec::new();
    let mut previous = 0;
    for item in items {
        let (Some(start), Some(end), Some(phrase)) = (
            item["startMs"].as_u64(),
            item["endMs"].as_u64(),
            item["text"].as_str(),
        ) else {
            return fallback();
        };
        if start < previous || end <= start || end > duration || phrase.trim().is_empty() {
            return fallback();
        }
        rows.push(Segment {
            start_ms: start as i64,
            end_ms: end as i64,
            channel: None,
            text: phrase.to_owned(),
        });
        previous = end;
    }
    if rows
        .iter()
        .map(|row| row.text.as_str())
        .collect::<Vec<_>>()
        .join(" ")
        != text
    {
        return fallback();
    }
    inference::align_speech(&mut rows, samples, 0);
    rows.retain(|row| row.text.chars().any(char::is_alphanumeric));
    // Decoder offsets can collapse even on long, intelligible speech. If
    // the timing looks impossible, recover the full caption. Only suppress
    // a sentence when even the whole window has too little audio for it.
    let letters = |text: &str| text.chars().filter(|c| c.is_alphanumeric()).count() as i64;
    if rows
        .iter()
        .any(|row| letters(&row.text) > 2 + (row.end_ms - row.start_ms) / 32)
    {
        let first = samples
            .iter()
            .position(|&s| s != 0)
            .unwrap_or(samples.len());
        let last = samples.iter().rposition(|&s| s != 0).map_or(0, |i| i + 1);
        if letters(text) > 2 + (last.saturating_sub(first) / (16 * 32)) as i64 {
            return Vec::new();
        }
        return fallback();
    }
    rows.into_iter()
        .map(|row| Line {
            channel,
            start_ms: offset + row.start_ms as u64,
            end_ms: offset + row.end_ms as u64,
            text: row.text,
        })
        .collect()
}

async fn decode_window(s: &MeetingsApp, samples: &[i16]) -> Result<Value> {
    if let Some(model) = s.live.model.get() {
        return model(samples).map(|text| json!({"text":text}));
    }
    if samples.iter().all(|&sample| sample == 0) {
        return Ok(Value::String(String::new()));
    }
    let bytes = samples
        .iter()
        .copied()
        .flat_map(|sample| sample.to_le_bytes())
        .collect::<Vec<u8>>();
    tokio::time::timeout(Duration::from_secs(15), s.live.engine_decode(s, &bytes))
        .await
        .map_err(|_| Failure("caption decoder timed out"))?
}

/// The validated session of this recording, opened read-only each round so an
/// owner change or a removed session stops the follower.
fn session_dir(s: &MeetingsApp, id: Uuid) -> Option<std::path::PathBuf> {
    let sessions = OwnerSessions::open_existing(&s.chat.state, "desktop").ok()?;
    sessions
        .open_prepared(&id.to_string())
        .ok()
        .map(|dir| dir.path().to_path_buf())
}

type Track = Vec<(u64, arca_audio::PartFile)>;

/// Both captioning and speaker analysis read the same sample clock as
/// playback. A torn last write can be retried in the next round.
fn tracks(session: &std::path::Path) -> Vec<(&'static str, Track)> {
    let Ok(snapshot) = arca_audio::RecordingArtifacts::open_growing(session) else {
        return Vec::new();
    };
    let mut mic = Vec::new();
    let mut system = Vec::new();
    for (start, part) in snapshot.timeline() {
        for file in part {
            let track = match file.channel {
                arca_audio::Channel::Microphone => &mut mic,
                arca_audio::Channel::SystemAudio => &mut system,
            };
            track.push((start, file.clone()));
        }
    }
    [("mic", mic), ("system", system)]
        .into_iter()
        .filter(|(_, files)| !files.is_empty())
        .collect()
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn service(path: &FsPath) -> MeetingsApp {
        super::super::tests::service_with(path, share::Share::new(Arc::new(share::Offline)))
    }

    #[tokio::test]
    async fn local_history_includes_older_final_lines_only_until_this_capture_ends() {
        let tmp = tempfile::tempdir().unwrap();
        let s = service(tmp.path());
        let id = Uuid::new_v4();
        *s.capture.lock().await = Some(capture::Active::occupying(id));
        s.live.begin(id);
        let line = |i: u64| Line {
            channel: "mic",
            start_ms: i * 1000,
            end_ms: (i + 1) * 1000,
            text: format!("item {i}"),
        };
        s.live
            .publish(id, (0..45).map(line).collect(), vec![line(45)], true, false);
        s.live.edit(|state| {
            state.voices.update(
                "mic",
                &[[0, 1000], [1000, 2000]],
                &[Some("private".into()), Some("private".into())],
            )
        });
        let poll = s.live.snapshot(id).unwrap();
        assert_eq!(poll["priorLines"], 5);
        assert_eq!(poll["lines"].as_array().unwrap().len(), STATUS_LINES);
        let history =
            |session, phone| history(axum::extract::State(s.clone()), Path(session), phone);
        assert!(
            history(id, Some(Extension(super::super::super::idle::FromPhone)))
                .await
                .is_err()
        );
        assert!(history(Uuid::new_v4(), None).await.is_err());
        let Json(lines) = history(id, None).await.unwrap();
        assert_eq!(lines.len(), 45);
        assert_eq!(lines[0]["speakerNumber"], 1);
        assert!(!lines[0].to_string().contains("private"));
        assert_eq!(lines[44]["text"], "item 44");
        s.live
            .publish(id, (45..1600).map(line).collect(), vec![], true, false);
        let poll = s.live.snapshot(id).unwrap();
        assert_eq!(poll["clipped"], true);
        assert_eq!(poll["priorLines"], 1024 - STATUS_LINES);
        assert_eq!(history(id, None).await.unwrap().0.len(), 1024);
        // The two numbered lines left the list, but their numbers were shown.
        let labels = s.live.finish(id);
        assert_eq!(
            labels
                .iter()
                .map(|label| (label.start_ms, label.number))
                .collect::<Vec<_>>(),
            [(0, 1), (1000, 1)]
        );
        assert!(history(id, None).await.is_err());
        s.live.begin(id);
        *s.capture.lock().await = None;
        assert!(history(id, None).await.is_err());
    }

    #[tokio::test]
    async fn digital_silence_never_spawns_a_decoder() {
        let tmp = tempfile::tempdir().unwrap();
        let s = service(tmp.path());
        let result = decode_window(&s, &[0; 16_000]).await.unwrap();
        assert_eq!(result, "");
        assert!(s.live.worker.lock().await.is_none());
    }

    #[tokio::test]
    async fn ending_a_recording_releases_an_inflight_decoder_and_a_followup_can_start() {
        let tmp = tempfile::tempdir().unwrap();
        let s = service(tmp.path());
        let id = Uuid::new_v4();
        s.live.begin(id);
        let app = s.clone();
        let (entered, started) = tokio::sync::oneshot::channel();
        let job = tokio::spawn(async move {
            let _slot = app.live.worker.lock().await;
            let _ = entered.send(());
            std::future::pending::<()>().await;
        });
        s.live.attach(id, job.abort_handle());
        started.await.unwrap();
        s.live.clear(id);
        assert!(
            tokio::time::timeout(Duration::from_millis(500), job)
                .await
                .unwrap()
                .unwrap_err()
                .is_cancelled()
        );
        assert!(s.live.worker.try_lock().is_ok());
        let other = Uuid::new_v4();
        s.live.begin(other);
        let stale = tokio::spawn(std::future::pending::<()>());
        s.live.attach(id, stale.abort_handle());
        assert!(
            tokio::time::timeout(Duration::from_millis(500), stale)
                .await
                .unwrap()
                .unwrap_err()
                .is_cancelled()
        );
        assert_eq!(s.live.state.lock().unwrap().id, Some(other));
    }

    #[tokio::test]
    async fn only_local_explicit_setup_can_fetch_while_this_capture_is_active() {
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path().join("state");
        fs::create_dir_all(&state).unwrap();
        let s = service(&state);
        let id = Uuid::new_v4();
        *s.capture.lock().await = Some(capture::Active::occupying(id));
        s.live.begin(id);
        let install =
            |session, phone| prepare(axum::extract::State(s.clone()), Path(session), phone);
        assert!(install(id, None).await.is_err()); // No decoder binary.
        let helper = tmp.path().join("whisper/talk-decoder");
        fs::create_dir_all(helper.parent().unwrap()).unwrap();
        fs::write(helper, b"unused").unwrap();
        let lock = s.model_dir.join("model.lock");
        let needed = inference::live_download(&s);
        assert_eq!(needed, Some(inference::MODEL_BYTES));
        assert!(
            install(id, Some(Extension(super::super::super::idle::FromPhone)))
                .await
                .is_err()
        );
        assert!(install(Uuid::new_v4(), None).await.is_err());
        assert!(!lock.exists());
        assert!(install(id, None).await.is_err()); // No network in tests.
        assert!(lock.exists());
        fs::File::create(s.model_dir.join("large-v3-turbo-q5_0.bin"))
            .unwrap()
            .set_len(inference::MODEL_BYTES)
            .unwrap();
        assert!(install(id, None).await.unwrap().0);
        assert!(inference::local_ready(&s));
        assert!(inference::live_download(&s).is_none());
        assert!(s.live.worker.lock().await.is_none());
        assert!(s.talk_worker.lock().await.is_none());
        *s.capture.lock().await = None;
        assert!(install(id, None).await.is_err());
    }

    #[tokio::test]
    async fn waiting_for_the_download_does_not_hold_capture_and_rejects_a_stale_result() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("state");
        fs::create_dir_all(&path).unwrap();
        let s = service(&path);
        fs::create_dir_all(tmp.path().join("whisper")).unwrap();
        fs::write(tmp.path().join("whisper/talk-decoder"), []).unwrap();
        fs::create_dir_all(&s.model_dir).unwrap();
        let file = fs::File::create(s.model_dir.join("model.lock")).unwrap();
        file.lock().unwrap();
        let id = Uuid::new_v4();
        *s.capture.lock().await = Some(capture::Active::occupying(id));
        let task = prepare(axum::extract::State(s.clone()), Path(id), None);
        tokio::pin!(task);
        assert!(
            tokio::time::timeout(Duration::from_millis(50), &mut task)
                .await
                .is_err()
        );
        *s.capture.try_lock().unwrap() = Some(capture::Active::occupying(Uuid::new_v4()));
        fs::File::create(s.model_dir.join("large-v3-turbo-q5_0.bin"))
            .unwrap()
            .set_len(inference::MODEL_BYTES)
            .unwrap();
        drop(file);
        assert!(matches!(
            task.await,
            Err(Failure("this recording has ended"))
        ));
    }

    #[tokio::test]
    async fn live_decoder_only_uses_installed_models_even_if_one_disappears() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join("state");
        fs::create_dir_all(&path).unwrap();
        let s = service(&path);
        let helper = tmp.path().join("whisper/talk-decoder");
        fs::create_dir_all(helper.parent().unwrap()).unwrap();
        fs::write(helper, b"unused").unwrap();
        fs::create_dir_all(&s.model_dir).unwrap();
        let model = s.model_dir.join("large-v3-turbo-q5_0.bin");
        fs::File::create(&model)
            .unwrap()
            .set_len(inference::MODEL_BYTES)
            .unwrap();
        assert!(inference::local_ready(&s));
        fs::remove_file(model).unwrap();
        assert!(s.live.engine_decode(&s, &[5; 100]).await.is_err());
        assert!(
            !s.model_dir.join("model.lock").exists(),
            "live must never start the downloader"
        );
        assert!(s.live.worker.lock().await.is_none());
    }

    /// The CAF layout capture writes: a 68-byte header, then PCM16 frames.
    pub(in super::super) fn caf_header() -> Vec<u8> {
        let mut bytes = Vec::with_capacity(68);
        bytes.extend_from_slice(b"caff\x00\x01\x00\x00");
        bytes.extend_from_slice(b"desc");
        bytes.extend_from_slice(&32u64.to_be_bytes());
        bytes.extend_from_slice(&16000f64.to_be_bytes());
        bytes.extend_from_slice(b"lpcm");
        for field in [2u32, 2, 1, 1, 16] {
            bytes.extend_from_slice(&field.to_be_bytes());
        }
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&u64::MAX.to_be_bytes());
        bytes.extend_from_slice(&0u32.to_be_bytes());
        bytes
    }

    fn write_caf(path: &std::path::Path, samples: usize) {
        let mut bytes = caf_header();
        bytes.resize(68 + samples * 2, 0);
        fs::write(path, bytes).unwrap();
    }

    fn heard() -> Decode {
        Arc::new(|samples: &[i16]| Ok(format!("heard {}", samples.len())))
    }

    fn session(s: &MeetingsApp) -> std::path::PathBuf {
        let sessions = OwnerSessions::open(&s.chat.state, "desktop").unwrap();
        let dir = sessions.create(&Uuid::new_v4().to_string()).unwrap();
        dir.path().to_path_buf()
    }

    async fn follow_channel(
        s: &MeetingsApp,
        files: Vec<std::path::PathBuf>,
        progress: &mut [u64; 2],
        failures: &mut u32,
        paused: bool,
    ) -> (Vec<Line>, Vec<Line>) {
        let mut lines = Vec::new();
        let mut provisional = Vec::new();
        let channel = if files[0].ends_with("systemAudio.caf") {
            "system"
        } else {
            "mic"
        };
        let (_, track) = tracks(files[0].parent().unwrap())
            .into_iter()
            .find(|(name, _)| *name == channel)
            .unwrap();
        assert!(track.iter().map(|(_, f)| &f.path).eq(&files));
        follow(
            s,
            channel,
            track,
            progress,
            failures,
            paused,
            &mut lines,
            &mut provisional,
        )
        .await;
        (lines, provisional)
    }

    #[tokio::test]
    async fn delayed_caption_setup_warns_about_skipped_audio_until_capture_ends() {
        use arca_audio::fake::{FixtureSource, ManualClock};
        use arca_audio::{PcmPacket, Recording, SourceEvent};
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path().join("state");
        fs::create_dir_all(&state).unwrap();
        let s = service(&state);
        s.set_capture_recorder(Arc::new(|_| {
            let speech = FixtureSource::new([vec![SourceEvent::Pcm(PcmPacket {
                sample_rate: 16000,
                channels: 1,
                samples: vec![0.1; 1600],
            })]]);
            Recording::new(Box::new(speech), None, Box::new(ManualClock::default()))
        }));
        let Json(started) = capture::command(
            axum::extract::State(s.clone()),
            Path("start".into()),
            Json(Choice::default()),
        )
        .await
        .unwrap();
        let id: Uuid = serde_json::from_value(started["sessionId"].clone()).unwrap();
        s.live.begin(id); // Run the rounds below without the background timer.
        s.live.set_decode(heard());
        let dir = session_dir(&s, id).unwrap();
        let audio = dir.join("microphone.caf");
        tokio::time::timeout(Duration::from_secs(3), async {
            while !matches!(watch(&s, id), Watch::Phase(arca_audio::Phase::Recording)) {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
        let decoder = tmp.path().join("whisper/talk-decoder");
        fs::create_dir_all(decoder.parent().unwrap()).unwrap();
        fs::write(decoder, b"unused").unwrap();
        fs::create_dir_all(&s.model_dir).unwrap();
        fs::File::create(s.model_dir.join("large-v3-turbo-q5_0.bin"))
            .unwrap()
            .set_len(inference::MODEL_BYTES)
            .unwrap();
        let size = (MAX_CATCHUP_CHUNKS + 1) * CHUNK;
        write_caf(&audio, size as usize);
        let mut progress = [0; 2];
        let mut listener = Listener::default();
        for _ in 0..2 {
            for _ in 0..100 {
                if matches!(
                    round(&s, id, &mut progress, &mut 0, &mut listener).await,
                    Round::Published
                ) {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            let poll = s.live.snapshot(id).unwrap();
            assert_eq!(poll["lines"][0]["startMs"], CHUNK / SAMPLES_PER_MS);
            assert_eq!(poll["clipped"], true);
            assert_eq!(progress[0], size);
            assert_eq!(fs::metadata(&audio).unwrap().len(), 68 + 2 * size);
        }
        let other = Uuid::new_v4();
        s.live.begin(other);
        s.live.publish(other, vec![], vec![], true, false);
        assert!(s.live.snapshot(other).unwrap().get("clipped").is_none());
    }

    #[tokio::test]
    async fn keep_a_late_opening_syllable_with_the_next_words() {
        let tmp = tempfile::tempdir().unwrap();
        let s = service(tmp.path());
        s.live.set_decode(heard());
        let path = tmp.path().join("systemAudio.caf");
        let mut audio = vec![0_i16; CHUNK as usize];
        audio[10 * 16_000..10 * 16_000 + 4800].fill(800);
        audio[11 * 16_000..].fill(700);
        let mut data = caf_header();
        data.extend(audio.iter().flat_map(|v| v.to_le_bytes()));
        fs::write(&path, &data).unwrap();
        let mut progress = [0, 0];
        let (lines, _) = follow_channel(&s, vec![path.clone()], &mut progress, &mut 0, false).await;
        assert!(lines.is_empty());
        assert!((8 * 16_000..10 * 16_000).contains(&progress[1]));
        let (lines, _) = follow_channel(&s, vec![path], &mut progress, &mut 0, true).await;
        assert_eq!(lines.len(), 1);
        assert!(lines[0].start_ms < 10_000);
        assert_eq!(lines[0].end_ms, 12_000);
    }

    #[tokio::test]
    async fn long_silent_lead_in_is_not_context_for_language_detection() {
        let tmp = tempfile::tempdir().unwrap();
        let s = service(tmp.path());
        s.live.set_decode(heard());
        let path = tmp.path().join("microphone.caf");
        let mut bytes = caf_header();
        bytes.resize(68 + 32_000 * 4, 0);
        let mut progress = [0, 0];
        for expected in [0, 1] {
            bytes.extend(std::iter::repeat_n(2_i16.to_le_bytes(), 14_400).flatten());
            fs::write(&path, &bytes).unwrap();
            let (_, draft) =
                follow_channel(&s, vec![path.clone()], &mut progress, &mut 0, false).await;
            assert_eq!(draft.len(), expected);
            assert_eq!(progress, [0, 0]);
        }
    }

    #[tokio::test]
    async fn a_provisional_reply_starts_at_speech_even_if_its_channel_was_quiet() {
        let tmp = tempfile::tempdir().unwrap();
        let s = service(tmp.path());
        s.live.set_decode(heard());
        let path = tmp.path().join("microphone.caf");
        let mut data = caf_header();
        data.resize(68 + 4 * 32_000, 0);
        data.extend(std::iter::repeat_n(1_i16.to_le_bytes(), 2 * 16_000).flatten());
        fs::write(&path, &data).unwrap();
        let mut progress = [16_000, 0];
        let (lines, pending) = follow_channel(&s, vec![path], &mut progress, &mut 0, false).await;
        assert!(lines.is_empty());
        assert_eq!((pending[0].start_ms, pending[0].end_ms), (4000, 6000));
        assert_eq!(progress, [16_000, 0]);
    }

    #[tokio::test]
    async fn wait_for_more_than_a_word_tail_before_showing_provisional_text() {
        let tmp = tempfile::tempdir().unwrap();
        let s = service(tmp.path());
        s.live.set_decode(Arc::new(|_| Ok("네.".into())));
        let path = tmp.path().join("microphone.caf");
        let mut data = caf_header();
        data.extend(std::iter::repeat_n(1_i16.to_le_bytes(), 1800).flatten());
        data.resize(68 + 3 * 32_000, 0);
        fs::write(&path, &data).unwrap();
        let mut progress = [0; 2];
        let mut failures = 0;
        for paused in [false, true] {
            let (lines, draft) =
                follow_channel(&s, vec![path.clone()], &mut progress, &mut failures, paused).await;
            assert!(draft.is_empty());
            assert_eq!(lines.len(), usize::from(paused));
        }
    }

    #[tokio::test]
    async fn captions_follow_the_language_the_transcript_will_have() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempfile::tempdir().unwrap();
        let state = tmp.path().join("state");
        fs::create_dir(&state).unwrap();
        let s = service(&state);
        let whisper = tmp.path().join("whisper");
        fs::create_dir(&whisper).unwrap();
        let cli = whisper.join("whisper-cli");
        let script = "#!/bin/sh\necho asked >> \"${0%/*}/log\"\ncat \"${0%/*}/heard\" >&2\n";
        fs::write(&cli, script).unwrap();
        fs::set_permissions(&cli, fs::Permissions::from_mode(0o755)).unwrap();
        let answer = |language: &str| {
            let line = format!("auto-detected language: {language} (p = 0.9)\n");
            fs::write(whisper.join("heard"), line).unwrap();
        };
        let asked = || fs::read_to_string(whisper.join("log")).map_or(0, |log| log.lines().count());
        let track = tmp.path().join("microphone.caf");
        let spoken = |seconds: usize| {
            let mut bytes = caf_header();
            bytes.extend((0..seconds * 16_000).flat_map(|_| 900i16.to_le_bytes()));
            fs::write(&track, bytes).unwrap();
            vec![RecordingPcm::open(std::slice::from_ref(&track)).unwrap()]
        };
        let mut listener = Listener::default();
        answer("ko");
        // Too short to tell: Arca's language.
        assert_eq!(listener.hear(&s, &spoken(4)).await, "en");
        assert_eq!(asked(), 0);
        assert_eq!(listener.hear(&s, &spoken(10)).await, "ko");
        assert_eq!(listener.hear(&s, &spoken(15)).await, "ko");
        assert_eq!(asked(), 1);
        // More speech can correct a first impression, and no answer keeps it.
        answer("en");
        assert_eq!(listener.hear(&s, &spoken(20)).await, "en");
        fs::write(whisper.join("heard"), "").unwrap();
        assert_eq!(listener.hear(&s, &spoken(40)).await, "en");
        assert_eq!(asked(), 3);
        let saved = Preferences {
            transcription_language: Some("ja".into()),
            ..Default::default()
        };
        write(&s.dir.join("preferences.json"), &saved).unwrap();
        assert_eq!(listener.hear(&s, &spoken(80)).await, "ja");
        assert_eq!(asked(), 3);
    }

    #[tokio::test]
    async fn unfinished_chunks_stay_provisional_until_they_complete() {
        let tmp = tempfile::tempdir().unwrap();
        let s = service(tmp.path());
        s.live.set_decode(heard());
        let dir = session(&s);
        let mut progress = [0u64; 2];
        let mut failures = 0u32;
        write_caf(&dir.join("microphone.caf"), 4 * 16000);
        let (lines, provisional) = follow_channel(
            &s,
            vec![dir.join("microphone.caf")],
            &mut progress,
            &mut failures,
            false,
        )
        .await;
        assert!(lines.is_empty());
        assert_eq!(provisional.len(), 1);
        assert_eq!(provisional[0].text, "heard 64000");
        assert_eq!((provisional[0].start_ms, provisional[0].end_ms), (0, 4000));
        assert_eq!((progress[0], failures), (0, 0));

        // Crossing the chunk boundary promotes the window to a final line and
        // starts a new provisional window after it.
        write_caf(&dir.join("microphone.caf"), 15 * 16000);
        let (lines, provisional) = follow_channel(
            &s,
            vec![dir.join("microphone.caf")],
            &mut progress,
            &mut failures,
            false,
        )
        .await;
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].text, "heard 192000");
        assert_eq!((lines[0].start_ms, lines[0].end_ms), (0, 12000));
        assert_eq!(provisional.len(), 1);
        assert_eq!(
            (provisional[0].start_ms, provisional[0].text.as_str()),
            (12000, "heard 48000")
        );
        assert_eq!(progress[0], CHUNK);

        // Re-decoding with no new audio replaces the provisional window; the
        // final line is never duplicated.
        let (lines, provisional) = follow_channel(
            &s,
            vec![dir.join("microphone.caf")],
            &mut progress,
            &mut failures,
            false,
        )
        .await;
        assert!(lines.is_empty());
        assert_eq!(provisional.len(), 1);
        assert_eq!(provisional[0].text, "heard 48000");
    }

    #[tokio::test]
    async fn pausing_flushes_the_partial_chunk_and_marks_nothing_provisional() {
        let tmp = tempfile::tempdir().unwrap();
        let s = service(tmp.path());
        s.live.set_decode(heard());
        let dir = session(&s);
        let mut progress = [0u64; 2];
        let mut failures = 0u32;
        write_caf(&dir.join("microphone.caf"), 5 * 16000);
        let (lines, provisional) = follow_channel(
            &s,
            vec![dir.join("microphone.caf")],
            &mut progress,
            &mut failures,
            true,
        )
        .await;
        assert_eq!(lines.len(), 1);
        assert_eq!((lines[0].start_ms, lines[0].end_ms), (0, 5000));
        assert!(provisional.is_empty());
        assert_eq!(progress[0], 5 * 16000);

        // A too-short partial stays undecoded but never re-decodes on resume.
        write_caf(&dir.join("microphone.caf"), 5 * 16000 + 400);
        let (lines, provisional) = follow_channel(
            &s,
            vec![dir.join("microphone.caf")],
            &mut progress,
            &mut failures,
            true,
        )
        .await;
        assert!(lines.is_empty() && provisional.is_empty());
        assert_eq!(progress[0], 5 * 16000 + 400);
        write_caf(&dir.join("microphone.caf"), 9 * 16000);
        let (lines, provisional) = follow_channel(
            &s,
            vec![dir.join("microphone.caf")],
            &mut progress,
            &mut failures,
            false,
        )
        .await;
        assert!(lines.is_empty());
        assert_eq!(provisional.len(), 1);
        assert_eq!(
            (provisional[0].start_ms, provisional[0].text.as_str()),
            (5025, "heard 63600")
        );
    }

    #[tokio::test]
    async fn speaker_playback_does_not_generate_a_second_live_caption_or_change_the_caf() {
        let tmp = tempfile::tempdir().unwrap();
        let s = service(tmp.path());
        s.live.set_decode(Arc::new(|pcm| {
            Ok(if pcm.iter().any(|s| s.unsigned_abs() > 5) {
                "hello".into()
            } else {
                String::new()
            })
        }));
        let dir = session(&s);
        let mut state = 7u32;
        let samples = (0..48_000)
            .map(|_| {
                state = state.wrapping_mul(1664525).wrapping_add(1013904223);
                (state >> 16) as i16 / 3
            })
            .collect::<Vec<_>>();
        let mic = dir.join("microphone.caf");
        let system = dir.join("systemAudio.caf");
        let mut raw = caf_header();
        raw.extend(samples.iter().flat_map(|s| s.to_le_bytes()));
        fs::write(&system, &raw).unwrap();
        let mut leaked = caf_header();
        leaked.extend(
            std::iter::repeat_n(0i16, 817)
                .chain(samples[..48_000 - 817].iter().map(|s| s / 5))
                .flat_map(i16::to_le_bytes),
        );
        fs::write(&mic, &leaked).unwrap();
        let mut progress = [0, 0];
        let (lines, _) = follow_channel(&s, vec![mic.clone()], &mut progress, &mut 0, true).await;
        assert!(
            lines.is_empty(),
            "speaker playback was captioned as microphone speech"
        );
        let (lines, _) =
            follow_channel(&s, vec![system.clone()], &mut progress, &mut 0, true).await;
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].channel, "system");
        assert_eq!(progress, [48_000, 48_000]);
        assert_eq!(fs::read(mic).unwrap(), leaked);
        assert_eq!(fs::read(system).unwrap(), raw);
    }

    #[tokio::test]
    async fn both_channels_are_followed_without_crossing() {
        let tmp = tempfile::tempdir().unwrap();
        let s = service(tmp.path());
        s.live.set_decode(heard());
        let dir = session(&s);
        write_caf(&dir.join("microphone.caf"), 15 * 16000);
        write_caf(&dir.join("systemAudio.caf"), 2500 * 16);
        let mut progress = [0u64; 2];
        let mut failures = 0u32;
        let (lines, provisional) = follow_channel(
            &s,
            vec![dir.join("microphone.caf")],
            &mut progress,
            &mut failures,
            false,
        )
        .await;
        assert_eq!(lines.len(), 1);
        assert_eq!(lines[0].channel, "mic");
        let (sys_lines, sys_provisional) = follow_channel(
            &s,
            vec![dir.join("systemAudio.caf")],
            &mut progress,
            &mut failures,
            false,
        )
        .await;
        assert!(sys_lines.is_empty());
        assert_eq!(sys_provisional.len(), 1);
        assert_eq!(sys_provisional[0].channel, "system");
        assert_eq!(sys_provisional[0].text, "heard 40000");
        // The microphone progress never moved during the system round.
        assert_eq!(progress, [CHUNK, 0]);
        let id = Uuid::new_v4();
        s.live.begin(id);
        s.live.publish(
            id,
            lines,
            [provisional, sys_provisional].concat(),
            true,
            false,
        );
        let snapshot = s.live.snapshot(id).unwrap();
        assert_eq!(snapshot["active"], true);
        assert_eq!(snapshot["lines"].as_array().unwrap().len(), 1);
        assert_eq!(snapshot["provisional"].as_array().unwrap().len(), 2);
        s.live.clear(id);
        assert_eq!(s.live.snapshot(id), None);
    }

    #[tokio::test]
    async fn a_recognizer_failure_steps_back_and_silence_makes_no_line() {
        let tmp = tempfile::tempdir().unwrap();
        let s = service(tmp.path());
        let calls = Arc::new(AtomicUsize::new(0));
        let counter = calls.clone();
        s.live.set_decode(Arc::new(move |_: &[i16]| {
            counter.fetch_add(1, Ordering::SeqCst);
            Err(Failure("local speech engine failed"))
        }));
        let dir = session(&s);
        write_caf(&dir.join("microphone.caf"), 4 * 16000);
        let mut progress = [0u64; 2];
        let mut failures = 0u32;
        for _ in 0..3 {
            let _ = follow_channel(
                &s,
                vec![dir.join("microphone.caf")],
                &mut progress,
                &mut failures,
                false,
            )
            .await;
        }
        assert_eq!(calls.load(Ordering::SeqCst), 3);
        assert_eq!(failures, MAX_FAILURES);
        // The round gate stops further decode attempts; capture itself is untouched.
        assert!(failures >= MAX_FAILURES);

        // A fresh service carries a fresh decode hook (the slot is single-set).
        let tmp = tempfile::tempdir().unwrap();
        let s = service(tmp.path());
        let quiet = Arc::new(AtomicUsize::new(0));
        let counter = quiet.clone();
        s.live.set_decode(Arc::new(move |_: &[i16]| {
            counter.fetch_add(1, Ordering::SeqCst);
            Ok("  ".to_owned())
        }));
        let dir = session(&s);
        write_caf(&dir.join("microphone.caf"), 15 * 16000);
        let mut progress = [0u64; 2];
        let mut failures = 0u32;
        let (lines, provisional) = follow_channel(
            &s,
            vec![dir.join("microphone.caf")],
            &mut progress,
            &mut failures,
            false,
        )
        .await;
        assert!(lines.is_empty() && provisional.is_empty());
        assert_eq!((progress[0], failures), (CHUNK, 0));
        // One decode for the completed chunk, one for the provisional tail.
        assert_eq!(quiet.load(Ordering::SeqCst), 2);
    }

    #[test]
    fn status_lines_are_sorted_capped_and_never_shared_between_projections() {
        let tmp = tempfile::tempdir().unwrap();
        let s = service(tmp.path());
        let line = |at: u64, text: &str| Line {
            channel: "mic",
            start_ms: at,
            end_ms: at + 1000,
            text: text.to_owned(),
        };
        let lines: Vec<Line> = (0..STATUS_LINES + 5)
            .map(|i| line((STATUS_LINES + 5 - i) as u64 * 12000, "late first"))
            .collect();
        let old = Uuid::new_v4();
        let new = Uuid::new_v4();
        s.live.begin(old);
        s.live
            .publish(old, lines, vec![line(0, "now")], true, false);
        let snapshot = s.live.snapshot(old).unwrap();
        let lines = snapshot["lines"].as_array().unwrap();
        assert_eq!(lines.len(), STATUS_LINES);
        assert_eq!(lines[0]["startMs"], 6 * 12000);
        assert_eq!(snapshot["provisional"][0]["endMs"], 1000);
        s.live.pause(old);
        let paused = s.live.snapshot(old).unwrap();
        assert_eq!(paused["active"], false);
        assert_eq!(paused["provisional"], json!([]));
        s.live.begin(new);
        s.live
            .publish(new, vec![line(0, "new recording")], vec![], true, false);
        s.live
            .publish(old, vec![line(999, "stale")], vec![], true, false);
        s.live.clear(old);
        assert_eq!(s.live.snapshot(old), None);
        assert_eq!(
            s.live.snapshot(new).unwrap()["lines"][0]["text"],
            "new recording"
        );
        assert_eq!(
            s.live.snapshot(new).unwrap()["lines"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
    }

    #[tokio::test]
    async fn without_a_speech_model_the_status_says_live_text_is_unavailable() {
        use arca_audio::fake::{FixtureSource, ManualClock};
        use arca_audio::{PcmPacket, Recording, SourceEvent};
        let tmp = tempfile::tempdir().unwrap();
        let s = service(tmp.path());
        s.set_capture_recorder(Arc::new(|_system: bool| {
            let speech = FixtureSource::new([vec![SourceEvent::Pcm(PcmPacket {
                sample_rate: 16000,
                channels: 1,
                samples: vec![0.1; 1600],
            })]]);
            Recording::new(Box::new(speech), None, Box::new(ManualClock::default()))
        }));
        let command = |action: &str| {
            capture::command(
                axum::extract::State(s.clone()),
                axum::extract::Path(action.to_owned()),
                axum::Json(Choice::default()),
            )
        };
        let axum::Json(started) = command("start").await.unwrap();
        let id: Uuid = serde_json::from_value(started["sessionId"].clone()).unwrap();
        assert!(!inference::local_ready(&s));
        let mut progress = [0u64; 2];
        let mut failures = 0u32;
        // A round that meets the frame loop on the capture slot is discarded.
        loop {
            match round(
                &s,
                id,
                &mut progress,
                &mut failures,
                &mut Listener::default(),
            )
            .await
            {
                Round::Published => break,
                Round::Discarded => tokio::time::sleep(Duration::from_millis(10)).await,
                Round::Ended => panic!("the recording is still running"),
            }
        }
        let axum::Json(status) = command("status").await.unwrap();
        assert_eq!(
            status["live"],
            json!({"active": false, "unavailable": true, "lines": [], "provisional": []})
        );
        let _ = command("stop").await.unwrap();
    }

    #[tokio::test]
    async fn a_long_missing_channel_is_not_reported_as_lost_captions() {
        let tmp = tempfile::tempdir().unwrap();
        let s = service(tmp.path());
        s.live.set_decode(heard());
        let dir = session(&s);
        write_caf(&dir.join("systemAudio.caf"), 16_000);
        write_caf(&dir.join("microphone.caf"), 16_000);
        fs::create_dir(dir.join("part-1")).unwrap();
        write_caf(&dir.join("part-1/microphone.caf"), 120 * 16_000);
        fs::create_dir(dir.join("part-2")).unwrap();
        let mut data = caf_header();
        data.extend(std::iter::repeat_n(152_i16.to_le_bytes(), 3 * 16_000).flatten());
        fs::write(dir.join("part-2/systemAudio.caf"), data).unwrap();
        let (_, files) = tracks(&dir).pop().unwrap();
        let mut progress = [0, 16_000];
        let mut draft = vec![];
        let clipped = follow(
            &s,
            "system",
            files,
            &mut progress,
            &mut 0,
            false,
            &mut vec![],
            &mut draft,
        )
        .await;
        assert!(!clipped, "only padding was skipped");
        assert_eq!(draft.len(), 1);
        assert_eq!((draft[0].start_ms, draft[0].end_ms), (121_000, 124_000));
    }

    #[tokio::test]
    async fn a_resumed_channel_uses_elapsed_time_even_when_it_missed_a_part() {
        let tmp = tempfile::tempdir().unwrap();
        let s = service(tmp.path());
        s.live.set_decode(heard());
        let dir = session(&s);
        write_caf(&dir.join("microphone.caf"), 3 * 16_000);
        write_caf(&dir.join("systemAudio.caf"), 2 * 16_000);
        fs::create_dir(dir.join("part-1")).unwrap();
        write_caf(&dir.join("part-1/microphone.caf"), 2 * 16_000);
        fs::create_dir(dir.join("part-2")).unwrap();
        write_caf(&dir.join("part-2/microphone.caf"), 6 * 16_000);
        let mut data = caf_header();
        data.extend(std::iter::repeat_n(941_i16.to_le_bytes(), 3 * 16_000).flatten());
        let resumed = dir.join("part-2/systemAudio.caf");
        fs::write(&resumed, data).unwrap();

        // The 3s tail still being written on the microphone is not a gap
        // in the active system track. Only closed parts receive padding.
        let mut progress = [0, 2 * 16_000];
        let (_, draft) = follow_channel(
            &s,
            vec![dir.join("systemAudio.caf"), resumed],
            &mut progress,
            &mut 0,
            false,
        )
        .await;
        assert_eq!(draft.len(), 1);
        assert_eq!((draft[0].start_ms, draft[0].end_ms), (5000, 8000));
        assert_eq!(draft[0].text, "heard 96000");
    }

    #[test]
    fn track_scanning_skips_header_only_fallback_leftovers() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path().to_path_buf();
        write_caf(&dir.join("microphone.caf"), 1600);
        // The failed dual-source start leaves a header-only track: no PCM, and
        // it must not disable the channel the fallback records into.
        fs::write(dir.join("systemAudio.caf"), caf_header()).unwrap();
        let found = tracks(&dir);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].0, "mic");
        std::fs::create_dir(dir.join("part-1")).unwrap();
        write_caf(&dir.join("part-1/microphone.caf"), 3200);
        let found = tracks(&dir);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].1.len(), 2);
    }
}

#[cfg(test)]
mod timing_tests {
    use super::*;

    #[test]
    fn final_live_captions_keep_phrase_offsets_and_older_decoders_work() {
        let reply = json!({"text":"first reply","segments":[
            {"startMs":0, "endMs":900, "text":"first"},
            {"startMs":1000, "endMs":1900, "text":"reply"}]});
        let samples = vec![300_i16; 32_000];
        let lines = phrases(&reply, "system", CHUNK, &samples);
        assert_eq!(lines.len(), 2);
        assert_eq!(
            (lines[1].channel, lines[1].start_ms, lines[1].end_ms),
            ("system", 13000, 13900)
        );
        let legacy = phrases(&json!({"text":"one reply"}), "mic", CHUNK, &samples);
        assert_eq!(legacy.len(), 1);
        assert_eq!(legacy[0].text, "one reply");
        let broken = json!({"text":"keep the whole line","segments":[{"startMs":400,"endMs":3000,"text":"lost"}]});
        assert_eq!(
            phrases(&broken, "mic", 0, &samples)[0].text,
            "keep the whole line"
        );
    }

    #[test]
    fn labels_are_local_to_the_active_capture_and_never_appear_on_pending_speech() {
        let shared = Shared::default();
        let id = Uuid::new_v4();
        let line = |i| Line {
            channel: "mic",
            start_ms: i,
            end_ms: i + 1000,
            text: "line".to_owned(),
        };
        shared.begin(id);
        shared.publish(id, vec![line(0), line(1000)], vec![line(2000)], true, false);
        shared.edit(|state| {
            state.voices.update(
                "mic",
                &[[0, 1000], [1000, 2000]],
                &[Some("x".into()), Some("x".into())],
            )
        });
        let data = shared.snapshot(id).unwrap();
        assert_eq!(data["lines"][0]["speakerNumber"], 1);
        assert!(data["provisional"][0].get("speakerNumber").is_none());
        let other = Uuid::new_v4();
        shared.begin(other);
        shared.publish(other, vec![line(0)], vec![], true, false);
        assert!(
            shared.snapshot(other).unwrap()["lines"][0]
                .get("speakerNumber")
                .is_none()
        );
    }
}

#[cfg(test)]
mod boundary_tests {
    use super::*;

    #[test]
    fn a_pause_that_spans_the_last_third_can_separate_two_replies() {
        let mut window = vec![700_i16; CHUNK as usize];
        for (start, end) in [(7600, 8560), (2400, 11060)] {
            window.fill(700);
            window[start * 16..end * 16].fill(0);
            let cut = utterance_end(&window);
            assert!(cut >= 8000 * 16);
            assert!((start * 16 + 800..=end * 16 - 800).contains(&cut));
        }
    }

    #[test]
    fn live_utterances_can_end_at_a_real_pause_before_a_word_is_cut_in_half() {
        let mut window = vec![700_i16; CHUNK as usize];
        let previous = window.clone();
        window[16_000 * 9..16_000 * 9 + 4800].fill(0);
        let at = utterance_end(&window);
        assert!((16_000 * 9 + 1200..=16_000 * 9 + 3600).contains(&at));
        assert_eq!(utterance_end(&previous), previous.len());
        window.fill(0);
        assert_eq!(utterance_end(&window), window.len());
        window[16_000 * 11..].fill(700);
        assert_eq!(utterance_end(&window), window.len());
    }
}

#[cfg(test)]
mod noise_tests {
    use super::*;
    #[test]
    fn bad_offsets_must_not_silently_delete_fast_words() {
        let pcm = vec![210; 48_000];
        for (start, end) in [(0, 50), (2950, 3000)] {
            let reply = json!({"text":"수요일까지 공유하겠습니다.","segments":[
                {"startMs":start,"endMs":end,"text":"수요일까지 공유하겠습니다."}
            ]});
            let lines = phrases(&reply, "mic", 0, &pcm);
            assert_eq!(lines.len(), 1);
            assert_eq!(lines[0].text, "수요일까지 공유하겠습니다.");
        }
        let reply = json!({"text":"the revised plan. yes","segments":[
            {"startMs":0,"endMs":100,"text":"the revised plan."},
            {"startMs":2500,"endMs":3000,"text":"yes"}
        ]});
        let lines = phrases(&reply, "mic", 0, &pcm);
        assert_eq!(
            lines
                .iter()
                .map(|r| r.text.as_str())
                .collect::<Vec<_>>()
                .join(" "),
            reply["text"]
        );
    }

    #[test]
    fn dense_dialogue_fits_the_live_helper_limit_and_keeps_recent_turns() {
        let shared = Shared::default();
        let id = Uuid::new_v4();
        shared.begin(id);
        let lines = (0..128)
            .map(|i| Line {
                channel: "mic",
                start_ms: i * 700,
                end_ms: i * 700 + 680,
                text: "네".to_owned(),
            })
            .collect();
        shared.publish(id, lines, vec![], true, false);
        let snap = shared.snapshot(id).unwrap();
        let visible = snap["lines"].as_array().unwrap();
        assert_eq!(visible.len(), 40);
        assert_eq!(visible[0]["startMs"], 88 * 700);
        assert_eq!(visible.last().unwrap()["startMs"], 127 * 700);
    }

    #[test]
    fn the_last_fraction_of_a_word_cannot_be_an_entire_new_sentence() {
        let mut pcm = vec![0_i16; 14400];
        pcm[..1800].fill(200);
        let bad = json!({"text":"Well, I'll see you next time.","segments":[
            {"startMs":0,"endMs":900,"text":"Well, I'll see you next time."}
        ]});
        assert!(phrases(&bad, "mic", 0, &pcm).is_empty());
        let yes = json!({"text":"네.","segments":[{"startMs":0,"endMs":900,"text":"네."}]});
        assert_eq!(phrases(&yes, "mic", 0, &pcm)[0].text, "네.");
        let empty = json!({"text":"-","segments":[{"startMs":0,"endMs":600,"text":"-"}]});
        assert!(phrases(&empty, "system", 0, &pcm).is_empty());
    }
}
