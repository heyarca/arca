//! Speech recognized while a recording runs. Kept strictly apart from the
//! saved transcript: every line here is display state, so the final
//! transcription pass can never duplicate it.
//!
//! The background job never holds the capture lock: it reads the phase, drops
//! the lock, then reads PCM and decodes outside it. A round publishes only
//! when the capture slot still shows the same recording, so a stop, a new
//! recording or a different capture discards the lines instead of marking
//! stale text live.

use super::*;
use arca_audio::{OwnerSessions, transcribe::RecordingPcm};
use std::sync::Mutex;

const SAMPLES_PER_MS: u64 = 16; // Capture PCM is 16 kHz mono.
/// One final live line. Fixed chunks mean repeated decodes never overlap text.
const CHUNK: u64 = 12 * 1000 * SAMPLES_PER_MS;
/// New audio before an unfinished chunk is decoded again as provisional text.
const MIN_NEW: u64 = 2500 * SAMPLES_PER_MS;
/// A paused partial chunk shorter than this stays undecoded.
const FLUSH_MIN: u64 = 600 * SAMPLES_PER_MS;
/// Round cadence; also how often the provisional window is re-decoded.
const ROUND: Duration = Duration::from_millis(4000);
/// Consecutive failed windows before the recognizer steps back. Capture
/// itself is never pinned on recognition; this only pauses live text.
const MAX_FAILURES: u32 = 3;
/// After a long unseen stretch, follow only this much of the newest audio.
const MAX_CATCHUP_CHUNKS: u64 = 4;
/// Lines the status payload carries; older text stays out of every poll.
const STATUS_LINES: usize = 40;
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

#[derive(Default)]
struct State {
    id: Option<Uuid>,
    lines: Vec<Line>,
    provisional: Vec<Line>,
    active: bool,
    /// No recognizer can run (no local speech model, or it stepped back
    /// after failures): live text is off, so the panel stops promising it.
    unavailable: bool,
    /// What the recognizer is told to hear.
    language: Option<&'static str>,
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
        Some(json!({
            "active": state.active,
            "unavailable": state.unavailable,
            "lines": state.lines,
            "provisional": state.provisional,
        }))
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

    pub(super) fn pause(&self, id: Uuid) {
        self.edit(|state| {
            if state.id == Some(id) {
                state.provisional.clear();
                state.active = false;
            }
        });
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
            state.lines.extend(lines);
            state.lines.sort_by_key(|line| (line.start_ms, line.end_ms));
            let cut = state.lines.len().saturating_sub(STATUS_LINES);
            state.lines.drain(..cut);
            state.provisional = if active { provisional } else { Vec::new() };
            state.active = active;
            state.unavailable = unavailable;
        });
    }

    async fn engine_decode(&self, s: &MeetingsApp, pcm: &[u8]) -> Result<String> {
        let language = self.state.lock().ok().and_then(|state| state.language);
        let mut slot = self.worker.lock().await;
        let mut worker = inference::TalkDecoder::acquire(s, slot.take(), language).await?;
        let value = match worker.transcribe(pcm).await {
            Ok(value) => value,
            Err(_) => {
                // The idle expiry can win the race between try_wait and write.
                drop(worker);
                worker = inference::TalkDecoder::acquire(s, None, language).await?;
                worker.transcribe(pcm).await?
            }
        };
        *slot = Some(worker);
        Ok(value["text"].as_str().unwrap_or_default().trim().to_owned())
    }

    #[cfg(test)]
    pub(super) fn set_decode(&self, decode: Decode) {
        let _ = self.model.set(decode);
    }
}

