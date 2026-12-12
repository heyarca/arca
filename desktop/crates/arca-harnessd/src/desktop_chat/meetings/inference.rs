use super::*;
use arca_audio::{
    Channel, OwnerSessions, RecordingArtifacts,
    transcribe::{RecordingPcm, encode_wav},
};
use reqwest::multipart;
use sha2::{Digest, Sha256};
use tokio::process::Command;
pub(super) const MODEL_BYTES: u64 = 574041195;
const URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-large-v3-turbo-q5_0.bin?download=true";
const HASH: &str = "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2";

async fn model(dir: &FsPath) -> Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let path = dir.join("large-v3-turbo-q5_0.bin");
    let lock = fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("model.lock"))?;
    let _lock = tokio::task::spawn_blocking(move || {
        lock.lock()?;
        Ok::<_, std::io::Error>(lock)
    })
    .await
    .map_err(|_| Failure("model lock failed"))??;
    if fs::metadata(&path).is_ok_and(|m| m.len() == MODEL_BYTES) {
        return Ok(path);
    }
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
    text: String,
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
fn elevenlabs_api_key() -> Option<String> {
    if let Ok(k) = std::env::var("ELEVENLABS_API_KEY")
        && !k.trim().is_empty()
    {
        return Some(k);
    }
    #[cfg(target_os = "macos")]
    {
        let user = std::env::var("USER").ok()?;
        keyring::Entry::new("com.thezone.arca.harnessd.elevenlabs", &user)
            .ok()?
            .get_password()
            .ok()
            .filter(|k| !k.trim().is_empty())
    }
    #[cfg(not(target_os = "macos"))]
    None
}
/// The ElevenLabs Scribe route, used when a key is saved. One client serves
/// every chunk of a transcription.
struct Scribe {
    client: reqwest::Client,
    endpoint: String,
    key: String,
}

impl Scribe {
    fn saved() -> Result<Option<Self>> {
        elevenlabs_api_key()
            .map(|key| Self::new(key, "https://api.elevenlabs.io/v1/speech-to-text".into()))
            .transpose()
    }

    fn new(key: String, endpoint: String) -> Result<Self> {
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
        Ok(Self {
            client,
            endpoint,
            key,
        })
    }

    async fn recognize(
        &self,
        audio: &FsPath,
        channel: Option<&str>,
        offset: i64,
    ) -> Result<Vec<Segment>> {
        let file = multipart::Part::bytes(fs::read(audio)?)
            .file_name("chunk.wav")
            .mime_str("audio/wav")
            .map_err(|_| Failure("invalid audio upload"))?;
        let form = multipart::Form::new()
            .text("model_id", "scribe_v2")
            .text("diarize", "true")
            .part("file", file);
        let response = self
            .client
            .post(&self.endpoint)
            .header("xi-api-key", &self.key)
            .multipart(form)
            .send()
            .await
            .map_err(|_| Failure("speech provider request failed"))?;
        if !response.status().is_success() {
            return Err(Failure("speech provider request failed"));
        }
        Ok(scribe_segments(
            response
                .json()
                .await
                .map_err(|_| Failure("invalid speech provider response"))?,
            channel,
            offset,
        ))
    }
}

/// Whether meeting audio is sent to ElevenLabs. Never exposes the key.
pub(super) fn cloud_transcription() -> bool {
    elevenlabs_api_key().is_some()
}

