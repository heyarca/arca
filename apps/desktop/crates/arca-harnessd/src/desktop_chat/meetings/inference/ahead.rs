//! Speculative local transcription. Only finished windows use the saved pass's
//! audio preparation and decoder. A recording can be saved without this cache.
use super::*;
use arca_audio::PartFile;
use std::collections::HashMap;

// Echo reduction can read past the end of the microphone window.
const ECHO_LOOKAHEAD_FRAMES: u64 = arca_audio::SAMPLE_RATE as u64 * 64 / 1_000;

#[derive(Default)]
pub(in super::super) struct Capture {
    pub(in super::super) labels: Vec<live::Label>,
    pub(in super::super) transcript: Cache,
}

#[derive(Default)]
pub(in super::super) struct Cache {
    requested: Option<&'static str>,
    tracks: HashMap<PathBuf, Prefix>,
}

struct Prefix {
    offset: u64,
    windows: Vec<Window>,
    next: u64,
}

struct Window {
    start: u64,
    count: u64,
    without_reference: bool,
    rows: Vec<Segment>,
}

impl Cache {
    pub(super) fn take(
        &mut self,
        path: &FsPath,
        offset: u64,
        local: Option<&Local>,
        requested: Option<&'static str>,
        has_reference: bool,
    ) -> impl Iterator<Item = (u64, u64, Vec<Segment>)> + use<> {
        self.tracks
            .remove(path)
            .filter(|prefix| {
                self.requested == requested
                    && prefix.offset == offset
                    && !matches!(local, Some(Local::Whisper(_)))
            })
            .into_iter()
            .flat_map(|prefix| prefix.windows)
            .take_while(move |window| !has_reference || !window.without_reference)
            .map(|window| (window.start, window.count, window.rows))
    }
}

pub(in super::super) struct Job {
    cache: Arc<std::sync::Mutex<Cache>>,
    task: tokio::task::AbortHandle,
}

impl Drop for Job {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Job {
    pub(in super::super) fn start(s: MeetingsApp, dir: PathBuf) -> Self {
        let cache = Arc::new(std::sync::Mutex::new(Cache::default()));
        let task = tokio::spawn(run(s, dir, cache.clone())).abort_handle();
        Self { cache, task }
    }

    pub(in super::super) fn finish(self) -> Cache {
        self.task.abort();
        std::mem::take(&mut *self.cache.lock().unwrap_or_else(|e| e.into_inner()))
    }
}

async fn run(s: MeetingsApp, dir: PathBuf, cache: Arc<std::sync::Mutex<Cache>>) {
    let mut ticks = tokio::time::interval(Duration::from_secs(10));
    ticks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        ticks.tick().await;
        if let Err(e) = round(&s, &dir, &cache).await {
            // If a decoder started failing, the saved pass chooses the usual fallback.
            if let Ok(mut cache) = cache.lock() {
                *cache = Cache::default();
            }
            eprintln!(
                "Arca meetings: recording will finish transcription after stop ({})",
                e.0
            );
            break;
        }
    }
}

async fn round(s: &MeetingsApp, dir: &FsPath, cache: &std::sync::Mutex<Cache>) -> Result<()> {
    let Ok(snapshot) = RecordingArtifacts::open_growing(dir) else {
        return Ok(());
    };
    let requested = nano::requested_language(s);
    let Some(nano) = nano::Nano::installed(s, requested).await else {
        return Ok(());
    };
    let mut timeline = snapshot.timeline().peekable();
    while let Some((offset, part)) = timeline.next() {
        let closed = timeline.peek().is_some();
        let reference = part
            .iter()
            .find(|file| file.channel == Channel::SystemAudio);
        for file in part {
            let cursor = {
                let mut cache = cache
                    .lock()
                    .map_err(|_| Failure("transcription cache unavailable"))?;
                if cache.requested != requested {
                    *cache = Cache {
                        requested,
                        ..Cache::default()
                    };
                }
                if file.channel == Channel::Microphone
                    && reference.is_some()
                    && cache.tracks.get(&file.path).is_some_and(|prefix| {
                        prefix.windows.iter().any(|window| window.without_reference)
                    })
                {
                    cache.tracks.remove(&file.path);
                }
                cache.tracks.get(&file.path).map_or(0, |prefix| prefix.next)
            };
            let Some((count, more)) = window(reference, file, cursor, closed) else {
                continue;
            };
            // Recheck before each window and cancel the recognizer on power or
            // thermal changes. Stop also aborts this task without waiting.
            if !resources::permitted(s, "power").await
                || resources::check_space(dir, count * 2).is_err()
            {
                return Ok(());
            }
            let pcm = RecordingPcm::open(std::slice::from_ref(&file.path))
                .map_err(|_| Failure("capture part not ready"))?;
            let track = Track {
                channel: Some(channel_name(file.channel)),
                offset,
                audio: Audio::Captured(pcm),
                path: None,
                has_reference: false,
            };
            let work = language::workspace(s)?;
            let wav = work.path().join("part.wav");
            let chunk = Chunk {
                audio: &wav,
                channel: track.channel,
                offset: ((offset + cursor) / 16) as i64,
            };
            let without_reference = file.channel == Channel::Microphone && reference.is_none();
            let decode = async {
                let (audio, len) =
                    chunk_audio(&track, cursor, count, more, !without_reference).await?;
                let levels = language::levels(&audio.samples);
                let rows = if language::audible(&levels, 0, i64::MAX) {
                    let prepared = PreparedChunk::new(&chunk, audio).await?;
                    let words = nano.recognize(chunk.audio).await?;
                    let rows = scribe_segments(words, chunk.channel, chunk.offset);
                    prepared.finish(&chunk, &levels, rows, true)
                } else {
                    Vec::new()
                };
                Ok::<_, Failure>((len, rows))
            };
            let (count, rows) = tokio::select! {
                result = decode => result?,
                () = async {
                    loop {
                        tokio::time::sleep(Duration::from_secs(2)).await;
                        if !resources::permitted(s, "power").await {
                            break;
                        }
                    }
                } => return Ok(()),
            };
            let mut cache = cache
                .lock()
                .map_err(|_| Failure("transcription cache unavailable"))?;
            let prefix = cache
                .tracks
                .entry(file.path.clone())
                .or_insert_with(|| Prefix {
                    offset,
                    windows: Vec::new(),
                    next: 0,
                });
            prefix.windows.push(Window {
                start: cursor,
                count,
                without_reference,
                rows,
            });
            prefix.next += count;
            // Reopen growing files before the next window. Only one background
            // window at a time, even when the model arrived late.
            return Ok(());
        }
    }
    Ok(())
}