pub(super) fn spawn(s: MeetingsApp, id: Uuid) {
    tokio::spawn(async move {
        let mut progress = [0u64; 2];
        let mut failures = 0u32;
        let mut listener = Listener::default();
        loop {
            tokio::time::sleep(ROUND).await;
            if matches!(
                round(&s, id, &mut progress, &mut failures, &mut listener).await,
                Round::Ended
            ) {
                s.live.clear(id);
                return;
            }
        }
    });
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
    let unavailable = !inference::local_ready(s) || *failures >= MAX_FAILURES;
    if !unavailable && let Some(session) = session_dir(s, id) {
        let tracks = tracks(&session);
        let pcm: Vec<_> = tracks
            .iter()
            .filter_map(|(_, files)| RecordingPcm::open(files).ok())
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
            follow(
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
    s.live.publish(id, lines, provisional, active, unavailable);
    Round::Published
}

/// Follows one channel of the recording: fixed chunks become final lines, the
/// unfinished chunk is re-decoded as provisional text, or flushed to a final
/// line on pause so pause never leaves text marked live.
#[allow(clippy::too_many_arguments)]
async fn follow(
    s: &MeetingsApp,
    channel: &'static str,
    files: Vec<std::path::PathBuf>,
    progress: &mut [u64; 2],
    failures: &mut u32,
    paused: bool,
    lines: &mut Vec<Line>,
    provisional: &mut Vec<Line>,
) {
    // A torn trailing write is transient: skip this round and read it whole later.
    let Ok(pcm) = RecordingPcm::open(&files) else {
        return;
    };
    let total = pcm.total_samples();
    let mut at = progress[index_of(channel)].min(total);
    if total.saturating_sub(at) > MAX_CATCHUP_CHUNKS * CHUNK {
        at = total - MAX_CATCHUP_CHUNKS * CHUNK;
    }
    while at + CHUNK <= total {
        let Ok(samples) = pcm.read(at, CHUNK) else {
            break;
        };
        match decode_window(s, &samples).await {
            Ok(text) if !text.trim().is_empty() => {
                lines.push(Line {
                    channel,
                    start_ms: at / SAMPLES_PER_MS,
                    end_ms: (at + CHUNK) / SAMPLES_PER_MS,
                    text,
                });
                *failures = 0;
            }
            Ok(_) => *failures = 0,
            Err(_) => {
                *failures += 1;
                break;
            }
        }
        at += CHUNK;
    }
    let tail = total.saturating_sub(at);
    if *failures < MAX_FAILURES
        && tail > 0
        && (tail >= MIN_NEW && !paused || tail >= FLUSH_MIN && paused)
        && let Ok(samples) = pcm.read(at, tail)
    {
        match decode_window(s, &samples).await {
            Ok(text) if !text.trim().is_empty() => {
                let line = Line {
                    channel,
                    start_ms: at / SAMPLES_PER_MS,
                    end_ms: total / SAMPLES_PER_MS,
                    text,
                };
                if paused {
                    // The partial chunk is spoken text now; nothing stays provisional.
                    lines.push(line);
                    at = total;
                } else {
                    provisional.push(line);
                }
                *failures = 0;
            }
            Ok(_) if paused => {
                at = total;
                *failures = 0;
            }
            Ok(_) => *failures = 0,
            Err(_) => *failures += 1,
        }
    } else if paused {
        // A too-short tail keeps nothing live and never re-decodes on resume.
        at = total;
    }
    progress[index_of(channel)] = at;
}

fn index_of(channel: &str) -> usize {
    usize::from(channel == "system")
}

async fn decode_window(s: &MeetingsApp, samples: &[i16]) -> Result<String> {
    if let Some(model) = s.live.model.get() {
        return model(samples);
    }
    let bytes = samples
        .iter()
        .copied()
        .flat_map(|sample| sample.to_le_bytes())
        .collect::<Vec<u8>>();
    s.live.engine_decode(s, &bytes).await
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

/// The channel files written so far, root part first, as capture lays them out.
fn tracks(session: &std::path::Path) -> Vec<(&'static str, Vec<std::path::PathBuf>)> {
    let mut parts = vec![(0usize, session.to_path_buf())];
    if let Ok(entries) = fs::read_dir(session) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            let index = name
                .to_str()
                .and_then(|name| name.strip_prefix("part-"))
                .and_then(|index| index.parse::<usize>().ok())
                .filter(|index| {
                    *index > 0 && name == std::ffi::OsString::from(format!("part-{index}"))
                });
            if let Some(index) = index {
                parts.push((index, entry.path()));
            }
        }
    }
    parts.sort_by_key(|(index, _)| *index);
    let mut mic = Vec::new();
    let mut system = Vec::new();
    for (_, part) in parts {
        for (files, name) in [
            (&mut mic, "microphone.caf"),
            (&mut system, "systemAudio.caf"),
        ] {
            let track = part.join(name);
            // A 68-byte header-only track is what a failed dual-source start
            // leaves behind (the microphone-only fallback); it has no PCM and
            // would reject the whole channel read.
            if track.is_file() && std::fs::metadata(&track).is_ok_and(|meta| meta.len() > 68) {
                files.push(track);
            }
        }
    }
    [("mic", mic), ("system", system)]
        .into_iter()
        .filter(|(_, files)| !files.is_empty())
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    fn service(path: &FsPath) -> MeetingsApp {
        super::super::tests::service_with(path, share::Share::new(Arc::new(share::Offline)))
    }

    /// The CAF layout capture writes: a 68-byte header, then PCM16 frames.
    fn caf_header() -> Vec<u8> {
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
        follow(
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
        (lines, provisional)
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