/// Scribe first when a key is saved; otherwise, or when Scribe fails for this
/// chunk, the local Whisper model. The model is fetched the first time a chunk
/// needs it and reused for later chunks.
async fn run(
    s: &MeetingsApp,
    m: &Meeting,
    local: &mut Option<PathBuf>,
    audio: &FsPath,
    channel: Option<&str>,
    offset: i64,
    scribe: Option<&Scribe>,
) -> Result<Vec<Segment>> {
    if let Some(scribe) = scribe
        && let Ok(result) = scribe.recognize(audio, channel, offset).await
    {
        return Ok(result);
    }
    let model = match local {
        Some(model) => model,
        None => local.insert(model(&s.model_dir).await?),
    };
    let prefix = s.folder(m.id).join("whisper");
    let result = recognize(s, model, audio, &prefix).await?;
    Ok(collapse_repeated_segments(
        result
            .transcription
            .into_iter()
            .filter(|u| !u.text.trim().is_empty() && u.offsets.to > u.offsets.from)
            .map(|u| Segment {
                start_ms: offset + u.offsets.from,
                end_ms: offset + u.offsets.to,
                text: u.text.trim().into(),
                channel: channel.map(str::to_owned),
            })
            .collect(),
    ))
}
pub(super) async fn transcribe(s: &MeetingsApp, m: &mut Meeting) -> Result<()> {
    m.phase = Phase::Downloading;
    s.save(m)?;
    let scribe = Scribe::saved()?;
    let mut local = if scribe.is_none() {
        Some(model(&s.model_dir).await?)
    } else {
        None
    };
    m.phase = Phase::Transcribing;
    s.save(m)?;
    let start = std::time::Instant::now();
    let folder = s.folder(m.id);
    let import = folder.join("import.wav");
    let mut segments = vec![];
    if import.exists() {
        m.duration_ms = wav_duration(&fs::read(&import)?)?;
        segments = run(s, m, &mut local, &import, None, 0, scribe.as_ref()).await?;
    } else {
        let sessions = OwnerSessions::open_existing(&s.chat.state, "desktop")?;
        let dir = sessions.open_prepared(&m.id.to_string())?;
        let artifacts = RecordingArtifacts::open_finished(dir.path())?;
        m.duration_ms = artifacts.elapsed().as_millis() as u64;
        let wav = folder.join("part.wav");
        let mut offset = 0;
        for part in artifacts.files.chunk_by(|a, b| a.part == b.part) {
            for file in part.iter().filter(|f| f.frames > 0) {
                let pcm = RecordingPcm::open(std::slice::from_ref(&file.path))
                    .map_err(|_| Failure("could not read capture"))?;
                // Bound memory for long meetings and retain sample-exact timestamps.
                for frame in (0..pcm.total_samples()).step_by(16000 * 300) {
                    let samples = pcm
                        .read(frame, (pcm.total_samples() - frame).min(16000 * 300))
                        .map_err(|_| Failure("invalid audio part"))?;
                    fs::write(
                        &wav,
                        encode_wav(&samples).map_err(|_| Failure("could not convert PCM"))?,
                    )?;
                    let channel = match file.channel {
                        Channel::Microphone => "mic",
                        Channel::SystemAudio => "system",
                    };
                    let result = run(
                        s,
                        m,
                        &mut local,
                        &wav,
                        Some(channel),
                        offset + (frame / 16) as i64,
                        scribe.as_ref(),
                    )
                    .await;
                    fs::remove_file(&wav)?;
                    segments.extend(result?);
                }
            }
            offset += part.iter().map(|f| f.frames).max().unwrap_or(0) as i64 / 16;
        }
        segments.sort_by_key(|s| s.start_ms);
    }
    if segments.is_empty() {
        return Err(Failure("no speech recognized"));
    }
    m.segments = segments;
    m.transcription_ms = start.elapsed().as_millis() as u64;
    s.save(m)
}

async fn recognize(
    s: &MeetingsApp,
    model: &FsPath,
    audio: &FsPath,
    prefix: &FsPath,
) -> Result<Whisper> {
    let cli = s
        .chat
        .binary
        .parent()
        .and_then(FsPath::parent)
        .ok_or(Failure("missing speech engine"))?
        .join("whisper/whisper-cli");
    let status = Command::new(cli)
        .kill_on_drop(true)
        .args(["-m"])
        .arg(model)
        .arg("-f")
        .arg(audio)
        .args(["-l", "auto", "-oj", "-of"])
        .arg(prefix)
        .args(["-mc", "0", "-nth", "0.6"])
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .await?;
    if !status.success() {
        return Err(Failure("local speech engine failed"));
    }
    let output = prefix.with_extension("json");
    let result = read::<Whisper>(&output);
    fs::remove_file(output)?;
    result
}

