use super::*;
use arca_audio::{
    Channel, OwnerSessions, RecordingArtifacts,
    transcribe::{DecoderAudio, RecordingPcm, encode_wav},
};
use language::Audio as _;
use reqwest::multipart;
use sha2::{Digest, Sha256};
use tokio::process::Command;

pub(super) mod ahead;
mod nano;
pub(super) mod prefetch;
mod resources;
use nano::Engine;
pub(super) const MODEL_BYTES: u64 = 574041195;
#[cfg(not(test))]
const URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-large-v3-turbo-q5_0.bin?download=true";
#[cfg(not(test))]
const HASH: &str = "394221709cd5ad1f40c46e6031ca61bce88931e6e088c188294c6d5a55ffa7e2";

/// One lock for all speech models, so that two requests never write the same file.
async fn lock(dir: &FsPath) -> Result<fs::File> {
    fs::create_dir_all(dir)?;
    let lock = fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(dir.join("model.lock"))?;
    Ok(tokio::task::spawn_blocking(move || {
        lock.lock()?;
        Ok::<_, std::io::Error>(lock)
    })
    .await
    .map_err(|_| Failure("model lock failed"))??)
}

async fn model(dir: &FsPath, start: impl FnOnce() -> Result<()>) -> Result<PathBuf> {
    let path = dir.join("large-v3-turbo-q5_0.bin");
    let installed = || fs::metadata(&path).is_ok_and(|m| m.len() == MODEL_BYTES);
    // An installed model never waits for the download of another one.
    if installed() {
        return Ok(path);
    }
    start()?;
    let lock = lock(dir).await?;
    if installed() {
        return Ok(path);
    }
    #[cfg(test)]
    {
        drop(lock);
        Err(Failure("missing synthetic speech model"))
    }
    #[cfg(not(test))]
    {
        let tmp = dir.join("download.part");
        fetch_verified(URL, &tmp, MODEL_BYTES, HASH, &[], &lock).await?;
        fs::rename(tmp, &path)?;
        Ok(path)
    }
}

#[cfg(not(test))]
async fn fetch(
    url: &str,
    path: &FsPath,
    bytes: u64,
    limits: &[&str],
    resume: bool,
    lock: &fs::File,
) -> Result<()> {
    let mut command = Command::new("/usr/bin/curl");
    if resume {
        command.args(["--continue-at", "-"]);
    }
    let lock = lock.try_clone()?;
    let mut child = command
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
            "--connect-timeout",
            "20",
            "--max-time",
            "1800",
        ])
        .args(limits)
        .arg("--max-filesize")
        .arg(bytes.to_string())
        .arg("--output")
        .arg(path)
        .arg(url)
        .spawn()?;
    // Keep the file lock until curl has exited, even if the caller cancels the transfer.
    let (waiting, mut cancelled) = tokio::sync::oneshot::channel::<()>();
    let task = tokio::spawn(async move {
        let _lock = lock;
        tokio::select! {
            result = child.wait() => result,
            _ = &mut cancelled => {
                child.kill().await?;
                Err(std::io::Error::from(std::io::ErrorKind::Interrupted))
            }
        }
    });
    let output = task
        .await
        .map_err(|_| Failure("speech model download failed"))??;
    drop(waiting);
    match output.code() {
        Some(0) => {}
        Some(33 | 36) => return Err(NO_RANGE),
        _ => return Err(Failure("speech model download failed")),
    }
    Ok(())
}

/// Tests never use the network. They put what should arrive in a `served` folder beside the models.
#[cfg(test)]
async fn fetch(
    url: &str,
    path: &FsPath,
    _bytes: u64,
    _limits: &[&str],
    resume: bool,
    _lock: &fs::File,
) -> Result<()> {
    use std::io::{Seek, SeekFrom};
    let name = url.rsplit('/').next().unwrap();
    let served = path
        .ancestors()
        .map(|dir| dir.join("served").join(name))
        .find(|file| file.is_file())
        .ok_or(Failure("missing synthetic speech model"))?;
    if resume {
        let mut source = fs::File::open(served)?;
        let mut partial = fs::OpenOptions::new().append(true).open(path)?;
        source.seek(SeekFrom::Start(partial.metadata()?.len()))?;
        std::io::copy(&mut source, &mut partial)?;
    } else {
        fs::copy(served, path)?;
    }
    Ok(())
}

const NO_RANGE: Failure = Failure("server does not resume this model download");

async fn fetch_verified(
    url: &str,
    path: &FsPath,
    bytes: u64,
    hash: &'static str,
    limits: &[&str],
    lock: &fs::File,
) -> Result<()> {
    let mut existing = path.metadata().map_or(0, |m| m.len());
    if existing == bytes && verify(path, bytes, hash).await.is_ok() {
        return Ok(());
    }
    if existing >= bytes {
        fs::remove_file(path)?;
        existing = 0;
    }
    let dir = path.parent().ok_or(Failure("missing model folder"))?;
    resources::check_space(dir, bytes - existing)?;
    match fetch(url, path, bytes, limits, existing > 0, lock).await {
        Err(e) if e.0 == NO_RANGE.0 && existing > 0 => {
            resources::check_space(dir, bytes - existing)?;
            fs::remove_file(path)?;
            fetch(url, path, bytes, limits, false, lock).await?;
        }
        outcome => outcome?,
    }
    if let Err(e) = verify(path, bytes, hash).await {
        // A short partial transfer can resume. A complete but corrupt file cannot.
        if path.metadata().is_ok_and(|m| m.len() >= bytes) {
            fs::remove_file(path)?;
        }
        return Err(e);
    }
    Ok(())
}

async fn verify(path: &FsPath, bytes: u64, sha256: &'static str) -> Result<()> {
    let path = path.to_owned();
    tokio::task::spawn_blocking(move || {
        let mut file = fs::File::open(path)?;
        let mut hash = Sha256::new();
        if std::io::copy(&mut file, &mut hash)? != bytes
            || format!("{:x}", hash.finalize()) != sha256
        {
            return Err(Failure("speech model checksum mismatch"));
        }
        Ok(())
    })
    .await
    .map_err(|_| Failure("speech model verification failed"))?
}

/// Bytes so far and in total of the speech model that is being downloaded.
pub(super) fn progress(dir: &FsPath) -> (u64, u64) {
    let whisper = whisper_progress(dir);
    if whisper.0 > 0 {
        whisper
    } else {
        nano::downloading(dir).unwrap_or(whisper)
    }
}
fn whisper_progress(dir: &FsPath) -> (u64, u64) {
    let done = fs::metadata(dir.join("download.part")).map_or(0, |m| m.len());
    (done.min(MODEL_BYTES), MODEL_BYTES)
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

/// Without a voice on each word, a sentence end is the only hint that someone else may speak next.
fn ends_sentence(text: &str) -> bool {
    text.trim_end_matches(['"', '\'', '”', '’', '」', '』', ')', ']'])
        .ends_with(['.', '!', '?', '。', '！', '？', '…'])
}

fn scribe_segments(r: ScribeResponse, channel: Option<&str>, offset: i64) -> Vec<Segment> {
    let mut out = Vec::<Segment>::new();
    let mut speaker = None;
    let mut space = false;
    for w in r.words {
        // Scribe returns standalone spacing tokens, often of zero duration.
        if w.text.trim().is_empty() {
            space |= !w.text.is_empty();
            continue;
        }
        if w.start < 0. || w.end <= w.start || !w.end.is_finite() || !w.start.is_finite() {
            space = false;
            continue;
        }
        let start = offset + (w.start * 1000.0) as i64;
        let end = offset + (w.end * 1000.0) as i64;
        if speaker == w.speaker_id
            && let Some(seg) = out.last_mut()
            && (0..1200).contains(&(start - seg.end_ms))
            && end - seg.start_ms <= 15_000
            && (speaker.is_some() || !ends_sentence(&seg.text))
        {
            if space || w.text.starts_with(char::is_whitespace) {
                seg.text.push(' ');
            }
            seg.end_ms = end;
            seg.text.push_str(w.text.trim());
        } else {
            speaker = w.speaker_id;
            out.push(Segment {
                start_ms: start,
                end_ms: end,
                text: w.text.trim().into(),
                channel: channel.map(str::to_owned),
            });
        }
        space = false;
    }
    out
}
fn collapse_repeated_segments(input: Vec<Segment>) -> Vec<Segment> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < input.len() {
        let mut j = i + 1;
        while j < input.len()
            && input[j].text == input[i].text
            && input[j].channel == input[i].channel
            && input[j].start_ms - input[j - 1].end_ms <= 250
        {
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
    channel: Option<&'static str>,
    offset: i64,
}

/// What this Mac transcribes with: the model and the one language of the recording.
enum Local {
    Nano(nano::Nano),
    Whisper(WhisperLocal),
}

struct WhisperLocal {
    model: PathBuf,
    language: &'static str,
}

/// One continuous stretch of one channel, offset in samples on the recording clock.
struct Track<'a> {
    channel: Option<&'static str>,
    offset: u64,
    audio: Audio<'a>,
    path: Option<PathBuf>,
    has_reference: bool,
}

enum Audio<'a> {
    Imported(ImportedPcm<'a>),
    Captured(RecordingPcm),
}

impl language::Audio for Audio<'_> {
    fn samples(&self) -> u64 {
        match self {
            Self::Imported(pcm) => pcm.samples(),
            Self::Captured(pcm) => pcm.total_samples(),
        }
    }
    fn read(&self, start: u64, count: u64) -> Result<Vec<i16>> {
        match self {
            Self::Imported(pcm) => pcm.read(start, count),
            Self::Captured(pcm) => language::Audio::read(pcm, start, count),
        }
    }
}

