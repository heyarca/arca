use super::*;
use arca_audio::{
    Channel, OwnerSessions, RecordingArtifacts,
    transcribe::{RecordingPcm, encode_wav},
};
use reqwest::multipart;
#[cfg(not(test))]
use sha2::{Digest, Sha256};
use tokio::process::Command;
pub(super) const MODEL_BYTES: u64 = 574041195;
#[cfg(not(test))]
const URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-large-v3-turbo-q5_0.bin?download=true";
#[cfg(not(test))]
const HASH: &str = "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2";

async fn model(dir: &FsPath) -> Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let path = dir.join("large-v3-turbo-q5_0.bin");
    let lock = fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("model.lock"))?;
    let lock = tokio::task::spawn_blocking(move || {
        lock.lock()?;
        Ok::<_, std::io::Error>(lock)
    })
    .await
    .map_err(|_| Failure("model lock failed"))??;
    if fs::metadata(&path).is_ok_and(|m| m.len() == MODEL_BYTES) {
        return Ok(path);
    }
    #[cfg(test)]
    {
        drop(lock);
        Err(Failure("missing synthetic speech model"))
    }
    // On its own: it takes minutes, and whoever asked may be gone before that. The next one to ask
    // waits for the lock and finds the model.
    #[cfg(not(test))]
    {
        let dir = dir.to_owned();
        tokio::spawn(async move {
            let _lock = lock;
            fetch_model(&dir, path).await
        })
        .await
        .map_err(|_| Failure("speech model download failed"))?
    }
}

#[cfg(not(test))]
async fn fetch_model(dir: &FsPath, path: PathBuf) -> Result<PathBuf> {
    let tmp = dir.join("download.part");
    let output = Command::new("/usr/bin/curl")
        .kill_on_drop(true)
        .args([
            "-q",
            "--fail",
            "--silent",
            "--location",
            "--proto",
            "=https",
            "--proto-redir",
            "=https",
            "--retry",
            "2",
            "--connect-timeout",
            "20",
            "--max-time",
            "1800",
            "--max-filesize",
            "574041195",
            "--output",
        ])
        .arg(&tmp)
        .arg(URL)
        .status()
        .await?;
    if !output.success() {
        return Err(Failure("speech model download failed"));
    }
    let check = tmp.clone();
    tokio::task::spawn_blocking(move || {
        let mut file = fs::File::open(check)?;
        let mut hash = Sha256::new();
        std::io::copy(&mut file, &mut hash)?;
        if format!("{:x}", hash.finalize()) != HASH {
            return Err(Failure("speech model checksum mismatch"));
        }
        Ok(())
    })
    .await
    .map_err(|_| Failure("speech model verification failed"))??;
    fs::rename(tmp, &path)?;
    Ok(path)
}
pub(super) fn wav_duration(bytes: &[u8]) -> Result<u64> {
    Ok(wav_pcm(bytes)?.len() as u64 / 32)
}

fn wav_pcm(bytes: &[u8]) -> Result<&[u8]> {
    let data = arca_audio::playback::wav_pcm_range(std::io::Cursor::new(bytes), bytes.len() as u64)
        .map_err(|_| Failure("Import a mono, 16 kHz PCM16 WAV file"))?;
    Ok(&bytes[data.start as usize..data.end as usize])
}
#[derive(Deserialize)]
struct Whisper {
    transcription: Vec<Utterance>,
}
#[derive(Deserialize)]
struct Utterance {
    offsets: Offsets,
    text: Spoken,
}
/// Text as whisper.cpp wrote it. Whisper builds rarer Korean syllables from several tokens
/// and sometimes stops in between, so a character can lack its last bytes.
struct Spoken(Vec<u8>);
impl<'de> Deserialize<'de> for Spoken {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct Bytes;
        impl serde::de::Visitor<'_> for Bytes {
            type Value = Spoken;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("text")
            }
            fn visit_bytes<E>(self, v: &[u8]) -> std::result::Result<Spoken, E> {
                Ok(Spoken(v.to_vec()))
            }
        }
        d.deserialize_bytes(Bytes)
    }
}
impl Spoken {
    /// The readable text, without such a character. Its other bytes appear nowhere else.
    fn text(&self) -> String {
        let readable: String = self.0.utf8_chunks().map(|chunk| chunk.valid()).collect();
        readable.trim().to_owned()
    }
}
#[derive(Deserialize)]
struct Offsets {
    from: i64,
    to: i64,
}

#[derive(Deserialize)]
struct ScribeResponse {
    #[serde(default)]
    words: Vec<ScribeWord>,
}
#[derive(Deserialize)]
struct ScribeWord {
    text: String,
    start: f64,
    end: f64,
    #[serde(default)]
    speaker_id: Option<String>,
}