fn window(
    reference: Option<&PartFile>,
    file: &PartFile,
    start: u64,
    closed: bool,
) -> Option<(u64, bool)> {
    let remaining = file.frames.checked_sub(start)?;
    let size = CHUNK_SAMPLES as u64;
    if remaining == 0 {
        return None;
    }
    let count = remaining.min(size);
    if !closed {
        // At exactly five minutes, stopping there uses no pause search. Wait
        // for a sample beyond the candidate so the saved pass uses it too.
        if remaining <= size {
            return None;
        }
        if file.channel == Channel::Microphone
            && reference.is_some_and(|reference| {
                reference.frames.saturating_sub(start + count) < ECHO_LOOKAHEAD_FRAMES
            })
        {
            // A growing reference could change echo reduction for this window.
            return None;
        }
    }
    Some((count, remaining > size))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn file(channel: Channel, frames: u64) -> PartFile {
        PartFile {
            part: 0,
            channel,
            path: PathBuf::new(),
            frames,
        }
    }

    #[test]
    fn open_windows_need_lookahead_and_a_complete_echo_reference() {
        let size = CHUNK_SAMPLES as u64;
        let mic = file(Channel::Microphone, size + 1);
        let system = file(Channel::SystemAudio, size);
        assert_eq!(window(None, &mic, 0, false), Some((size, true)));
        assert_eq!(window(None, &system, 0, false), None);
        assert_eq!(window(None, &system, 0, true), Some((size, false)));
        assert_eq!(window(None, &mic, size, true), Some((1, false)));
    }

    #[test]
    fn microphone_window_waits_for_echo_lookahead() {
        let size = CHUNK_SAMPLES as u64;
        let start = size;
        let mic = file(Channel::Microphone, start + size + 1);
        let ready = start + size + u64::from(arca_audio::SAMPLE_RATE) * 64 / 1_000;
        let short = file(Channel::SystemAudio, ready - 1);
        let complete = file(Channel::SystemAudio, ready);
        assert_eq!(window(Some(&short), &mic, start, false), None);
        assert_eq!(
            window(Some(&complete), &mic, start, false),
            Some((size, true))
        );
        assert_eq!(window(Some(&short), &mic, start, true), Some((size, true)));
    }

    fn test_app() -> (MeetingsApp, tempfile::TempDir) {
        use std::os::unix::fs::PermissionsExt;

        let root = tempfile::tempdir().unwrap();
        let state = root.path().join("state");
        fs::create_dir_all(&state).unwrap();
        let app = super::super::super::tests::service_with(
            &state,
            share::Share::new(Arc::new(share::Offline)),
        );
        let helper = root
            .path()
            .join("speech-transcriber/arca-speech-transcriber");
        fs::create_dir_all(helper.parent().unwrap()).unwrap();
        fs::write(
            &helper,
            r#"#!/bin/sh
if [ "$1" = --supported ]; then exit 0; fi
printf '%s' '{"words":[{"text":"hello","start":0.2,"end":0.8}]}'
"#,
        )
        .unwrap();
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o755)).unwrap();
        nano::test_install(&app.model_dir);
        (app, root)
    }

    #[tokio::test]
    async fn completed_capture_parts_reuse_the_same_saved_transcript() {
        let (app, _root) = test_app();
        let mut meeting = super::super::super::tests::fixture(&app);
        let dir = OwnerSessions::open(&app.chat.state, "desktop")
            .unwrap()
            .create(&meeting.id.to_string())
            .unwrap();
        fs::create_dir(dir.path().join("part-1")).unwrap();
        let mut audio = super::super::super::live::tests::caf_header();
        for i in 0..16000 {
            let sample = if i % 32 < 16 { 900i16 } else { -900i16 };
            audio.extend_from_slice(&sample.to_le_bytes());
        }
        for path in ["microphone.caf", "part-1/microphone.caf"] {
            fs::write(dir.path().join(path), &audio).unwrap();
        }
        let cache = std::sync::Mutex::new(Cache::default());
        round(&app, dir.path(), &cache).await.unwrap();
        let cache = cache.into_inner().unwrap();
        assert_eq!(cache.tracks.len(), 1);
        fs::write(dir.path().join("finished"), b"arca-audio-v1\n").unwrap();
        transcribe(&app, &mut meeting, &scribe::Approval::Local, cache)
            .await
            .unwrap();
        let cached = std::mem::take(&mut meeting.segments);
        transcribe(
            &app,
            &mut meeting,
            &scribe::Approval::Local,
            Cache::default(),
        )
        .await
        .unwrap();
        assert_eq!(cached.len(), 2);
        assert_eq!(json!(meeting.segments), json!(cached));
    }

    #[tokio::test]
    async fn in_person_windows_are_decoded_early_and_match_the_saved_pass() {
        check_in_person(false).await;
    }

    #[tokio::test]
    async fn a_late_system_track_discards_mic_windows_prepared_without_it() {
        check_in_person(true).await;
    }

    async fn check_in_person(late_reference: bool) {
        let (app, _root) = test_app();
        let mut meeting = super::super::super::tests::fixture(&app);
        let dir = OwnerSessions::open(&app.chat.state, "desktop")
            .unwrap()
            .create(&meeting.id.to_string())
            .unwrap();
        let header = super::super::super::live::tests::caf_header();
        let mut audio = header.clone();
        let samples = CHUNK_SAMPLES + 16_000;
        for sample in (0..samples).map(|i| if i % 32 < 16 { 900i16 } else { -900 }) {
            audio.extend_from_slice(&sample.to_le_bytes());
        }
        let mic = dir.path().join("microphone.caf");
        fs::write(&mic, &audio).unwrap();
        let cache = std::sync::Mutex::new(Cache::default());
        round(&app, dir.path(), &cache).await.unwrap();
        let mut cache = cache.into_inner().unwrap();
        assert!(cache.tracks[&mic].windows[0].without_reference);
        assert!(!cache.tracks[&mic].windows[0].rows.is_empty());
        // Mark a reused window so equal fixture decoder replies cannot mask
        // whether the finalized pass actually consumed or discarded it.
        cache.tracks.get_mut(&mic).unwrap().windows[0].rows[0].text = "cached".into();
        if late_reference {
            fs::write(dir.path().join("systemAudio.caf"), &audio).unwrap();
        }
        fs::write(dir.path().join("finished"), b"arca-audio-v1\n").unwrap();
        transcribe(&app, &mut meeting, &scribe::Approval::Local, cache)
            .await
            .unwrap();
        let mut cached = std::mem::take(&mut meeting.segments);
        assert_eq!(
            cached.iter().any(|row| row.text == "cached"),
            !late_reference
        );
        for row in &mut cached {
            if row.text == "cached" {
                row.text = "hello".into();
            }
        }
        transcribe(
            &app,
            &mut meeting,
            &scribe::Approval::Local,
            Cache::default(),
        )
        .await
        .unwrap();
        assert!(cached == meeting.segments);
    }

    #[test]
    fn cache_is_scoped_to_the_exact_track_offset_and_language() {
        let path = PathBuf::from("first-part");
        let mut cache = Cache {
            requested: Some("en"),
            ..Cache::default()
        };
        let prefix = || Prefix {
            offset: 1600,
            next: 32,
            windows: vec![Window {
                start: 0,
                count: 32,
                without_reference: false,
                rows: vec![],
            }],
        };
        cache.tracks.insert(path.clone(), prefix());
        assert_eq!(cache.take(&path, 0, None, Some("en"), false).count(), 0);
        cache.tracks.insert(path.clone(), prefix());
        assert_eq!(cache.take(&path, 1600, None, Some("ko"), false).count(), 0);
        cache.tracks.insert(path.clone(), prefix());
        assert_eq!(cache.take(&path, 1600, None, Some("en"), false).count(), 1);
        assert_eq!(cache.take(&path, 1600, None, Some("en"), false).count(), 0);
    }
}