impl Audio<'_> {
    async fn decoder_audio(&self, start: u64, count: u64, local: bool) -> Result<DecoderAudio> {
        match self {
            Self::Captured(pcm) => read_capture(pcm, start, count, local).await,
            Self::Imported(pcm) => Ok(DecoderAudio {
                samples: pcm.read(start, count)?,
                reduced_playback: false,
                playback_rms: Vec::new(),
            }),
        }
    }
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
    recording: bool,
    client: Option<Scribe>,
    local: Option<Local>,
    ahead: ahead::Cache,
}

impl Transcriber<'_> {
    /// Every track in bounded chunks, with sample-exact timestamps. Keep any
    /// successful chunks and name the gaps if local transcription still fails.
    async fn every_part(&mut self, m: &mut Meeting) -> Result<(Vec<Segment>, Vec<Gap>)> {
        let work = language::workspace(self.s)?;
        let wav = work.path().join("part.wav");
        let mut segments = vec![];
        let mut missing = vec![];
        let mut failed = None;
        let requested = nano::requested_language(self.s);
        for track in self.tracks {
            let mut start = 0;
            if self.client.is_none()
                && let Some(path) = &track.path
                && nano::Nano::installed(self.s, requested).await.is_some()
            {
                for (at, count, rows) in self.ahead.take(
                    path,
                    track.offset,
                    self.local.as_ref(),
                    requested,
                    track.has_reference,
                ) {
                    if at != start || at + count > track.audio.samples() {
                        break;
                    }
                    if !rows.is_empty() {
                        m.language = requested.map(str::to_owned);
                    }
                    start += count;
                    segments.extend(rows);
                }
            }
            while start < track.audio.samples() {
                let mut count = (track.audio.samples() - start).min(CHUNK_SAMPLES as u64);
                let chunk = Chunk {
                    audio: &wav,
                    channel: track.channel,
                    offset: ((track.offset + start) / 16) as i64,
                };
                match self.part(m, track, start, &mut count, &chunk).await {
                    Ok(found) => segments.extend(found),
                    Err(e) => {
                        eprintln!(
                            "Arca meetings: {} has a part without a transcript at {} ms ({})",
                            m.id, chunk.offset, e.0
                        );
                        missing.push(Gap::new(chunk.offset, count, chunk.channel));
                        failed = Some(e);
                    }
                }
                start += count;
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
        count: &mut u64,
        chunk: &Chunk<'_>,
    ) -> Result<Vec<Segment>> {
        if let Some(speech) = &self.client
            && let Ok(raw) = track.audio.decoder_audio(start, *count, false).await
        {
            let samples = &raw.samples;
            if !language::audible(&language::levels(samples), 0, i64::MAX) {
                return Ok(vec![]);
            }
            fs::write(
                chunk.audio,
                encode_wav(samples).map_err(|_| Failure("could not convert PCM"))?,
            )?;
            let (s, approval) = (self.s, self.approval);
            match speech.recognize(s, m.id, approval, chunk).await {
                Ok(Some(mut rows)) if !rows.is_empty() => {
                    scribe::record(s, approval, "completed");
                    scribe::Processing::ElevenLabs.record(m, s)?;
                    align_speech(&mut rows, samples, chunk.offset);
                    return Ok(rows);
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
        // A rejected upload was prepared from raw audio. Read this part again on
        // the local path and advance by exactly what the local decoder consumed.
        let (audio, len) = chunk_audio(
            track,
            start,
            *count,
            start + *count < track.audio.samples(),
            true,
        )
        .await?;
        *count = len;
        let levels = language::levels(&audio.samples);
        if !language::audible(&levels, 0, i64::MAX) {
            return Ok(vec![]);
        }
        scribe::Processing::Local.record(m, self.s)?;
        if self.local.is_none() {
            self.local = Some(self.prepare_local(m).await?);
        }
        self.transcribe_chunk(m, chunk, audio, &levels).await
    }

    async fn prepare_local(&self, m: &mut Meeting) -> Result<Local> {
        let s = self.s;
        let requested = nano::requested_language(s);
        let nano = if let Some(nano) = nano::Nano::installed(s, requested).await {
            Some(nano)
        } else if let Some(model) = installed_model(s) {
            prefetch::Prefetch::warm(s, false);
            return Ok(Local::Whisper(self.whisper_local(m, model).await?));
        } else if let Some(helper) = nano::helper(s, requested).await {
            let result = prefetch::Prefetch::download(
                s,
                self.recording,
                requested,
                nano::BYTES,
                nano::install_model(&s.model_dir, nano::FOREGROUND_SPEED, || {
                    start_download(s, m)
                }),
            )
            .await;
            finish_download(s, m)?;
            match result {
                Ok(model) => Some(nano::Nano::new(helper, model, requested)),
                Err(e) => {
                    eprintln!("Arca meetings: using Whisper ({})", e.0);
                    None
                }
            }
        } else {
            None
        };
        if let Some(nano) = nano {
            m.language = requested.map(str::to_owned);
            s.save(m)?;
            Ok(Local::Nano(nano))
        } else {
            let model = take_over(s, m, self.recording).await?;
            Ok(Local::Whisper(self.whisper_local(m, model).await?))
        }
    }

    /// Settle Whisper's language once for all remaining parts.
    async fn whisper_local(&self, m: &mut Meeting, model: PathBuf) -> Result<WhisperLocal> {
        let audio: Vec<&dyn language::Audio> = self
            .tracks
            .iter()
            .map(|track| &track.audio as &dyn language::Audio)
            .collect();
        let language = language::choose(self.s, &model, &audio).await;
        m.language = Some(language.to_owned());
        self.s.save(m)?;
        Ok(WhisperLocal { model, language })
    }
}

async fn chunk_audio(
    track: &Track<'_>,
    start: u64,
    count: u64,
    more: bool,
    reduce_playback: bool,
) -> Result<(DecoderAudio, u64)> {
    let mut audio = match track
        .audio
        .decoder_audio(start, count, reduce_playback)
        .await
    {
        Ok(audio) => audio,
        Err(_) => {
            track
                .audio
                .decoder_audio(start, count, reduce_playback)
                .await?
        }
    };
    let len = chunk_length(&audio.samples, true, more);
    audio.samples.truncate(len);
    Ok((audio, len as u64))
}

fn channel_name(channel: Channel) -> &'static str {
    match channel {
        Channel::Microphone => "mic",
        Channel::SystemAudio => "system",
    }
}

fn spoken_segments(result: Whisper, chunk: &Chunk<'_>, levels: &[f32]) -> Vec<Segment> {
    let said = result.transcription.into_iter();
    said
        // Whisper also writes captions over silence, such as "Thank you.".
        .filter(|u| levels.is_empty() || language::audible(levels, u.offsets.from, u.offsets.to))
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

const FRAME: usize = 160; // 10 ms of mono PCM at 16 kHz.

fn pauses(samples: &[i16], gap: impl FnMut(usize, usize)) {
    // Ignore an isolated click. One loud 10ms frame must not turn a
    // sustained quiet voice into a pause in either live or saved captions.
    let frames = samples.as_chunks::<FRAME>().0;
    let (mut peak, mut second) = (0, 0);
    for frame in frames {
        let level = frame
            .iter()
            .map(|s| s.unsigned_abs())
            .max()
            .unwrap_or_default();
        second = second.max(peak.min(level));
        peak = peak.max(level);
    }
    gaps(samples, (second / 40).min(56), gap);
}

fn gaps(samples: &[i16], quiet: u16, mut gap: impl FnMut(usize, usize)) {
    let mut last = 0;
    for (i, frame) in samples.as_chunks::<FRAME>().0.iter().enumerate() {
        if frame.iter().any(|s| s.unsigned_abs() > quiet) {
            if last > 0 && i >= last + 16 {
                gap(last * FRAME, i * FRAME);
            }
            last = i + 1;
        }
    }
}

pub(super) fn speech_boundary(samples: &[i16]) -> usize {
    let mut cut = samples.len();
    pauses(samples, |start, end| {
        // A pause can begin before the search window and end inside it.
        // Keep each side of the cut at least 80 ms away from speech.
        let start = start.max(samples.len() * 2 / 3);
        if end >= start + 16 * FRAME {
            cut = (start + end) / (2 * FRAME) * FRAME;
        }
    });
    cut
}

// Keep provider request sizes and the final chunk unchanged. Only look
// back four seconds at local five-minute boundaries, never overlap audio.
fn chunk_length(samples: &[i16], local: bool, more: bool) -> usize {
    if !local || !more {
        return samples.len();
    }
    let start = samples.len().saturating_sub(12 * 16_000);
    start + speech_boundary(&samples[start..])
}

fn split_introductions(rows: &mut Vec<Segment>, samples: &[i16], offset: i64) {
    for i in (0..rows.len()).rev() {
        let row = &rows[i];
        let Some(pos) = notes::identity::intro_boundary(&row.text) else {
            continue;
        };
        let start = (row.start_ms - offset).max(0) as usize * 16;
        let end = (row.end_ms - offset).max(0) as usize * 16;
        let Some(span) = samples.get(start..end) else {
            continue;
        };
        // Approximate text speed only locates a candidate. Require an
        // actual pause and enough speech on each side to embed both turns.
        let expected = span.len() * row.text[..pos].chars().count() / row.text.chars().count();
        let mut best = None;
        pauses(span, |a, b| {
            let mid = (a + b) / 2;
            let distance = expected.abs_diff(mid);
            if a >= 16 * 600
                && span.len() - b >= 16 * 600
                && distance <= 16 * 620
                && best.is_none_or(|(d, _)| distance < d)
            {
                best = Some((distance, mid));
            }
        });
        let Some((_, mid)) = best else { continue };
        let time = row.start_ms + (mid / 16) as i64;
        let next = Segment {
            start_ms: time,
            end_ms: row.end_ms,
            channel: row.channel.clone(),
            text: row.text[pos..].trim_start().into(),
        };
        rows[i].text.truncate(pos);
        rows[i].end_ms = time;
        rows.insert(i + 1, next);
    }
}

/// Whisper can date a turn at the start of a 30s window even when the
/// track was silent for most of it. Trim quiet edges before interleaving
/// tracks. Only drop digital silence, never a very quiet recording.
pub(super) fn align_speech(segments: &mut Vec<Segment>, samples: &[i16], offset: i64) {
    align(segments, samples, offset, false);
}

fn align(segments: &mut Vec<Segment>, samples: &[i16], offset: i64, recorded: bool) {
    let length = samples.len() as i64 / 16;
    let pcm = |a: i64, b: i64| &samples[a as usize * 16..b as usize * 16];
    let relative = |time: i64| (time - offset).clamp(0, length);
    let mut bounds: Vec<_> = segments
        .iter()
        .map(|s| {
            let (a, b) = (relative(s.start_ms), relative(s.end_ms));
            (a < b && pcm(a, b).iter().any(|&v| v != 0)).then_some((a, b))
        })
        .collect();
    // Consecutive timestamps may all miss the same speech. Recover them
    // together, bounded by the next and previous reliable timestamps.
    let mut i = 0;
    let mut last = 0;
    while i < bounds.len() {
        if let Some((_, end)) = bounds[i] {
            last = last.max(end);
            i += 1;
            continue;
        }
        let from = i;
        while i < bounds.len() && bounds[i].is_none() {
            i += 1;
        }
        let next = bounds.get(i).copied().flatten().map_or(length, |b| b.0);
        if last >= next {
            continue;
        }
        let mut start = last;
        if recorded && pcm((last - 10).max(0), last).iter().any(|&v| v != 0) {
            // A turn can end inside a sound. Recover from a separate stretch
            // of audio, after the first silent frame, without reusing its tail.
            let tail = pcm(last, next);
            let claimed = tail
                .chunks(FRAME)
                .take_while(|frame| frame.iter().any(|&v| v != 0))
                .count();
            start = (last + (claimed * FRAME / 16) as i64).min(next);
        }
        if !pcm(start, next).iter().any(|&v| v != 0) {
            continue;
        }
        let mut cuts = Vec::new();
        if i - from > 1 {
            gaps(pcm(start, next), 0, |a, b| {
                cuts.push(start + ((a + b) / 32) as i64);
            });
        }
        if cuts.len() == i - from - 1 {
            for (bound, end) in bounds[from..i]
                .iter_mut()
                .zip(cuts.into_iter().chain([next]))
            {
                *bound = Some((start, end));
                start = end;
            }
        } else {
            // The signal cannot justify separate timestamps. Keep distinct
            // words on the one observed span, without fabricating a split.
            bounds[from] = Some((start, next));
            let rows = &mut segments[from..i];
            let mut text = String::new();
            for (n, row) in rows.iter().enumerate() {
                if n > 0 && row.text == rows[n - 1].text {
                    continue;
                }
                if !text.is_empty() {
                    text.push(' ');
                }
                text.push_str(&row.text);
            }
            rows[0].text = text;
        }
    }
    let mut bounds = bounds.into_iter();
    segments.retain_mut(|seg| {
        let Some((start, end)) = bounds.next().flatten() else {
            return false;
        };
        let pcm = pcm(start, end);
        // Keep 100ms on each side for soft consonants. Cap the trimming
        // threshold below -55 dBFS, relative to this utterance's own peak.
        let peak = pcm.iter().map(|v| v.unsigned_abs()).max().unwrap_or(0);
        let active = |v: &i16| v.unsigned_abs() > (peak / 48).min(56);
        let first = pcm.iter().position(active).unwrap_or(0) as i64 / 16;
        let last = pcm.iter().rposition(active).unwrap_or(pcm.len() - 1) as i64 / 16;
        seg.start_ms = offset + start + (first - 100).max(0);
        seg.end_ms = offset + (start + last + 101).min(end);
        true
    });
}

/// Whisper can start a row at the previous window, well before the first
/// words. Require a sustained rise above room tone. A high relative gate
/// is only justified where we actually subtracted playback from this mic.
fn trim_mic_edges(rows: &mut [Segment], samples: &[i16], offset: i64, playback: &[f32]) {
    for row in rows {
        let start = row.start_ms - offset;
        let end = row.end_ms - offset;
        if start < 0 || end - start < 3_000 || end > samples.len() as i64 / 16 {
            continue;
        }
        let audio = &samples[start as usize * 16..end as usize * 16];
        let levels: Vec<_> = audio
            .as_chunks::<FRAME>()
            .0
            .iter()
            .map(|f| rms(f))
            .collect();
        let mut ranked = levels.clone();
        ranked.sort_unstable_by(f32::total_cmp);
        // Cancelled intervals can be digital silence. Estimate the room
        // floor from the remaining audio, never the zero padding.
        let audible = &ranked[ranked.partition_point(|&v| v == 0.)..];
        let Some(&floor) = audible.get(audible.len() / 10) else {
            continue;
        };
        let peak = ranked[levels.len() * 95 / 100];
        if peak < 15. || peak < floor * 2.5 {
            continue;
        }
        // A small local reply can precede a nearby speaker in the same
        // row. Don't trim it merely because another voice is much louder.
        let quiet = (floor * 1.5).clamp(5., 40.);
        let active = |i: usize, window: &[f32]| {
            let frame = start as usize / 10 + i;
            // Allow a quarter second for filter convergence and decay.
            let echo = playback
                .get(frame.saturating_sub(25)..)
                .is_some_and(|p| p.iter().take(window.len() + 50).any(|&v| v > quiet));
            let gate = if echo {
                (peak / 8.).clamp(quiet, 400.)
            } else {
                quiet
            };
            window.iter().map(|v| v.min(gate * 3.)).sum::<f32>() > gate * window.len() as f32
        };
        let mut voiced = levels
            .windows(25)
            .enumerate()
            .filter(|(i, w)| active(*i, w))
            .map(|(i, _)| i as i64);
        let Some(first) = voiced.next() else { continue };
        let last = voiced.next_back().unwrap_or(first);
        if last - first < 12 {
            continue;
        }
        // Account for the sliding window and retain soft consonants.
        let a = (first + 12) * 10 - 200;
        let b = (last + 12) * 10 + 210;
        if a >= 1000 {
            row.start_ms += a;
        }
        if end - start - b >= 1000 {
            row.end_ms = offset + start + b;
        }
    }
}

/// Capture reads can involve several minutes of echo cancellation. Keep the
/// file I/O and transforms off the runtime that serves the recording controls.
pub(super) async fn read_capture(
    pcm: &RecordingPcm,
    frame: u64,
    len: u64,
    local: bool,
) -> Result<DecoderAudio> {
    let pcm = pcm.clone();
    tokio::task::spawn_blocking(move || {
        if local {
            pcm.read_for_decoder(frame, len)
        } else {
            pcm.read(frame, len).map(|samples| DecoderAudio {
                samples,
                reduced_playback: false,
                playback_rms: Vec::new(),
            })
        }
    })
    .await
    .map_err(|_| Failure("capture reader failed"))?
    .map_err(|_| Failure("invalid audio part"))
}

/// Whisper decodes 30-second windows. A remote audio track can spend
/// most of a window at exact zero while someone at the microphone talks.
/// Shorten only that digital silence in the local decoder input. Keep both
/// sides of each pause, and map times back before aligning either track.
struct SpeechTrack {
    pcm: Vec<i16>,
    // Compact time and cumulative removed duration, both in milliseconds.
    cuts: Vec<(i64, i64)>,
}

impl SpeechTrack {
    fn shorten(samples: &[i16]) -> Option<Self> {
        // Internal gaps separate replies that can straddle a turn on
        // the other track. Retain enough context to decode them separately.
        const BETWEEN: usize = 125; // 1.25 seconds on each side.
        const EDGE: usize = 55; // 550 ms before/after speech.
        let frames = samples.as_chunks::<FRAME>().0;
        let mut pcm = Vec::new();
        let mut cuts = Vec::new();
        let (mut copied, mut last) = (0, 0);
        for i in frames
            .iter()
            .enumerate()
            .filter_map(|(i, frame)| frame.iter().any(|&x| x != 0).then_some(i))
            .chain(std::iter::once(frames.len()))
        {
            let (left, right) = if last == 0 {
                (0, EDGE)
            } else if i == frames.len() {
                (EDGE, 0)
            } else {
                (BETWEEN, BETWEEN)
            };
            if i - last >= (left + right + 10).max(120) {
                let from = (last + left) * FRAME;
                pcm.extend_from_slice(&samples[copied..from]);
                copied = (i - right) * FRAME;
                cuts.push(((pcm.len() / 16) as i64, ((copied - pcm.len()) / 16) as i64));
            }
            last = i + 1;
        }
        if cuts.is_empty() {
            return None;
        }
        pcm.extend_from_slice(&samples[copied..]);
        Some(Self { pcm, cuts })
    }

    fn original(&self, time: i64, offset: i64) -> i64 {
        let n = self.cuts.partition_point(|(at, _)| offset + at <= time);
        if n == 0 {
            time
        } else {
            time + self.cuts[n - 1].1
        }
    }

    fn restore(&self, rows: &mut [Segment], offset: i64) {
        for row in rows {
            row.start_ms = self.original(row.start_ms, offset);
            // The end is exclusive. If the next millisecond begins after
            // a cut, the preceding turn still ends before the pause.
            row.end_ms = self.original(row.end_ms - 1, offset) + 1;
        }
    }
}

/// Balance distant and close voices for a long, local microphone decode.
/// Work on an ASR-only copy. Alignment, pause detection and speaker vectors
/// need the original clock and amplitude. All levels are RMS in PCM16 units.
fn level_microphone(input: &[i16]) -> Option<Vec<i16>> {
    if input.len() < 20 * 16_000 {
        return None;
    }
    let levels: Vec<_> = input.chunks(FRAME).map(rms).collect();
    let mut ranked: Vec<_> = levels.iter().copied().filter(|&v| v > 0.).collect();
    if ranked.len() < 1000 {
        return None;
    }
    ranked.sort_unstable_by(f32::total_cmp);
    let floor = ranked[ranked.len() / 10];
    let loud = ranked[ranked.len() * 99 / 100];
    if !(4.0..=50.0).contains(&floor) || loud < (40. * floor).max(1500.) {
        return None;
    }
    // Look for several seconds of sustained soft speech clear of loud
    // syllables. A brief dip between words or a single click is insufficient.
    let mut keep = vec![false; levels.len()];
    let mut soft = 0;
    let quiet = floor * 1.45;
    for (i, window) in levels.windows(8).enumerate() {
        let mid = i + 4;
        if window.iter().map(|v| v.min(quiet * 2.)).sum::<f32>() <= quiet * 8. {
            continue;
        }
        keep[mid.saturating_sub(25)..(mid + 26).min(levels.len())].fill(true);
        let nearby = &levels[mid.saturating_sub(60)..(mid + 61).min(levels.len())];
        if nearby.iter().all(|&v| v < 250.) {
            soft += 1;
        }
    }
    // In ordinary speech the quiet tails are short compared with the
    // loud syllables. Only level a substantial second range of speech.
    let strong = levels.iter().filter(|&&v| v >= 250.).count();
    if soft < 150.max(levels.len() / 16) || soft * 2 < strong {
        return None;
    }
    // Two second-order sections of a 110 Hz Butterworth high-pass at 16 kHz.
    // Suppress table rumble before applying gain. Ease into changes and
    // retain low-level audio in gaps rather than declaring it silence.
    let mut filtered = Vec::with_capacity(input.len());
    let mut state = [[0f64; 2]; 2];
    for (i, &x) in input.iter().enumerate() {
        let mut v = f64::from(x) * if keep[i / FRAME] { 1. } else { 0.25 };
        for (s, (b, a1, a2)) in state.iter_mut().zip([
            (0.9451188328417796, -1.921474553307865, 0.9232686571131242),
            (1., -1.965650765524801, 0.9674861171885364),
        ]) {
            let y = b * v + s[0];
            s[0] = s[1] - 2. * b * v - a1 * y;
            s[1] = b * v - a2 * y;
            v = y;
        }
        filtered.push(v as f32);
    }
    let levels: Vec<_> = filtered
        .chunks(FRAME)
        .map(|f| (f.iter().map(|v| v * v).sum::<f32>() / f.len() as f32).sqrt())
        .collect();
    let gains: Vec<_> = (0..levels.len())
        .map(|i| {
            let nearby = &levels[i.saturating_sub(30)..(i + 31).min(levels.len())];
            let peak = nearby.iter().copied().fold(1., f32::max);
            (1000. / peak).clamp(1., 8.)
        })
        .collect();
    let gain = |i: usize| {
        let around = &gains[i.saturating_sub(17)..(i + 18).min(gains.len())];
        around.iter().sum::<f32>() / around.len() as f32
    };
    let mut output = Vec::with_capacity(input.len());
    // RMS describes the center of a frame. Interpolate between centers.
    let mut from = gain(0);
    let (first, rest) = filtered.split_at(FRAME / 2);
    output.extend(first.iter().map(|v| (v * from).round() as i16));
    for (i, frame) in rest.chunks(FRAME).enumerate() {
        let to = gain((i + 1).min(gains.len() - 1));
        for (j, &v) in frame.iter().enumerate() {
            let scale = from + (to - from) * (j as f32 / FRAME as f32);
            output.push((v * scale).round() as i16);
        }
        from = to;
    }
    Some(output)
}

fn rms(frame: &[i16]) -> f32 {
    (frame.iter().map(|&v| f32::from(v).powi(2)).sum::<f32>() / frame.len() as f32).sqrt()
}

struct PreparedChunk {
    samples: Vec<i16>,
    sparse: Option<SpeechTrack>,
    playback_rms: Vec<f32>,
}

impl PreparedChunk {
    async fn new(chunk: &Chunk<'_>, capture: DecoderAudio) -> Result<Self> {
        let compact = chunk.channel.is_some();
        let mic = chunk.channel == Some("mic");
        // Only the owning task writes the temporary WAV, so cancellation cannot
        // recreate it after the workspace has been removed.
        let playback_rms = capture.playback_rms;
        let (samples, sparse, wav) = tokio::task::spawn_blocking(move || {
            let samples = capture.samples;
            let mut sparse = compact.then(|| SpeechTrack::shorten(&samples)).flatten();
            let input = sparse.as_ref().map_or(&samples, |track| &track.pcm);
            let leveled = if mic { level_microphone(input) } else { None };
            let wav = encode_wav(leveled.as_ref().unwrap_or(input))
                .map_err(|_| Failure("could not convert PCM"))?;
            // Only the time map is needed once the audio has been encoded.
            if let Some(track) = &mut sparse {
                track.pcm = Vec::new();
            }
            Ok::<_, Failure>((samples, sparse, wav))
        })
        .await
        .map_err(|_| Failure("audio preparation failed"))??;
        fs::write(chunk.audio, wav)?;
        Ok(Self {
            samples,
            sparse,
            playback_rms,
        })
    }

    fn finish(
        self,
        chunk: &Chunk<'_>,
        levels: &[f32],
        mut rows: Vec<Segment>,
        nano: bool,
    ) -> Vec<Segment> {
        let Self {
            samples, sparse, ..
        } = &self;
        let compact = chunk.channel.is_some();
        let mic = chunk.channel == Some("mic");
        if let Some(track) = sparse {
            track.restore(&mut rows, chunk.offset);
        }
        // Nano already returns timed words. Do not move a line from a quiet span
        // onto the tail of the preceding speech while aligning its timestamps.
        if nano {
            retain_audible(&mut rows, levels, chunk.offset);
        }
        split_introductions(&mut rows, samples, chunk.offset);
        align(&mut rows, samples, chunk.offset, compact);
        if mic {
            trim_mic_edges(&mut rows, samples, chunk.offset, &self.playback_rms);
        }
        if compact {
            retain_audible(&mut rows, levels, chunk.offset);
        }
        rows
    }
}

impl Transcriber<'_> {
    async fn transcribe_chunk(
        &mut self,
        m: &mut Meeting,
        chunk: &Chunk<'_>,
        capture: DecoderAudio,
        levels: &[f32],
    ) -> Result<Vec<Segment>> {
        let prepared = PreparedChunk::new(chunk, capture).await?;
        // Imported WAVs have no capture clock. Filter against their original levels.
        let decoder_levels = if chunk.channel.is_some() { &[] } else { levels };
        let (rows, nano) = self.decode(m, chunk, decoder_levels).await?;
        Ok(prepared.finish(chunk, levels, rows, nano))
    }

    async fn decode(
        &mut self,
        m: &mut Meeting,
        chunk: &Chunk<'_>,
        levels: &[f32],
    ) -> Result<(Vec<Segment>, bool)> {
        if let Some(Local::Nano(nano)) = &self.local {
            match nano.recognize(chunk.audio).await {
                Ok(words) => {
                    return Ok((scribe_segments(words, chunk.channel, chunk.offset), true));
                }
                Err(e) => eprintln!("Arca meetings: trying Whisper ({})", e.0),
            }
            let model = take_over(self.s, m, self.recording).await?;
            self.local = Some(Local::Whisper(self.whisper_local(m, model).await?));
        }
        let Some(Local::Whisper(local)) = &self.local else {
            return Err(Failure("no local speech engine"));
        };
        let result = match recognize(self.s, local, chunk.audio).await {
            Ok(result) => result,
            Err(_) => recognize(self.s, local, chunk.audio).await?,
        };
        Ok((
            collapse_repeated_segments(spoken_segments(result, chunk, levels)),
            false,
        ))
    }
}

fn retain_audible(rows: &mut Vec<Segment>, levels: &[f32], offset: i64) {
    rows.retain(|row| language::audible(levels, row.start_ms - offset, row.end_ms - offset));
}

/// Whisper for the rest of a recording. If it is not here yet, the recording shows its download.
async fn take_over(s: &MeetingsApp, m: &mut Meeting, recording: bool) -> Result<PathBuf> {
    if let Some(model) = installed_model(s) {
        return Ok(model);
    }
    let result = prefetch::Prefetch::download(
        s,
        recording,
        nano::requested_language(s),
        MODEL_BYTES,
        model(&s.model_dir, || start_download(s, m)),
    )
    .await;
    finish_download(s, m)?;
    result
}

fn start_download(s: &Meetings, m: &mut Meeting) -> Result<()> {
    m.phase = Phase::Downloading;
    s.save(m)
}

fn finish_download(s: &Meetings, m: &mut Meeting) -> Result<()> {
    if m.phase == Phase::Downloading {
        m.phase = Phase::Transcribing;
        s.save(m)?;
    }
    Ok(())
}

pub(super) async fn transcribe(
    s: &MeetingsApp,
    m: &mut Meeting,
    approval: &scribe::Approval,
    ahead: ahead::Cache,
) -> Result<()> {
    let client = if matches!(approval, scribe::Approval::Local) {
        None
    } else {
        Scribe::new(scribe::ENDPOINT.into()).ok()
    };
    transcribe_with_cache(s, m, approval, client, ahead).await
}

#[cfg(test)]
async fn transcribe_with(
    s: &MeetingsApp,
    m: &mut Meeting,
    approval: &scribe::Approval,
    client: Option<Scribe>,
) -> Result<()> {
    transcribe_with_cache(s, m, approval, client, ahead::Cache::default()).await
}

async fn transcribe_with_cache(
    s: &MeetingsApp,
    m: &mut Meeting,
    approval: &scribe::Approval,
    client: Option<Scribe>,
    ahead: ahead::Cache,
) -> Result<()> {
    m.phase = Phase::Transcribing;
    if client.is_none() {
        scribe::Processing::Local.record(m, s)?;
    }
    s.save(m)?;
    let started = std::time::Instant::now();
    let import = s.folder(m.id).join("import.wav");
    let bytes;
    let mut tracks = vec![];
    let mut missing = vec![];
    let recording = !import.exists();
    if !recording {
        bytes = fs::read(&import)?;
        let pcm = wav_pcm(&bytes)?;
        m.duration_ms = pcm.len() as u64 / 32;
        // Only PCM samples go on. A user-supplied WAV can contain metadata
        // and extra bytes outside the audio range Arca accepted.
        tracks.push(Track {
            channel: None,
            offset: 0,
            audio: Audio::Imported(ImportedPcm(pcm)),
            path: None,
            has_reference: false,
        });
    } else {
        let sessions = OwnerSessions::open_existing(&s.chat.state, "desktop")?;
        let dir = sessions.open_prepared(&m.id.to_string())?;
        let artifacts = RecordingArtifacts::open_finished(dir.path())?;
        m.duration_ms = artifacts.elapsed().as_millis() as u64;
        for (offset, part) in artifacts.timeline() {
            let has_reference = part.iter().any(|file| file.channel == Channel::SystemAudio);
            for file in part.iter().filter(|f| f.frames > 0) {
                let channel = Some(channel_name(file.channel));
                match RecordingPcm::open(std::slice::from_ref(&file.path)) {
                    Ok(pcm) => tracks.push(Track {
                        channel,
                        offset,
                        audio: Audio::Captured(pcm),
                        path: Some(file.path.clone()),
                        has_reference,
                    }),
                    Err(_) => {
                        eprintln!("Arca meetings: {} has an unreadable audio file", m.id);
                        missing.push(Gap::new((offset / 16) as i64, file.frames, channel));
                    }
                }
            }
        }
        if tracks.is_empty() {
            return Err(Failure("could not read capture"));
        }
    }
    let mut transcriber = Transcriber {
        s,
        approval,
        tracks: &tracks,
        recording,
        client,
        local: None,
        ahead,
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

async fn recognize(s: &Meetings, local: &WhisperLocal, audio: &FsPath) -> Result<Whisper> {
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
    requested: Option<&'static str>,
    nano: bool,
}

impl TalkDecoder {
    /// Answers one window and keeps the worker in its slot for the next one.
    pub(super) async fn decode(
        s: &MeetingsApp,
        slot: &mut Option<Self>,
        pcm: &[u8],
        language: Option<&'static str>,
        allow_download: bool,
    ) -> Result<Value> {
        let mut worker = Self::open(s, slot.take(), language, allow_download).await?;
        let mut reply = worker.transcribe(pcm).await;
        if reply.is_err() {
            // The idle expiry can win the race between try_wait and write.
            // Decoding local PCM has no externally visible side effects.
            drop(worker);
            worker = Self::open(s, None, language, allow_download).await?;
            reply = worker.transcribe(pcm).await;
        }
        if reply.is_err() && installed_model(s).is_some() && worker.nano {
            // Nano starts on this Mac but fails. Whisper stays in the slot,
            // so the next windows go straight to it.
            eprintln!("Arca speech: Nano failed twice, using Whisper");
            drop(worker);
            worker = Self::whisper(s, language, false).await?;
            reply = worker.transcribe(pcm).await;
        }
        let reply = reply?;
        *slot = Some(worker);
        Ok(reply)
    }

    async fn open(
        s: &MeetingsApp,
        cached: Option<Self>,
        language: Option<&'static str>,
        allow_download: bool,
    ) -> Result<Self> {
        // Dictation always detects the language of each window. Captions honor
        // a saved choice; in Automatic mode Nano can detect speech itself.
        let requested = language.and_then(|_| nano::requested_language(s));
        if let Some(mut worker) = cached
            && worker.language == language
            && (!worker.nano || worker.requested == requested)
            && worker.child.try_wait()?.is_none()
        {
            return Ok(worker);
        }
        let engine = match Engine::installed(s, requested).await {
            Some(engine) => engine,
            None if allow_download => Engine::choose(s, requested).await?,
            None => return Err(Failure("no local speech model")),
        };
        if let Engine::Nano(nano) = &engine {
            match Self::start(&mut nano.live(), language, requested, true).await {
                Ok(worker) => return Ok(worker),
                Err(e) => eprintln!("Arca speech: trying Whisper ({})", e.0),
            }
        }
        Self::whisper(s, language, allow_download).await
    }

    async fn whisper(
        s: &MeetingsApp,
        language: Option<&'static str>,
        allow_download: bool,
    ) -> Result<Self> {
        let exe = decoder(s).ok_or(Failure("missing speech engine"))?;
        let weights = match installed_model(s) {
            Some(weights) => weights,
            None if allow_download => {
                prefetch::Prefetch::download(
                    s,
                    false,
                    None,
                    MODEL_BYTES,
                    model(&s.model_dir, || Ok(())),
                )
                .await?
            }
            None => return Err(Failure("no local speech model")),
        };
        Self::start(
            Command::new(exe).arg(weights).args(language),
            language,
            None,
            false,
        )
        .await
    }

    async fn start(
        command: &mut Command,
        language: Option<&'static str>,
        requested: Option<&'static str>,
        nano: bool,
    ) -> Result<Self> {
        use tokio::io::AsyncBufReadExt;
        let mut child = command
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
            requested,
            nano,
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
        let reply = serde_json::from_str(&reply).map_err(|_| Failure("invalid speech result"))?;
        if self.nano {
            nano::phrases(reply)
        } else {
            Ok(reply)
        }
    }
}

/// Whisper's persistent decoder.
fn decoder(s: &MeetingsApp) -> Option<PathBuf> {
    let exe = engine(s, "talk-decoder").ok()?;
    exe.is_file().then_some(exe)
}

/// Checking availability never downloads or warms a second decoder.
pub(super) async fn local_ready(s: &MeetingsApp) -> bool {
    Engine::installed(s, nano::requested_language(s))
        .await
        .is_some()
}

/// What the first captions on this Mac would download.
pub(super) async fn live_download(s: &MeetingsApp) -> Option<u64> {
    if local_ready(s).await {
        None
    } else if nano::helper(s, nano::requested_language(s)).await.is_some() {
        Some(nano::BYTES)
    } else {
        decoder(s).map(|_| MODEL_BYTES)
    }
}

pub(super) async fn prepare_live(s: &MeetingsApp) -> Result<()> {
    let requested = nano::requested_language(s);
    match live_download(s).await {
        Some(nano::BYTES) => {
            prefetch::Prefetch::download(
                s,
                true,
                requested,
                nano::BYTES,
                nano::install_model(&s.model_dir, nano::FOREGROUND_SPEED, || Ok(())),
            )
            .await?;
        }
        Some(MODEL_BYTES) => {
            prefetch::Prefetch::download(
                s,
                true,
                requested,
                MODEL_BYTES,
                model(&s.model_dir, || Ok(())),
            )
            .await?;
        }
        _ => {}
    }
    if !local_ready(s).await {
        return Err(Failure("no local speech engine"));
    }
    Ok(())
}

fn installed_model(s: &MeetingsApp) -> Option<PathBuf> {
    let path = model_path(s);
    path.metadata()
        .is_ok_and(|meta| meta.is_file() && meta.len() == MODEL_BYTES)
        .then_some(path)
}

pub(super) fn model_path(s: &Meetings) -> PathBuf {
    s.model_dir.join("large-v3-turbo-q5_0.bin")
}

pub(super) async fn prepare(State(s): State<MeetingsApp>) -> Result<Json<bool>> {
    let mut slot = s.talk_worker.lock().await;
    *slot = Some(TalkDecoder::open(&s, slot.take(), None, true).await?);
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
    let mut result = TalkDecoder::decode(&s, &mut slot, pcm, None, true).await?;
    // Segment times are local to live captions, not the dictation API.
    if let Some(fields) = result.as_object_mut() {
        fields.remove("segments");
    }
    Ok(Json(result))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_loud_reader_with_regular_fades_stays_at_native_level() {
        let mut input = vec![14; 40 * 16_000];
        for turn in input.chunks_mut(8 * 16_000) {
            turn[..4 * 16_000].fill(4200);
            turn[4 * 16_000..5 * 16_000].fill(310);
            turn[5 * 16_000..7 * 16_000].fill(42);
        }
        assert!(level_microphone(&input).is_none());
    }

    #[test]
    fn quiet_gaps_between_regular_speech_do_not_trigger_leveling() {
        // A mostly loud single voice with soft tails, room tone and four
        // short breaths. There is no sustained distant speaker to boost.
        let mut input = vec![14; 32 * 16_000];
        for turn in input.chunks_mut(8 * 16_000) {
            turn[..4 * 16_000].fill(4000);
            turn[4 * 16_000..5 * 16_000].fill(300);
            turn[5 * 16_000..6 * 16_000].fill(60);
        }
        assert!(level_microphone(&input).is_none());
    }

    #[test]
    fn a_soft_voice_on_the_same_mic_as_a_loud_presenter_reaches_the_decoder() {
        let mut seed = 77u32;
        let mut input: Vec<_> = (0..32 * 16_000)
            .map(|i| {
                seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
                let room = (seed >> 16) as i16 / 1400;
                let volume = match i / 16_000 {
                    3..=6 => 6200,
                    13..=16 | 22..=25 => 46,
                    _ => 0,
                };
                room + if i % 32 < 16 { volume } else { -volume }
            })
            .collect();
        input[29 * 16_000] = i16::MAX;
        let output = level_microphone(&input).expect("quiet contribution");
        assert_eq!(output.len(), input.len());
        let level = |audio: &[i16], second: usize| {
            audio[second * 16_000..(second + 1) * 16_000]
                .iter()
                .map(|&x| f32::from(x).abs())
                .sum::<f32>()
                / 16_000.
        };
        assert!(level(&output, 14) >= 4. * level(&input, 14));
        assert!(level(&output, 23) >= 4. * level(&input, 23));
        assert!(level(&output, 4) <= 1.1 * level(&input, 4));
        assert!(level(&output, 10) < level(&output, 14) / 6.);
        assert!(level_microphone(&input[..8 * 16_000]).is_none());
        input[10 * 16_000..].fill(0);
        assert!(level_microphone(&input).is_none());
        assert!(level_microphone(&vec![19; 30 * 16_000]).is_none());
    }

    #[test]
    fn room_tone_next_to_a_cancelled_echo_is_not_a_ten_second_head_start() {
        let mut audio = vec![0i16; 15 * 16_000];
        audio[..2 * 16_000].fill(15);
        audio[16_000..2 * 16_000].fill(40);
        audio[10 * 16_000..].fill(2300);
        let mut playback = vec![0.; 1_500];
        playback[120..780].fill(950.);
        let mut rows = vec![Segment {
            start_ms: 0,
            end_ms: 15_000,
            text: "예산이 먼저입니다".into(),
            channel: Some("mic".into()),
        }];
        trim_mic_edges(&mut rows, &audio, 0, &playback);
        assert!((9_500..=10_000).contains(&rows[0].start_ms));
    }

    #[test]
    fn a_far_remark_before_a_close_speaker_keeps_its_citation_time() {
        let mut audio = vec![0i16; 12 * 16_000];
        audio[..2 * 16_000].fill(70);
        audio[3 * 16_000..8 * 16_000].fill(2000);
        audio[9 * 16_000..11 * 16_000].fill(55);
        let mut rows = vec![Segment {
            start_ms: 0,
            end_ms: 12_000,
            text: "저도 동의합니다. 그러면 다음 안건으로요. 네.".into(),
            channel: Some("mic".into()),
        }];
        let mut playback = vec![0.; 1_200];
        playback[600..700].fill(900.);
        trim_mic_edges(&mut rows, &audio, 0, &playback);
        assert!(rows[0].start_ms <= 100);
        assert!(rows[0].end_ms >= 11_000);
    }

    #[test]
    fn a_soft_reply_after_room_noise_begins_near_the_actual_words() {
        let mut audio = vec![14i16; 20 * 16_000];
        audio[10 * 16_000..15 * 16_000].fill(45);
        let mut rows = vec![Segment {
            start_ms: 300_000,
            end_ms: 320_000,
            text: "I'll ask and confirm it tomorrow.".into(),
            channel: Some("mic".into()),
        }];
        trim_mic_edges(&mut rows, &audio, 300_000, &[]);
        assert!((309_500..=310_000).contains(&rows[0].start_ms));
        assert!((315_000..=315_500).contains(&rows[0].end_ms));
    }

    #[test]
    fn long_echo_edges_do_not_send_a_citation_to_the_previous_speaker() {
        let mut audio = vec![0; 22 * 16_000];
        // Quiet reflections, a click, then a sustained reply.
        audio[16_000..3 * 16_000].fill(95);
        audio[92_000] = i16::MAX;
        audio[14 * 16_000..20 * 16_000].fill(-3500);
        let mut rows = vec![Segment {
            start_ms: 301_000,
            end_ms: 322_000,
            text: "그렇게 하겠습니다".into(),
            channel: Some("mic".into()),
        }];
        let mut playback = vec![0.; 2_200];
        playback[100..300].fill(1100.);
        trim_mic_edges(&mut rows, &audio, 300_000, &playback);
        assert!((313_500..=314_000).contains(&rows[0].start_ms));
        assert!((320_000..=320_500).contains(&rows[0].end_ms));
        assert_eq!(rows[0].text, "그렇게 하겠습니다");
    }

    #[test]
    fn short_and_quiet_echo_window_replies_keep_their_audio_and_text() {
        let mut audio = vec![12; 9 * 16_000];
        audio[32_000..34_400].fill(30);
        let mut rows = vec![Segment {
            start_ms: 0,
            end_ms: 9_000,
            text: "네".into(),
            channel: Some("mic".into()),
        }];
        trim_mic_edges(&mut rows, &audio, 0, &[600.; 900]);
        assert_eq!((rows[0].start_ms, rows[0].end_ms), (0, 9_000));
        assert_eq!(rows[0].text, "네");
    }

    #[test]
    fn sparse_track_keeps_quiet_speech_and_returns_to_the_recording_clock() {
        let mut audio = vec![0i16; 16_000 * 28 + 15];
        audio[7 * 16_000..9 * 16_000].fill(1);
        audio[22 * 16_000..24 * 16_000].fill(-900);
        audio[28 * 16_000 + 14] = 9;
        let compact = SpeechTrack::shorten(&audio).unwrap();
        assert!(compact.pcm.len() < 9 * 16_000);
        assert_eq!(
            compact.pcm.iter().filter(|x| **x != 0).collect::<Vec<_>>(),
            audio.iter().filter(|x| **x != 0).collect::<Vec<_>>()
        );
        let origin = 300_000;
        for (i, v) in compact.pcm.iter().enumerate().step_by(16) {
            let ms = origin + (i / 16) as i64;
            let original = compact.original(ms, origin);
            assert_eq!(*v, audio[(original - origin) as usize * 16]);
        }
        let mut turns = vec![];
        for (amplitude, text) in [(1, "제가 할게요"), (-900, "내일까지요")] {
            let i = compact.pcm.iter().position(|s| *s == amplitude).unwrap();
            let start_ms = origin + (i / 16) as i64;
            turns.push(Segment {
                channel: Some("system".into()),
                text: text.into(),
                start_ms,
                end_ms: start_ms + 2000,
            });
        }
        compact.restore(&mut turns, origin);
        assert_eq!((turns[0].start_ms, turns[0].end_ms), (307_000, 309_000));
        assert_eq!((turns[1].start_ms, turns[1].end_ms), (322_000, 324_000));
        assert_eq!(turns[1].text, "내일까지요");
    }

    #[test]
    fn a_turn_ending_at_a_cut_stops_before_the_removed_pause() {
        let mut audio = vec![250; 24 * 16_000];
        audio[2 * 16_000..22 * 16_000].fill(0);
        let compact = SpeechTrack::shorten(&audio).unwrap();
        let [(at, removed)] = compact.cuts.as_slice() else {
            panic!("expected a single internal cut")
        };
        let base = 300_000;
        let row = |a, b| Segment {
            channel: Some("mic".into()),
            text: "turn".into(),
            start_ms: base + a,
            end_ms: base + b,
        };
        let mut rows = [row(0, *at), row(*at, *at + 2000)];
        compact.restore(&mut rows, base);
        assert_eq!(rows[0].end_ms, base + at);
        assert_eq!(rows[1].start_ms, base + at + removed);
        assert_eq!(rows[1].end_ms, base + at + 2000 + removed);
    }

    #[test]
    fn never_shortens_ordinary_pauses_or_nearly_silent_room_tone() {
        let mut audio = vec![1; 8 * 16_000];
        audio[2 * 16_000..3 * 16_000].fill(0);
        audio[5 * 16_000..6 * 16_000].fill(0);
        assert!(SpeechTrack::shorten(&audio).is_none());
        assert!(SpeechTrack::shorten(&[]).is_none());
    }

    #[test]
    fn a_long_local_recording_is_cut_on_a_nearby_pause_without_losing_samples() {
        let mut samples = vec![3000i16; 2 * CHUNK_SAMPLES + 10_000];
        let silence = CHUNK_SAMPLES - 16_000;
        samples[silence..silence + 4_800].fill(0);
        samples[2 * CHUNK_SAMPLES - 39_000..2 * CHUNK_SAMPLES - 36_000].fill(0);
        assert_eq!(
            chunk_length(&samples[..CHUNK_SAMPLES], false, true),
            CHUNK_SAMPLES
        );
        assert_eq!(
            chunk_length(&samples[..CHUNK_SAMPLES], true, false),
            CHUNK_SAMPLES
        );
        let mut at = 0;
        let mut ends = Vec::new();
        while at < samples.len() {
            let end = samples.len().min(at + CHUNK_SAMPLES);
            let count = chunk_length(&samples[at..end], true, end < samples.len());
            assert!((1..=CHUNK_SAMPLES).contains(&count));
            at += count;
            ends.push(at);
        }
        assert_eq!(ends.len(), 3);
        assert!((silence + 1200..silence + 3600).contains(&ends[0]));
        assert!((2 * CHUNK_SAMPLES - 39_000..2 * CHUNK_SAMPLES - 36_000).contains(&ends[1]));
        assert!(ends.iter().all(|i| i % 16 == 0));
        assert_eq!(*ends.last().unwrap(), samples.len());
    }

    #[test]
    fn split_introductions_only_at_a_real_gap_and_keep_text_and_channel() {
        let mut audio = vec![2000i16; 16000 * 6];
        let make = |text: &str| Segment {
            start_ms: 300_000,
            end_ms: 306_000,
            text: text.into(),
            channel: Some("system".into()),
        };
        let mixed = "지원팀 이나영입니다. 반품 건 공유할게요. 개발팀 신아람입니다.";
        let unrelated = "지원팀 이나영입니다. 반품 건 공유할게요. 내일은 금요일입니다.";
        let same = "지원팀 이나영입니다. 반품 건 공유할게요. 지원팀 이나영입니다.";
        let mut rows = vec![make(mixed)];
        split_introductions(&mut rows, &audio, 300_000);
        assert_eq!(rows.len(), 1);
        audio[16000 * 4..16000 * 4 + 4800].fill(0);
        for text in [same, unrelated, "오늘 중요한 날입니다. 좋은 날입니다."] {
            let mut words = vec![make(text)];
            split_introductions(&mut words, &audio, 300_000);
            assert_eq!(words.len(), 1);
            assert_eq!(words[0].text, text);
        }
        split_introductions(&mut rows, &audio, 300_000);
        assert_eq!(rows.len(), 2);
        assert_eq!(
            rows.iter()
                .map(|s| s.text.as_str())
                .collect::<Vec<_>>()
                .join(" "),
            mixed
        );
        assert_eq!(rows[1].text, "개발팀 신아람입니다.");
        assert_eq!(rows[1].channel.as_deref(), Some("system"));
        assert!((304_000..304_300).contains(&rows[0].end_ms));
        assert_eq!(rows[1].start_ms, rows[0].end_ms);
        assert_eq!((rows[0].start_ms, rows[1].end_ms), (300_000, 306_000));
    }

    #[test]
    fn an_incomplete_whisper_token_does_not_lose_the_recording() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("meeting.json");
        let text = r#"{"transcription":[{"offsets":{"from":100,"to":200},"text":"갱신? Pro"},{"offsets":{"from":200,"to":300},"text":"금요일까지"}]}"#;
        let mut bytes = text.as_bytes().to_vec();
        let at = text.find('?').unwrap();
        bytes[at] = 0xec;
        fs::write(&path, &bytes).unwrap();
        let words = serde_json::from_slice::<Whisper>(&fs::read(&path).unwrap())
            .unwrap()
            .transcription;
        assert_eq!(words[0].text.text(), "갱신 Pro");
        assert_eq!(words[1].text.text(), "금요일까지");
        fs::write(&path, &bytes[..bytes.len() - 1]).unwrap();
        assert!(
            serde_json::from_slice::<Whisper>(&fs::read(&path).unwrap()).is_err(),
            "the document must still be valid JSON"
        );
    }

    #[test]
    fn provider_spacing_and_real_pauses_survive_grouping() {
        let words = [
            ("확인", 0.0, 0.3),
            (" ", 0.3, 0.3),
            ("해주세요", 0.3, 0.8),
            (".", 0.8, 0.9),
            (" ", 0.9, 1.0),
            ("다음", 5.0, 6.0),
        ]
        .into_iter()
        .map(|(text, start, end)| ScribeWord {
            text: text.to_string(),
            start,
            end,
            speaker_id: Some("a".into()),
        })
        .collect();
        let rows = scribe_segments(ScribeResponse { words }, None, 0);
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].text, "확인 해주세요.");
        assert_eq!(rows[0].end_ms, 900);
        assert_eq!(rows[1].text, "다음");
        assert_eq!(rows[1].start_ms, 5000);
    }

    #[test]
    fn words_without_a_voice_start_a_new_row_after_each_sentence() {
        let rows = |voice: Option<&str>| -> Vec<String> {
            let words = ["Is it", " ready?", " “Yes.”", " Version", " 2.0", " ships."]
                .into_iter()
                .enumerate()
                .map(|(i, text)| ScribeWord {
                    text: text.into(),
                    start: i as f64,
                    end: i as f64 + 0.9,
                    speaker_id: voice.map(str::to_owned),
                })
                .collect();
            scribe_segments(ScribeResponse { words }, None, 0)
                .into_iter()
                .map(|row| row.text)
                .collect()
        };
        assert_eq!(rows(None), ["Is it ready?", "“Yes.”", "Version 2.0 ships."]);
        assert_eq!(rows(Some("A")), ["Is it ready? “Yes.” Version 2.0 ships."]);
    }

    #[test]
    fn a_later_reply_is_not_a_decoder_loop() {
        let rows = [0, 3000, 6000]
            .into_iter()
            .map(|start_ms| Segment {
                start_ms,
                end_ms: start_ms + 500,
                channel: None,
                text: "네".to_string(),
            })
            .collect();
        assert_eq!(collapse_repeated_segments(rows).len(), 3);
    }

    #[test]
    fn a_late_system_turn_survives_an_early_timestamp_without_reusing_the_next_voice() {
        let mut samples = vec![0_i16; 30 * 16000];
        samples[20 * 16000..22 * 16000].fill(45);
        samples[25 * 16000..26 * 16000].fill(250);
        let row = |a, b, text: &str| Segment {
            channel: Some("system".to_owned()),
            start_ms: a,
            end_ms: b,
            text: text.to_owned(),
        };
        let mut words = vec![row(0, 1800, "first"), row(25000, 27000, "second")];
        align_speech(&mut words, &samples, 0);
        assert_eq!(words.len(), 2);
        assert_eq!(words[0].text, "first");
        assert_eq!(words[0].start_ms, 19900);
        assert_eq!(words[0].end_ms, 22100);
        assert_eq!(words[1].start_ms, 25000);
    }

    #[test]
    fn an_offset_inside_a_silent_gap_preserves_nearby_unclaimed_speech() {
        let mut samples = vec![0; 20 * 16000];
        samples[4 * 16000..5 * 16000].fill(110);
        let row = |start_ms, end_ms| Segment {
            start_ms,
            end_ms,
            channel: None,
            text: "send it by Friday".into(),
        };
        let mut words = vec![row(30000, 32300), row(47000, 48000)];
        align_speech(&mut words, &samples, 30000);
        assert_eq!(words.len(), 1);
        assert_eq!(words[0].text, "send it by Friday");
        assert!(words[0].end_ms < 40000);
    }

    #[test]
    fn recover_consecutive_silent_claims_only_from_unclaimed_audio() {
        let mut audio = vec![0; 20 * 16_000];
        let row = |start_ms, end_ms, text: &str| Segment {
            start_ms,
            end_ms,
            channel: Some("system".into()),
            text: text.into(),
        };
        let input = vec![
            row(30_000, 32_300, "첫 문장"),
            row(47_000, 48_000, "금요일까지 보내 주세요"),
        ];
        let mut rows = input.clone();
        align_speech(&mut rows, &audio, 30_000);
        assert!(rows.is_empty());

        audio[4 * 16_000..5 * 16_000].fill(110);
        let mut rows = input.clone();
        align_speech(&mut rows, &audio, 30_000);
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].text, "첫 문장 금요일까지 보내 주세요");
        assert_eq!((rows[0].start_ms, rows[0].end_ms), (33_900, 35_100));

        audio[7 * 16_000..9 * 16_000].fill(1);
        audio[12 * 16_000..14 * 16_000].fill(780);
        let mut rows = vec![
            input[0].clone(),
            row(32_400, 32_900, "금요일까지 보내 주세요"),
            row(42_000, 44_000, "다음 화자"),
            row(47_000, 49_000, "무음"),
        ];
        align_speech(&mut rows, &audio, 30_000);
        assert_eq!(rows.len(), 3);
        for (r, expected) in rows.iter().zip([
            ("첫 문장", 33_900, 35_100),
            ("금요일까지 보내 주세요", 36_900, 39_100),
            ("다음 화자", 42_000, 44_000),
        ]) {
            assert_eq!((r.text.as_str(), r.start_ms, r.end_ms), expected);
            assert_eq!(r.channel.as_deref(), Some("system"));
        }
    }

    #[test]
    fn a_click_cannot_turn_a_quiet_speaker_into_a_pause() {
        let mut audio = vec![100i16; CHUNK_SAMPLES];
        audio[CHUNK_SAMPLES - 48_000] = 30_000;
        audio[CHUNK_SAMPLES - 8_000..].fill(300);
        assert_eq!(chunk_length(&audio, true, true), CHUNK_SAMPLES);
        audio[CHUNK_SAMPLES - 32_000..CHUNK_SAMPLES - 24_000].fill(0);
        assert_eq!(chunk_length(&audio, true, true), CHUNK_SAMPLES - 28_000);
    }

    #[test]
    fn leading_silence_does_not_reorder_interleaved_tracks() {
        let mut samples = vec![0; 20 * 16_000];
        samples[16 * 16_000..18 * 16_000].fill(320);
        let row = |start_ms, end_ms| Segment {
            start_ms,
            end_ms,
            channel: Some("mic".into()),
            text: "quiet speech".into(),
        };
        let mut words = vec![row(30_000, 50_000), row(48_500, 49_500)];
        align_speech(&mut words, &samples, 30_000);
        assert_eq!(words.len(), 1);
        assert!((45_800..=46_000).contains(&words[0].start_ms));
        assert!((48_000..=48_200).contains(&words[0].end_ms));
        assert_eq!(words[0].text, "quiet speech");
    }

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
        use std::os::unix::fs::PermissionsExt;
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
        write(
            &s.dir.join("preferences.json"),
            &Preferences {
                transcription_language: Some("en".into()),
                ..Preferences::default()
            },
        )
        .unwrap();
        // Notes how much audio it was given.
        let engine = dir.path().join("whisper/whisper-cli");
        fs::create_dir_all(engine.parent().unwrap()).unwrap();
        fs::write(
            &engine,
            r#"#!/bin/sh
while [ $# -gt 0 ]; do
  [ "$1" = -of ] && out="$2"
  [ "$1" = -f ] && wc -c < "$2" >> "$0.heard"
  shift
done
printf '{"transcription":[{"offsets":{"from":0,"to":900},"text":" local words"}]}' > "$out.json"
"#,
        )
        .unwrap();
        fs::set_permissions(&engine, fs::Permissions::from_mode(0o755)).unwrap();
        let heard = || {
            fs::read_to_string(engine.with_extension("heard"))
                .unwrap_or_default()
                .lines()
                .map(|line| line.trim().parse::<usize>().unwrap())
                .collect::<Vec<_>>()
        };

        // Five minutes and ten seconds: two uploads. Nobody speaks from 0:10
        // to 4:50, and there is a pause at 4:57.
        let sessions = OwnerSessions::open(&s.chat.state, "desktop").unwrap();
        let capture = sessions.create(&m.id.to_string()).unwrap();
        let mut track = super::super::live::tests::caf_header();
        for i in 0..310 * 16_000 {
            let quiet = [10..290, 297..298]
                .iter()
                .any(|r| r.contains(&(i / 16_000)));
            let sample: i16 = if quiet {
                0
            } else {
                3000 - 6000 * (i / 10 % 2) as i16
            };
            track.extend_from_slice(&sample.to_le_bytes());
        }
        fs::write(capture.path().join("microphone.caf"), track).unwrap();
        fs::write(capture.path().join("finished"), b"arca-audio-v1\n").unwrap();

        // The provider fails once, then answers.
        let uploads = Arc::new(std::sync::Mutex::new(Vec::new()));
        let seen = uploads.clone();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/speech", listener.local_addr().unwrap());
        let server = tokio::spawn(async move {
            let speech = move |body: axum::body::Bytes| async move {
                let mut seen = seen.lock().unwrap();
                seen.push(body.len());
                if seen.len() == 1 {
                    return Err(axum::http::StatusCode::BAD_GATEWAY);
                }
                Ok(Json(
                    json!({"words":[{"text":"cloud words","start":1.0,"end":2.0}]}),
                ))
            };
            let app = Router::new()
                .route("/speech", post(speech))
                .layer(axum::extract::DefaultBodyLimit::disable());
            axum::serve(listener, app).await.unwrap();
        });
        *s.scribe_test_key.lock().unwrap() = Some("synthetic-key".into());
        let client = || Some(Scribe::new(url.clone()).unwrap());

        let before_consent = scribe::admit(&s, m.id, &Choice::default()).unwrap();
        transcribe_with(&s, &mut m, &before_consent, client())
            .await
            .unwrap();
        assert!(uploads.lock().unwrap().is_empty());
        let prepared = heard();
        assert_eq!(prepared.len(), 2);

        let scope = scribe::scopes(&s).await.remove(0);
        auto_yes::allow_test(&s, scribe::KIND, &scope.id, 0);
        let approval = scribe::admit(&s, m.id, &Choice::default()).unwrap();
        transcribe_with(&s, &mut m, &approval, client())
            .await
            .unwrap();
        // The local engine reads the failed part as if it had been first: the
        // long silence is gone and the part ends at the pause. The next upload
        // starts there.
        let sent = uploads.lock().unwrap().clone();
        assert_eq!(heard()[2..], prepared[..1]);
        assert!(prepared[0] < 32_000 * 30, "{prepared:?}");
        assert_eq!(sent.len(), 2);
        assert!((300 * 32_000..301 * 32_000).contains(&sent[0]), "{sent:?}");
        assert!((12 * 32_000..13 * 32_000).contains(&sent[1]), "{sent:?}");
        let rows: Vec<_> = m
            .segments
            .iter()
            .map(|row| (row.start_ms, row.text.as_str()))
            .collect();
        assert_eq!(rows, [(0, "local words"), (298_500, "cloud words")]);

        auto_yes::pause_test(&s);
        transcribe_with(&s, &mut m, &approval, client())
            .await
            .unwrap();
        assert_eq!(uploads.lock().unwrap().len(), 2);
        assert_eq!(heard()[3..], prepared);
        assert!(m.segments.iter().all(|row| row.text == "local words"));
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
        fn captured(&self, channel: &str, stretches: &[(usize, i16)]) -> Meeting {
            let mut m = super::super::tests::fixture(&self.s);
            (m.notes, m.segments, m.phase) = (None, vec![], Phase::Queued);
            let sessions = OwnerSessions::open(&self.s.chat.state, "desktop").unwrap();
            let capture = sessions.create(&m.id.to_string()).unwrap();
            let mut caf = super::super::live::tests::caf_header();
            for &(seconds, level) in stretches {
                for _ in 0..seconds * 8_000 {
                    caf.extend_from_slice(&level.to_le_bytes());
                    caf.extend_from_slice(&(-level).to_le_bytes());
                }
            }
            fs::write(capture.path().join(channel), caf).unwrap();
            fs::write(capture.path().join("finished"), b"arca-audio-v1\n").unwrap();
            self.s.save(&m).unwrap();
            m
        }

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
            transcribe(&self.s, m, &scribe::Approval::Local, Default::default()).await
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
            channel: None,
            offset: 0,
        };
        let said = spoken_segments(serde_json::from_slice(&json).unwrap(), &chunk, &[900.0; 40]);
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

    const RECORDED_CAPTIONS: &str = r#"{"transcription":[
        {"offsets":{"from":0,"to":1800},"text":" 안녕하세요"},
        {"offsets":{"from":2500,"to":29980},"text":" Thank you."}]}"#;

    #[tokio::test]
    async fn recorded_silence_below_the_audible_floor_drops_the_caption() {
        let b = bench();
        fs::write(b.whisper.join("reply.json"), RECORDED_CAPTIONS).unwrap();
        let mut m = b.captured("microphone.caf", &[(2, 3000), (28, 10)]);
        b.transcribe(&mut m).await.unwrap();
        let said: Vec<_> = m.segments.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(said, ["안녕하세요"]);
        assert_eq!(m.segments[0].channel.as_deref(), Some("mic"));
    }

    #[tokio::test]
    async fn recorded_silence_cannot_reuse_the_previous_turns_tail() {
        let b = bench();
        fs::write(b.whisper.join("reply.json"), RECORDED_CAPTIONS).unwrap();
        let mut m = b.captured("systemAudio.caf", &[(2, 3000), (28, 0)]);
        b.transcribe(&mut m).await.unwrap();
        let said: Vec<_> = m.segments.iter().map(|s| s.text.as_str()).collect();
        assert_eq!(said, ["안녕하세요"]);
        assert_eq!(m.segments[0].channel.as_deref(), Some("system"));
    }

    #[tokio::test]
    async fn recorded_silence_never_calls_the_engine() {
        let b = bench();
        let mut m = b.captured("microphone.caf", &[(30, 10)]);
        assert!(b.transcribe(&mut m).await.is_err());
        assert!(b.calls().is_empty());
    }

    #[tokio::test]
    async fn recorded_silence_skipped_by_the_cloud_does_not_fall_back() {
        let b = bench();
        let mut m = b.captured("systemAudio.caf", &[(30, 10)]);
        *b.s.scribe_test_key.lock().unwrap() = Some("synthetic-key".into());
        let scope = scribe::scopes(&b.s).await.remove(0);
        let client = Scribe::new("http://127.0.0.1:1/speech".into()).unwrap();
        let result = transcribe_with(
            &b.s,
            &mut m,
            &scribe::Approval::Once(scope.id),
            Some(client),
        )
        .await;
        assert!(b.calls().is_empty());
        assert!(m.transcription.is_none());
        assert_eq!(result.unwrap_err().0, "no speech recognized");
    }

    #[tokio::test]
    async fn cloud_timestamps_keep_quiet_words_in_a_recorded_track() {
        let b = bench();
        let mut m = b.captured("systemAudio.caf", &[(2, 3000), (3, 10)]);
        *b.s.scribe_test_key.lock().unwrap() = Some("synthetic-key".into());
        let scope = scribe::scopes(&b.s).await.remove(0);
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}/speech", listener.local_addr().unwrap());
        let provider = Router::new().route(
            "/speech",
            post(|| async {
                Json(json!({"words":[
                    {"text":"First.","start":0.1,"end":1.0,"speaker_id":"speaker_0"},
                    {"text":"Quiet.","start":2.5,"end":3.5,"speaker_id":"speaker_1"}
                ]}))
            }),
        );
        let server = tokio::spawn(async move { axum::serve(listener, provider).await.unwrap() });
        transcribe_with(
            &b.s,
            &mut m,
            &scribe::Approval::Once(scope.id),
            Some(Scribe::new(url).unwrap()),
        )
        .await
        .unwrap();
        server.abort();
        assert!(b.calls().is_empty());
        assert_eq!(m.segments.len(), 2);
        let quiet = &m.segments[1];
        assert_eq!(
            (quiet.start_ms, quiet.end_ms, quiet.text.as_str()),
            (2500, 3500, "Quiet.")
        );
    }

    #[tokio::test]
    async fn recorded_silence_recovers_a_turn_from_separate_unclaimed_speech() {
        let b = bench();
        fs::write(
            b.whisper.join("reply.json"),
            r#"{"transcription":[
                {"offsets":{"from":0,"to":1800},"text":" 안녕하세요"},
                {"offsets":{"from":3300,"to":3700},"text":" 금요일까지 보내 주세요"}]}"#,
        )
        .unwrap();
        let mut m = b.captured("systemAudio.caf", &[(2, 3000), (2, 0), (1, 3000), (1, 0)]);
        b.transcribe(&mut m).await.unwrap();
        let said: Vec<_> = m
            .segments
            .iter()
            .map(|s| (s.start_ms, s.end_ms, s.text.as_str()))
            .collect();
        assert_eq!(
            said,
            [
                (0, 1800, "안녕하세요"),
                (3900, 5100, "금요일까지 보내 주세요")
            ]
        );
    }
}