fn scribe_segments(r: ScribeResponse, channel: Option<&str>, offset: i64) -> Vec<Segment> {
    let mut out = Vec::new();
    let mut speaker = None;
    for w in r
        .words
        .into_iter()
        .filter(|w| !w.text.trim().is_empty() && w.end > w.start)
    {
        let start = offset + (w.start * 1000.0) as i64;
        let end = offset + (w.end * 1000.0) as i64;
        if speaker == w.speaker_id && out.last().is_some_and(|s: &Segment| s.end_ms <= start) {
            let seg = out.last_mut().unwrap();
            seg.end_ms = end;
            seg.text.push_str(&w.text);
        } else {
            speaker = w.speaker_id;
            out.push(Segment {
                start_ms: start,
                end_ms: end,
                text: w.text.trim().into(),
                channel: channel.map(str::to_owned),
            });
        }
    }
    out
}
fn collapse_repeated_segments(input: Vec<Segment>) -> Vec<Segment> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < input.len() {
        let mut j = i + 1;
        while j < input.len() && input[j].text == input[i].text {
            j += 1;
        }
        out.push(input[i].clone());
        if j - i >= 3 {
            out.last_mut().unwrap().end_ms = input[j - 1].end_ms;
        } else {
            out.extend(input[i + 1..j].iter().cloned());
        }
        i = j;
    }
    out
}
/// One client serves every chunk; a key is read only at the dispatch gate.
struct Scribe {
    client: reqwest::Client,
    endpoint: String,
}

struct Chunk<'a> {
    audio: &'a FsPath,
    /// How loud every 100 ms of it is.
    levels: &'a [f32],
    channel: Option<&'static str>,
    offset: i64,
}

/// What this Mac transcribes with: the model and the one language of the recording.
struct Local {
    model: PathBuf,
    language: &'static str,
}

/// One continuous stretch of one channel, `offset` ms into the recording.
struct Track<'a> {
    channel: Option<&'static str>,
    offset: i64,
    audio: Box<dyn language::Audio + Send + 'a>,
}

struct ImportedPcm<'a>(&'a [u8]);
impl language::Audio for ImportedPcm<'_> {
    fn samples(&self) -> u64 {
        self.0.len() as u64 / 2
    }
    fn read(&self, start: u64, count: u64) -> Result<Vec<i16>> {
        let range = start as usize * 2..(start + count) as usize * 2;
        let bytes = self.0.get(range).ok_or(Failure("invalid audio part"))?;
        let samples = bytes.as_chunks::<2>().0.iter().copied();
        Ok(samples.map(i16::from_le_bytes).collect())
    }
}
impl language::Audio for RecordingPcm {
    fn samples(&self) -> u64 {
        self.total_samples()
    }
    fn read(&self, start: u64, count: u64) -> Result<Vec<i16>> {
        RecordingPcm::read(self, start, count).map_err(|_| Failure("invalid audio part"))
    }
}

impl Scribe {
    fn new(endpoint: String) -> Result<Self> {
        // Transcription holds the meetings worker, so a stalled upload must end.
        // A chunk is at most 5 minutes of 16 kHz mono PCM16 (about 10 MB); 5
        // minutes covers that upload on a slow uplink plus Scribe's processing.
        let client = reqwest::Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .retry(reqwest::retry::never())
            .connect_timeout(std::time::Duration::from_secs(20))
            .timeout(std::time::Duration::from_secs(300))
            .build()
            .map_err(|_| Failure("speech provider client failed"))?;
        Ok(Self { client, endpoint })
    }

    async fn recognize(
        &self,
        s: &Meetings,
        id: Uuid,
        approval: &scribe::Approval,
        chunk: &Chunk<'_>,
    ) -> Result<Option<Vec<Segment>>> {
        let file = multipart::Part::bytes(fs::read(chunk.audio)?)
            .file_name("chunk.wav")
            .mime_str("audio/wav")
            .map_err(|_| Failure("invalid audio upload"))?;
        let form = multipart::Form::new()
            .text("model_id", "scribe_v2")
            .text("diarize", "true")
            .part("file", file);
        // ElevenLabs detects the language itself unless the person chose one.
        let form = match s.prefs()?.transcription_language {
            // Whisper has its own code for Javanese.
            Some(saved) if saved == "jw" => form.text("language_code", "jv"),
            Some(saved) => form.text("language_code", saved),
            None => form,
        };
        let Some(key) = scribe::authorize(s, id, approval) else {
            return Ok(None);
        };
        let response = self
            .client
            .post(&self.endpoint)
            .header("xi-api-key", key)
            .multipart(form)
            .send()
            .await
            .map_err(|_| Failure("speech provider request failed"))?;
        if !response.status().is_success() {
            return Err(Failure("speech provider request failed"));
        }
        Ok(Some(scribe_segments(
            response
                .json()
                .await
                .map_err(|_| Failure("invalid speech provider response"))?,
            chunk.channel,
            chunk.offset,
        )))
    }
}