// Taking the worker out of its slot while writing/reading is deliberate: a
// cancelled request drops the pipes and child instead of reusing a partial reply.
// Live capture captions reuse this decoder through its own slot (meetings/live.rs).
pub(super) struct TalkDecoder {
    child: tokio::process::Child,
    input: tokio::process::ChildStdin,
    output: tokio::io::Lines<tokio::io::BufReader<tokio::process::ChildStdout>>,
}

impl TalkDecoder {
    pub(super) async fn acquire(s: &MeetingsApp, cached: Option<Self>) -> Result<Self> {
        use tokio::io::AsyncBufReadExt;
        if let Some(mut worker) = cached
            && worker.child.try_wait()?.is_none()
        {
            return Ok(worker);
        }
        let exe = s
            .chat
            .binary
            .parent()
            .and_then(FsPath::parent)
            .ok_or(Failure("missing speech engine"))?
            .join("whisper/talk-decoder");
        let mut child = Command::new(exe)
            .arg(model(&s.model_dir).await?)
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
    let exe = s
        .chat
        .binary
        .parent()
        .and_then(FsPath::parent)
        .is_some_and(|dir| dir.join("whisper/talk-decoder").is_file());
    exe && s
        .model_dir
        .join("large-v3-turbo-q5_0.bin")
        .metadata()
        .is_ok_and(|meta| meta.len() == MODEL_BYTES)
}

pub(super) async fn prepare(State(s): State<MeetingsApp>) -> Result<Json<bool>> {
    let mut slot = s.talk_worker.lock().await;
    *slot = Some(TalkDecoder::acquire(&s, slot.take()).await?);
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
    let mut worker = TalkDecoder::acquire(&s, slot.take()).await?;
    let result = match worker.transcribe(pcm).await {
        Ok(result) => result,
        Err(_) => {
            // The idle expiry can win the race between try_wait and write.
            // Decoding local PCM has no externally visible side effects.
            drop(worker);
            worker = TalkDecoder::acquire(&s, None).await?;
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

    /// With a Scribe key, a chunk Scribe cannot transcribe still gets the
    /// local model, fetched then and kept for later chunks. No network: the
    /// Scribe endpoint is a closed local port, the model is already on disk,
    /// and the speech engine is a stub.
    #[tokio::test]
    async fn failed_scribe_chunk_falls_back_to_the_local_model() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let state = dir.path().join("state");
        fs::create_dir_all(&state).unwrap();
        let s = super::super::tests::service_with(
            &state,
            super::super::share::Share::new(Arc::new(super::super::share::Offline)),
        );
        let m = super::super::tests::fixture(&s);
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
        let port = std::net::TcpListener::bind("127.0.0.1:0")
            .unwrap()
            .local_addr()
            .unwrap()
            .port();
        let scribe = Scribe::new(
            "synthetic-key".into(),
            format!("http://127.0.0.1:{port}/v1/speech-to-text"),
        )
        .unwrap();
        let audio = s.folder(m.id).join("chunk.wav");
        fs::write(&audio, encode_wav(&[0; 1600]).unwrap()).unwrap();

        let mut local = None;
        let segments = run(
            &s,
            &m,
            &mut local,
            &audio,
            Some("mic"),
            300_000,
            Some(&scribe),
        )
        .await
        .unwrap();
        assert_eq!(
            (
                segments[0].start_ms,
                segments[0].end_ms,
                segments[0].text.as_str()
            ),
            (300_000, 300_900, "local words")
        );
        assert_eq!(
            local.as_deref(),
            Some(s.model_dir.join("large-v3-turbo-q5_0.bin").as_path())
        );
        let again = run(&s, &m, &mut local, &audio, None, 0, Some(&scribe))
            .await
            .unwrap();
        assert_eq!(again[0].text, "local words");
    }
}