/// Transcribes one recording. The model, the language and the ElevenLabs route are settled
/// once and then used for every part of it.
struct Transcriber<'a> {
    s: &'a MeetingsApp,
    approval: &'a scribe::Approval,
    tracks: &'a [Track<'a>],
    client: Option<Scribe>,
    local: Option<Local>,
}

impl Transcriber<'_> {
    /// Every track in bounded chunks, with sample-exact timestamps. A chunk that fails twice
    /// becomes a gap. It is an error only when nothing at all came through.
    async fn every_part(&mut self, m: &mut Meeting) -> Result<(Vec<Segment>, Vec<Gap>)> {
        let work = language::workspace(self.s)?;
        let wav = work.path().join("part.wav");
        let mut segments = vec![];
        let mut missing = vec![];
        let mut failed = None;
        for track in self.tracks {
            for start in (0..track.audio.samples()).step_by(CHUNK_SAMPLES) {
                let result = match self.part(m, track, start, &wav).await {
                    Err(_) => self.part(m, track, start, &wav).await,
                    done => done,
                };
                match result {
                    Ok(found) => segments.extend(found),
                    Err(e) => {
                        let at = track.offset + (start / 16) as i64;
                        eprintln!(
                            "Arca meetings: {} has a part without a transcript at {at} ms ({})",
                            m.id, e.0
                        );
                        let count = (track.audio.samples() - start).min(CHUNK_SAMPLES as u64);
                        missing.push(Gap::new(at, count, track.channel));
                        failed = Some(e);
                    }
                }
            }
        }
        match failed {
            Some(e) if segments.is_empty() => Err(e),
            _ => Ok((segments, missing)),
        }
    }

    async fn part(
        &mut self,
        m: &mut Meeting,
        track: &Track<'_>,
        start: u64,
        wav: &FsPath,
    ) -> Result<Vec<Segment>> {
        // Bound memory for long meetings.
        let count = (track.audio.samples() - start).min(CHUNK_SAMPLES as u64);
        let samples = track.audio.read(start, count)?;
        let levels = language::levels(&samples);
        if !levels.iter().any(|level| *level >= language::AUDIBLE) {
            return Ok(vec![]);
        }
        let bytes = encode_wav(&samples).map_err(|_| Failure("could not convert PCM"))?;
        fs::write(wav, bytes)?;
        let chunk = Chunk {
            audio: wav,
            levels: &levels,
            channel: track.channel,
            offset: track.offset + (start / 16) as i64,
        };
        self.run(m, chunk).await
    }

    /// Try the admitted Scribe route, otherwise run this chunk on-device.
    async fn run(&mut self, m: &mut Meeting, chunk: Chunk<'_>) -> Result<Vec<Segment>> {
        let (s, approval) = (self.s, self.approval);
        if let Some(speech) = self.client.as_ref() {
            match speech.recognize(s, m.id, approval, &chunk).await {
                Ok(Some(result)) if !result.is_empty() => {
                    scribe::record(s, approval, "completed");
                    scribe::Processing::ElevenLabs.record(m, s)?;
                    return Ok(result);
                }
                Ok(None) => {
                    scribe::record(s, approval, "skipped");
                    self.client = None;
                }
                Ok(Some(_)) | Err(_) => {
                    scribe::record(s, approval, "failed");
                    scribe::Processing::ElevenLabs.record(m, s)?;
                }
            }
        }
        scribe::Processing::Local.record(m, s)?;
        let local = match &self.local {
            Some(local) => local,
            None => {
                let local = self.prepare_local(m).await?;
                self.local.insert(local)
            }
        };
        let result = recognize(s, local, chunk.audio).await?;
        Ok(collapse_repeated_segments(spoken_segments(result, &chunk)))
    }

    /// Settles the language once, so every part of the recording is heard the same way.
    async fn prepare_local(&self, m: &mut Meeting) -> Result<Local> {
        let model = model(&self.s.model_dir).await?;
        let audio: Vec<&dyn language::Audio> = self
            .tracks
            .iter()
            .map(|track| &*track.audio as &dyn language::Audio)
            .collect();
        let language = language::choose(self.s, &model, &audio).await;
        m.language = Some(language.to_owned());
        self.s.save(m)?;
        Ok(Local { model, language })
    }
}

fn spoken_segments(result: Whisper, chunk: &Chunk<'_>) -> Vec<Segment> {
    let said = result.transcription.into_iter();
    said
        // Whisper also writes captions over silence, such as "Thank you.".
        .filter(|u| language::audible(chunk.levels, u.offsets.from, u.offsets.to))
        .map(|u| Segment {
            start_ms: chunk.offset + u.offsets.from,
            end_ms: chunk.offset + u.offsets.to,
            text: u.text.text(),
            channel: chunk.channel.map(str::to_owned),
        })
        .filter(|seg| !seg.text.is_empty() && seg.end_ms > seg.start_ms)
        .collect()
}
const CHUNK_SAMPLES: usize = 16000 * 300;

pub(super) async fn transcribe(
    s: &MeetingsApp,
    m: &mut Meeting,
    approval: &scribe::Approval,
) -> Result<()> {
    m.phase = Phase::Downloading;
    s.save(m)?;
    let client = if matches!(approval, scribe::Approval::Local) {
        None
    } else {
        Scribe::new(scribe::ENDPOINT.into()).ok()
    };
    if client.is_none() {
        scribe::Processing::Local.record(m, s)?;
        model(&s.model_dir).await?;
    }
    m.phase = Phase::Transcribing;
    s.save(m)?;
    let started = std::time::Instant::now();
    let import = s.folder(m.id).join("import.wav");
    let bytes;
    let mut tracks = vec![];
    let mut missing = vec![];
    if import.exists() {
        bytes = fs::read(&import)?;
        let pcm = wav_pcm(&bytes)?;
        m.duration_ms = pcm.len() as u64 / 32;
        // Only PCM samples go on. A user-supplied WAV can contain metadata
        // and extra bytes outside the audio range Arca accepted.
        tracks.push(Track {
            channel: None,
            offset: 0,
            audio: Box::new(ImportedPcm(pcm)),
        });
    } else {
        let sessions = OwnerSessions::open_existing(&s.chat.state, "desktop")?;
        let dir = sessions.open_prepared(&m.id.to_string())?;
        let artifacts = RecordingArtifacts::open_finished(dir.path())?;
        m.duration_ms = artifacts.elapsed().as_millis() as u64;
        let mut offset = 0;
        for part in artifacts.files.chunk_by(|a, b| a.part == b.part) {
            for file in part.iter().filter(|f| f.frames > 0) {
                let channel = Some(match file.channel {
                    Channel::Microphone => "mic",
                    Channel::SystemAudio => "system",
                });
                match RecordingPcm::open(std::slice::from_ref(&file.path)) {
                    Ok(pcm) => tracks.push(Track {
                        channel,
                        offset,
                        audio: Box::new(pcm),
                    }),
                    Err(_) => {
                        eprintln!("Arca meetings: {} has an unreadable audio file", m.id);
                        missing.push(Gap::new(offset, file.frames, channel));
                    }
                }
            }
            offset += part.iter().map(|f| f.frames).max().unwrap_or(0) as i64 / 16;
        }
        if tracks.is_empty() {
            return Err(Failure("could not read capture"));
        }
    }
    let mut transcriber = Transcriber {
        s,
        approval,
        tracks: &tracks,
        client,
        local: None,
    };
    let (mut segments, gaps) = transcriber.every_part(m).await?;
    if segments.is_empty() {
        return Err(Failure("no speech recognized"));
    }
    segments.sort_by_key(|s| s.start_ms);
    missing.extend(gaps);
    missing.sort_by_key(|gap| gap.start_ms);
    m.segments = segments;
    m.missing = missing;
    m.transcription_ms = started.elapsed().as_millis() as u64;
    s.save(m)
}

/// A speech program that ships beside the engine.
pub(super) fn engine(s: &Meetings, name: &str) -> Result<PathBuf> {
    let root = s.chat.binary.parent().and_then(FsPath::parent);
    let root = root.ok_or(Failure("missing speech engine"))?;
    Ok(root.join("whisper").join(name))
}

async fn recognize(s: &Meetings, local: &Local, audio: &FsPath) -> Result<Whisper> {
    let output = audio.with_extension("json");
    let _ = fs::remove_file(&output);
    let status = Command::new(engine(s, "whisper-cli")?)
        .kill_on_drop(true)
        .arg("-m")
        .arg(&local.model)
        .arg("-f")
        .arg(audio)
        .args(["-l", local.language, "-oj", "-of"])
        .arg(audio.with_extension(""))
        .args(["-mc", "0", "-nth", "0.6"])
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .await?;
    if !status.success() {
        return Err(Failure("local speech engine failed"));
    }
    let bytes = fs::read(output).map_err(|_| Failure("the speech engine wrote no transcript"))?;
    serde_json::from_slice(&bytes)
        .map_err(|_| Failure("the speech engine wrote a damaged transcript"))
}

// Taking the worker out of its slot while writing/reading is deliberate: a
// cancelled request drops the pipes and child instead of reusing a partial reply.
// Live capture captions reuse this decoder through its own slot (meetings/live.rs).
pub(super) struct TalkDecoder {
    child: tokio::process::Child,
    input: tokio::process::ChildStdin,
    output: tokio::io::Lines<tokio::io::BufReader<tokio::process::ChildStdout>>,
    language: Option<&'static str>,
}

impl TalkDecoder {
    /// Without a language the decoder detects one for every window, as Talk needs.
    pub(super) async fn acquire(
        s: &MeetingsApp,
        cached: Option<Self>,
        language: Option<&'static str>,
    ) -> Result<Self> {
        use tokio::io::AsyncBufReadExt;
        if let Some(mut worker) = cached
            && worker.language == language
            && worker.child.try_wait()?.is_none()
        {
            return Ok(worker);
        }
        let mut child = Command::new(engine(s, "talk-decoder")?)
            .arg(model(&s.model_dir).await?)
            .args(language)
            .kill_on_drop(true)
            .stdin(std::process::Stdio::piped())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::null())
            .spawn()?;
        let input = child.stdin.take().ok_or(Failure("missing decoder pipe"))?;
        let mut output =
            tokio::io::BufReader::new(child.stdout.take().ok_or(Failure("missing decoder pipe"))?)
                .lines();
        if output.next_line().await?.as_deref() != Some("ready") {
            return Err(Failure("local speech engine failed to load"));
        }
        Ok(Self {
            child,
            input,
            output,
            language,
        })
    }

    pub(super) async fn transcribe(&mut self, pcm: &[u8]) -> Result<Value> {
        use tokio::io::AsyncWriteExt;
        self.input
            .write_all(&(pcm.len() as u32).to_le_bytes())
            .await?;
        self.input.write_all(pcm).await?;
        self.input.flush().await?;
        let reply = self
            .output
            .next_line()
            .await?
            .ok_or(Failure("local speech engine stopped"))?;
        serde_json::from_str(&reply).map_err(|_| Failure("invalid speech result"))
    }
}

/// True when the local speech engine and model are already on disk. Live
/// captions start only with what is installed; checking never downloads.
pub(super) fn local_ready(s: &MeetingsApp) -> bool {
    engine(s, "talk-decoder").is_ok_and(|exe| exe.is_file())
        && model_path(s)
            .metadata()
            .is_ok_and(|meta| meta.len() == MODEL_BYTES)
}

pub(super) fn model_path(s: &Meetings) -> PathBuf {
    s.model_dir.join("large-v3-turbo-q5_0.bin")
}

pub(super) async fn prepare(State(s): State<MeetingsApp>) -> Result<Json<bool>> {
    let mut slot = s.talk_worker.lock().await;
    *slot = Some(TalkDecoder::acquire(&s, slot.take(), None).await?);
    Ok(Json(true))
}

pub(super) async fn talk(
    State(s): State<MeetingsApp>,
    body: axum::body::Bytes,
) -> Result<Json<Value>> {
    let pcm = wav_pcm(&body)?;
    if pcm.len() < 32 || pcm.len() > 16000 * 32 {
        return Err(Failure("invalid speech window"));
    }
    let mut slot = s
        .talk_worker
        .try_lock()
        .map_err(|_| Failure("speech engine busy"))?;
    let mut worker = TalkDecoder::acquire(&s, slot.take(), None).await?;
    let result = match worker.transcribe(pcm).await {
        Ok(result) => result,
        Err(_) => {
            // The idle expiry can win the race between try_wait and write.
            // Decoding local PCM has no externally visible side effects.
            drop(worker);
            worker = TalkDecoder::acquire(&s, None, None).await?;
            worker.transcribe(pcm).await?
        }
    };
    *slot = Some(worker);
    Ok(Json(result))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scribe_words_group_by_speaker_with_offset() {
        let segments = scribe_segments(
            ScribeResponse {
                words: vec![
                    ScribeWord {
                        text: "안녕 ".into(),
                        start: 0.1,
                        end: 0.4,
                        speaker_id: Some("A".into()),
                    },
                    ScribeWord {
                        text: "하세요".into(),
                        start: 0.4,
                        end: 0.8,
                        speaker_id: Some("A".into()),
                    },
                    ScribeWord {
                        text: "네".into(),
                        start: 1.0,
                        end: 1.2,
                        speaker_id: Some("B".into()),
                    },
                ],
            },
            Some("mic"),
            500,
        );
        assert_eq!(segments.len(), 2);
        assert_eq!(
            (
                segments[0].start_ms,
                segments[0].end_ms,
                segments[0].text.as_str()
            ),
            (600, 1300, "안녕하세요")
        );
        assert_eq!(
            (
                segments[1].start_ms,
                segments[1].end_ms,
                segments[1].text.as_str()
            ),
            (1500, 1700, "네")
        );
    }

    #[test]
    fn whisper_repeated_runs_collapse_at_three() {
        let segment = |start_ms: i64, text: &str| Segment {
            start_ms,
            end_ms: start_ms + 100,
            channel: None,
            text: text.into(),
        };
        let result = collapse_repeated_segments(vec![
            segment(0, "같음"),
            segment(100, "같음"),
            segment(200, "같음"),
            segment(300, "다름"),
        ]);
        assert_eq!(result.len(), 2);
        assert_eq!(
            (
                result[0].start_ms,
                result[0].end_ms,
                result[0].text.as_str()
            ),
            (0, 300, "같음")
        );
    }

    #[tokio::test]
    async fn failed_scribe_chunk_falls_back_and_revocation_blocks_the_next_upload() {
        use std::{
            os::unix::fs::PermissionsExt,
            sync::atomic::{AtomicUsize, Ordering},
        };
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        fs::create_dir_all(&state).unwrap();
        let s = super::super::tests::service_with(
            &state,
            super::super::share::Share::new(Arc::new(super::super::share::Offline)),
        );
        let mut m = super::super::tests::fixture(&s);
        fs::create_dir_all(&s.model_dir).unwrap();
        fs::File::create(s.model_dir.join("large-v3-turbo-q5_0.bin"))
            .unwrap()
            .set_len(MODEL_BYTES)
            .unwrap();
        let engine = dir.path().join("whisper/whisper-cli");
        fs::create_dir_all(engine.parent().unwrap()).unwrap();
        fs::write(
            &engine,
            "#!/bin/sh\nwhile [ $# -gt 0 ]; do [ \"$1\" = -of ] && out=\"$2\"; shift; done\nprintf '{\"transcription\":[{\"offsets\":{\"from\":0,\"to\":900},\"text\":\" local words\"}]}' > \"$out.json\"\n",
        )
        .unwrap();
        fs::set_permissions(&engine, fs::Permissions::from_mode(0o755)).unwrap();
        let hits = Arc::new(AtomicUsize::new(0));
        let incoming = hits.clone();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            axum::serve(
                listener,
                Router::new().route(
                    "/speech",
                    post(move || async move {
                        incoming.fetch_add(1, Ordering::SeqCst);
                        axum::http::StatusCode::BAD_GATEWAY
                    }),
                ),
            )
            .await
            .unwrap();
        });
        let audio = s.folder(m.id).join("chunk.wav");
        fs::write(&audio, encode_wav(&[0; 1600]).unwrap()).unwrap();
        let chunk = || Chunk {
            audio: &audio,
            levels: &[900.0],
            channel: Some("mic"),
            offset: 300_000,
        };
        *s.scribe_test_key.lock().unwrap() = Some("synthetic-key".into());
        let before_consent = scribe::admit(&s, m.id, &Choice::default()).unwrap();
        let transcriber = |approval| Transcriber {
            s: &s,
            approval,
            tracks: &[],
            client: Some(Scribe::new(format!("http://{addr}/speech")).unwrap()),
            local: None,
        };
        let mut denied = transcriber(&before_consent);
        denied.run(&mut m, chunk()).await.unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 0);
        let scope = scribe::scopes(&s).await.remove(0);
        auto_yes::allow_test(&s, scribe::KIND, &scope.id, 0);
        let approval = scribe::admit(&s, m.id, &Choice::default()).unwrap();
        let mut allowed = transcriber(&approval);
        let segments = allowed.run(&mut m, chunk()).await.unwrap();
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert_eq!(
            (
                segments[0].start_ms,
                segments[0].end_ms,
                segments[0].text.as_str()
            ),
            (300_000, 300_900, "local words")
        );
        auto_yes::pause_test(&s);
        let again = allowed.run(&mut m, chunk()).await.unwrap();
        assert_eq!(again[0].text, "local words");
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert!(allowed.client.is_none());
        server.abort();
    }

    /// Stands in for whisper-cli: it notes how it was called, answers `-dl` with `heard`,
    /// writes `reply.json`, and runs `fail-N` instead on the Nth transcription.
    const CLI: &str = r#"#!/bin/sh
here=$(dirname "$0"); files=0
while [ $# -gt 0 ]; do
  case "$1" in
    -of) out=$2; shift ;;
    -l) lang=$2; shift ;;
    -f) files=$((files+1)); shift ;;
    -dl) detect=1 ;;
  esac
  shift
done
if [ -n "$detect" ]; then
  echo "asked about $files" >> "$here/log"
  while [ $files -gt 0 ]; do
    echo "whisper: auto-detected language: $(cat "$here/heard")" >&2; files=$((files-1))
  done
  exit 0
fi
echo "$lang" >> "$here/log"
fail="$here/fail-$(grep -vc asked "$here/log")"
[ -f "$fail" ] && . "$fail"
cp "$here/reply.json" "$out.json"
"#;
    const SAID: &[u8] =
        br#"{"transcription":[{"offsets":{"from":0,"to":900},"text":" local words"}]}"#;

    struct Bench {
        s: MeetingsApp,
        whisper: PathBuf,
        _dir: tempfile::TempDir,
    }
    fn bench() -> Bench {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        fs::create_dir_all(&state).unwrap();
        let s = super::super::tests::service_with(
            &state,
            super::super::share::Share::new(Arc::new(super::super::share::Offline)),
        );
        fs::create_dir_all(&s.model_dir).unwrap();
        let model = fs::File::create(model_path(&s)).unwrap();
        model.set_len(MODEL_BYTES).unwrap();
        let whisper = dir.path().join("whisper");
        fs::create_dir_all(&whisper).unwrap();
        let cli = whisper.join("whisper-cli");
        fs::write(&cli, CLI).unwrap();
        fs::set_permissions(&cli, fs::Permissions::from_mode(0o755)).unwrap();
        fs::write(whisper.join("reply.json"), SAID).unwrap();
        fs::write(whisper.join("heard"), "ko (p = 0.95)").unwrap();
        Bench {
            s,
            whisper,
            _dir: dir,
        }
    }
    impl Bench {
        /// An imported recording: seconds of sound (true) and of silence (false).
        fn recording(&self, stretches: &[(usize, bool)]) -> Meeting {
            let mut m = super::super::tests::fixture(&self.s);
            (m.notes, m.segments, m.phase) = (None, vec![], Phase::Queued);
            let samples: Vec<i16> = stretches
                .iter()
                .flat_map(|(seconds, sound)| {
                    let level = if *sound { 3000 } else { 0 };
                    (0..seconds * 16_000).map(move |i| if i % 2 == 0 { level } else { -level })
                })
                .collect();
            let wav = encode_wav(&samples).unwrap();
            fs::write(self.s.folder(m.id).join("import.wav"), wav).unwrap();
            self.s.save(&m).unwrap();
            m
        }
        async fn transcribe(&self, m: &mut Meeting) -> Result<()> {
            transcribe(&self.s, m, &scribe::Approval::Local).await
        }
        fn calls(&self) -> Vec<String> {
            let log = fs::read_to_string(self.whisper.join("log")).unwrap_or_default();
            log.lines().map(str::to_owned).collect()
        }
        fn fail(&self, call: usize, how: &str) {
            fs::write(self.whisper.join(format!("fail-{call}")), how).unwrap();
        }
        async fn set(&self, settings: Value) {
            let _ = set_settings(State(self.s.clone()), Json(settings))
                .await
                .unwrap();
        }
    }

    #[test]
    fn a_character_the_engine_cut_costs_only_itself() {
        // Bytes that whisper-cli 1.9.0 wrote for fast Korean speech: one syllable cut at the
        // end of a segment and one in the middle of the next.
        let mut json = Vec::new();
        for (from, bytes) in [
            (0, &b"\xec\xa7\xa7\xea\xb2\x8c \xec\x9d"[..]),
            (
                1000,
                &b" \xeb\x81\x99\xeb\x81\x99\xeb\x8c\xec\x97\x88\xea\xb3\xa0"[..],
            ),
            (2000, &b" \xec\x9d"[..]),
            (
                3000,
                " \"끝\" \\ end"
                    .replace('\\', r"\\")
                    .replace('"', "\\\"")
                    .as_bytes(),
            ),
        ] {
            let to = from + 1000;
            json.extend(format!(r#"{{"offsets":{{"from":{from},"to":{to}}},"text":""#).as_bytes());
            json.extend(bytes);
            json.extend(b"\"},");
        }
        json.pop();
        let json = [&br#"{"transcription":["#[..], &json, b"]}"].concat();
        assert!(std::str::from_utf8(&json).is_err());
        let chunk = Chunk {
            audio: FsPath::new(""),
            levels: &[900.0; 40],
            channel: None,
            offset: 0,
        };
        let said = spoken_segments(serde_json::from_slice(&json).unwrap(), &chunk);
        let said: Vec<_> = said.iter().map(|s| (s.start_ms, s.text.as_str())).collect();
        assert_eq!(
            said,
            [(0, "짧게"), (1000, "끙끙었고"), (3000, "\"끝\" \\ end")]
        );
    }

    #[tokio::test]
    async fn one_part_that_cannot_be_transcribed_keeps_the_others_and_is_named() {
        for broken in [
            "exit 1",
            "exit 0",
            r#"printf '{"transcription":[{"off' > "$out.json"; exit 0"#,
        ] {
            let b = bench();
            let mut m = b.recording(&[(601, true)]);
            // The second of three parts, on both tries.
            b.fail(2, broken);
            b.fail(3, broken);
            b.transcribe(&mut m).await.unwrap();
            let saved = b.s.get(m.id).unwrap();
            let starts: Vec<_> = saved.segments.iter().map(|s| s.start_ms).collect();
            assert_eq!(starts, [0, 600_000]);
            assert_eq!(
                json!(saved.missing),
                json!([{"startMs":300_000,"endMs":600_000,"channel":null}])
            );
            assert_eq!(b.calls(), ["asked about 6", "ko", "ko", "ko", "ko"]);
            // Nothing of the work stays in or beside the recording.
            assert_eq!(fs::read_dir(b.s.folder(m.id)).unwrap().count(), 2);
            assert!(
                fs::read_dir(&b.s.dir)
                    .unwrap()
                    .all(|e| { !e.unwrap().file_name().to_string_lossy().starts_with('.') })
            );
        }
    }

    #[tokio::test]
    async fn a_part_that_works_on_the_second_try_is_not_missing_and_all_failing_is_an_error() {
        let b = bench();
        let mut m = b.recording(&[(2, true)]);
        b.fail(1, "exit 1");
        b.transcribe(&mut m).await.unwrap();
        assert!(m.missing.is_empty() && m.segments.len() == 1);
        let mut m = b.recording(&[(2, true)]);
        b.fail(3, "exit 1");
        b.fail(4, "exit 1");
        let error = b.transcribe(&mut m).await.unwrap_err();
        assert_eq!(error.0, "local speech engine failed");
        assert!(b.s.get(m.id).unwrap().segments.is_empty());
    }

    #[tokio::test]
    async fn every_part_is_transcribed_in_the_one_language_that_was_heard() {
        let b = bench();
        let mut m = b.recording(&[(40, false), (320, true)]);
        b.transcribe(&mut m).await.unwrap();
        assert_eq!(b.calls(), ["asked about 6", "ko", "ko"]);
        assert_eq!(b.s.get(m.id).unwrap().language.as_deref(), Some("ko"));
        // A language nobody here uses, or an unsure answer, falls back to Arca's language.
        for (heard, app, expected) in [
            ("ja (p = 0.98)", "ko", "ko"),
            ("en (p = 0.40)", "ko", "ko"),
            ("nonsense", "en", "en"),
            ("en (p = 0.93)", "ko", "en"),
        ] {
            let b = bench();
            fs::write(b.whisper.join("heard"), heard).unwrap();
            b.set(json!({"appLanguage": app})).await;
            let mut m = b.recording(&[(4, true)]);
            b.transcribe(&mut m).await.unwrap();
            assert_eq!(b.calls(), ["asked about 1", expected], "{heard}");
        }
    }

    #[tokio::test]
    async fn a_saved_language_is_used_without_listening_first() {
        let b = bench();
        b.set(json!({"transcriptionLanguage": "ja"})).await;
        let mut m = b.recording(&[(4, true)]);
        b.transcribe(&mut m).await.unwrap();
        assert_eq!(b.calls(), ["ja"]);
        assert_eq!(m.language.as_deref(), Some("ja"));
        // The other settings share the file and stay as they were.
        b.set(json!({"disabled": true})).await;
        let Json(view) = settings(State(b.s.clone())).await.unwrap();
        assert_eq!(view["transcriptionLanguage"], "ja");
        assert_eq!(view["transcriptionLanguages"], json!(["ko", "en", "ja"]));
        b.set(json!({"transcriptionLanguage": "auto"})).await;
        let prefs = b.s.prefs().unwrap();
        assert!(prefs.disabled && prefs.transcription_language.is_none());
        for refused in [json!("klingon"), json!(7)] {
            let refused = json!({"transcriptionLanguage": refused});
            assert!(
                set_settings(State(b.s.clone()), Json(refused))
                    .await
                    .is_err()
            );
        }
    }

    #[tokio::test]
    async fn captions_the_engine_writes_over_silence_are_dropped() {
        let b = bench();
        // One line during the sound, one over the silence after it.
        let reply = r#"{"transcription":[
            {"offsets":{"from":0,"to":1800},"text":" 안녕하세요"},
            {"offsets":{"from":2500,"to":29980},"text":" Thank you."}]}"#;
        fs::write(b.whisper.join("reply.json"), reply).unwrap();
        let mut m = b.recording(&[(2, true), (400, false)]);
        b.transcribe(&mut m).await.unwrap();
        let said: Vec<_> = m.segments.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(said, ["안녕하세요"]);
        // The silent second part is never sent anywhere.
        assert_eq!(b.calls(), ["asked about 1", "ko"]);
        let mut silent = b.recording(&[(30, false)]);
        let error = b.transcribe(&mut silent).await.unwrap_err();
        assert_eq!(error.0, "no speech recognized");
        assert_eq!(b.calls().len(), 2);
    }
}
