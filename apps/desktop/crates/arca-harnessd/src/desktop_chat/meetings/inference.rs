use super::*;
use arca_audio::{
    Channel, OwnerSessions, RecordingArtifacts,
    transcribe::{DecoderAudio, RecordingPcm, encode_wav},
};
use reqwest::multipart;
use sha2::{Digest, Sha256};
use tokio::process::Command;
mod nano;
use nano::Engine;
pub(super) const MODEL_BYTES: u64 = 574041195;
const URL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-large-v3-turbo-q5_0.bin?download=true";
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

async fn model(dir: &FsPath) -> Result<PathBuf> {
    let path = dir.join("large-v3-turbo-q5_0.bin");
    let installed = || fs::metadata(&path).is_ok_and(|m| m.len() == MODEL_BYTES);
    // An installed model never waits for the download of another one.
    if installed() {
        return Ok(path);
    }
    let _lock = lock(dir).await?;
    if installed() {
        return Ok(path);
    }
    // With the lock held no other download runs. What a crash left of one
    // would be shown as the progress of this one.
    let _ = fs::remove_dir_all(dir.join(nano::STAGING));
    let tmp = dir.join("download.part");
    fetch(URL, &tmp, MODEL_BYTES, &[]).await?;
    verify(&tmp, MODEL_BYTES, HASH).await?;
    fs::rename(tmp, &path)?;
    Ok(path)
}

#[cfg(not(test))]
async fn fetch(url: &str, path: &FsPath, bytes: u64, limits: &[&str]) -> Result<()> {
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
        ])
        .args(limits)
        .arg("--max-filesize")
        .arg(bytes.to_string())
        .arg("--output")
        .arg(path)
        .arg(url)
        .status()
        .await?;
    if !output.success() {
        return Err(Failure("speech model download failed"));
    }
    Ok(())
}

/// Tests never use the network. They put what should arrive in a `served` folder beside the models.
#[cfg(test)]
async fn fetch(url: &str, path: &FsPath, _bytes: u64, _limits: &[&str]) -> Result<()> {
    let name = url.rsplit('/').next().unwrap();
    let served = path
        .ancestors()
        .map(|dir| dir.join("served").join(name))
        .find(|file| file.is_file())
        .ok_or(Failure("missing synthetic speech model"))?;
    fs::copy(served, path)?;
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
    nano::downloading(dir).unwrap_or_else(|| {
        let done = fs::metadata(dir.join("download.part")).map_or(0, |m| m.len());
        (done, MODEL_BYTES)
    })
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
    channel: Option<&'a str>,
    offset: i64,
}

/// Who reads the next chunk. The local engine gets audio without playback and
/// long silences, cut at a pause. An upload is the recording as it is.
enum Route<'a> {
    Local(&'a mut Option<Engine>),
    Cloud(&'a mut Option<Scribe>, &'a scribe::Approval),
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

/// Try the admitted Scribe route. `None` leaves this audio to the local engine.
async fn upload(
    s: &MeetingsApp,
    m: &mut Meeting,
    chunk: &Chunk<'_>,
    client: &mut Option<Scribe>,
    approval: &scribe::Approval,
) -> Result<Option<Vec<Segment>>> {
    let Some(speech) = client.as_ref() else {
        return Ok(None);
    };
    match speech.recognize(s, m.id, approval, chunk).await {
        Ok(Some(result)) if !result.is_empty() => {
            scribe::record(s, approval, "completed");
            scribe::Processing::ElevenLabs.record(m, s)?;
            return Ok(Some(result));
        }
        Ok(None) => {
            scribe::record(s, approval, "skipped");
            *client = None;
        }
        Ok(Some(_)) | Err(_) => {
            scribe::record(s, approval, "failed");
            scribe::Processing::ElevenLabs.record(m, s)?;
        }
    }
    Ok(None)
}

async fn run(
    s: &MeetingsApp,
    m: &mut Meeting,
    local: &mut Option<Engine>,
    chunk: Chunk<'_>,
) -> Result<Vec<Segment>> {
    scribe::Processing::Local.record(m, s)?;
    let engine = match local {
        Some(engine) => engine,
        None => local.insert(Engine::choose(s).await?),
    };
    let model = match engine {
        Engine::Whisper(model) => model.clone(),
        Engine::Nano(nano) => match nano.recognize(chunk.audio).await {
            Ok(words) => return Ok(scribe_segments(words, chunk.channel, chunk.offset)),
            Err(e) => {
                eprintln!("Arca meetings: Whisper finishes this recording ({})", e.0);
                let model = take_over(s, m).await?;
                *engine = Engine::Whisper(model.clone());
                model
            }
        },
    };
    let prefix = s.folder(m.id).join("whisper");
    let result = recognize(s, &model, chunk.audio, &prefix).await?;
    Ok(collapse_repeated_segments(
        result
            .transcription
            .into_iter()
            .filter(|u| !u.text.trim().is_empty() && u.offsets.to > u.offsets.from)
            .map(|u| Segment {
                start_ms: chunk.offset + u.offsets.from,
                end_ms: chunk.offset + u.offsets.to,
                text: u.text.trim().into(),
                channel: chunk.channel.map(str::to_owned),
            })
            .collect(),
    ))
}

/// Whisper for the rest of a recording. If it is not here yet, the recording shows its download.
async fn take_over(s: &MeetingsApp, m: &mut Meeting) -> Result<PathBuf> {
    if let Some(model) = installed_model(s) {
        return Ok(model);
    }
    m.phase = Phase::Downloading;
    s.save(m)?;
    let model = model(&s.model_dir).await?;
    m.phase = Phase::Transcribing;
    s.save(m)?;
    Ok(model)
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
        if last >= next || !pcm(last, next).iter().any(|&v| v != 0) {
            continue;
        }
        let mut cuts = Vec::new();
        if i - from > 1 {
            gaps(pcm(last, next), 0, |a, b| {
                cuts.push(last + ((a + b) / 32) as i64);
            });
        }
        if cuts.len() == i - from - 1 {
            let mut start = last;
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
            bounds[from] = Some((last, next));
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

/// `None` when the provider did not take this audio. It was prepared for an
/// upload then, so the caller reads it again for the local engine.
async fn transcribe_chunk(
    s: &MeetingsApp,
    m: &mut Meeting,
    route: Route<'_>,
    chunk: Chunk<'_>,
    capture: DecoderAudio,
) -> Result<Option<Vec<Segment>>> {
    let on_device = matches!(route, Route::Local(_));
    let compact = on_device && chunk.channel.is_some();
    let mic = on_device && chunk.channel == Some("mic");
    // Do the multi-minute PCM work on a worker. Only the owning task
    // writes the temporary WAV, so cancellation cannot recreate a file.
    let Some((samples, sparse, wav)) = tokio::task::spawn_blocking(move || {
        let samples = capture.samples;
        if samples.iter().all(|&v| v == 0) {
            return Ok(None);
        }
        let mut sparse = compact.then(|| SpeechTrack::shorten(&samples)).flatten();
        let input = sparse.as_ref().map_or(&samples, |track| &track.pcm);
        let leveled = if mic { level_microphone(input) } else { None };
        let wav = encode_wav(leveled.as_ref().unwrap_or(input))
            .map_err(|_| Failure("could not convert PCM"))?;
        // Only the time map is needed once the audio has been encoded.
        if let Some(track) = &mut sparse {
            track.pcm = Vec::new();
        }
        Ok::<_, Failure>(Some((samples, sparse, wav)))
    })
    .await
    .map_err(|_| Failure("audio preparation failed"))??
    else {
        return Ok(Some(Vec::new()));
    };
    fs::write(chunk.audio, wav)?;
    let offset = chunk.offset;
    let audio = chunk.audio;
    let result = match route {
        Route::Local(model) => run(s, m, model, chunk).await.map(Some),
        Route::Cloud(client, approval) => upload(s, m, &chunk, client, approval).await,
    };
    fs::remove_file(audio)?;
    let Some(mut rows) = result? else {
        return Ok(None);
    };
    if let Some(track) = sparse {
        track.restore(&mut rows, offset);
    }
    if on_device {
        split_introductions(&mut rows, &samples, offset);
    }
    align_speech(&mut rows, &samples, offset);
    if mic {
        trim_mic_edges(&mut rows, &samples, offset, &capture.playback_rms);
    }
    Ok(Some(rows))
}

pub(super) async fn transcribe(
    s: &MeetingsApp,
    m: &mut Meeting,
    approval: &scribe::Approval,
) -> Result<()> {
    let client = if matches!(approval, scribe::Approval::Local) {
        None
    } else {
        Scribe::new(scribe::ENDPOINT.into()).ok()
    };
    transcribe_with(s, m, approval, client).await
}

async fn transcribe_with(
    s: &MeetingsApp,
    m: &mut Meeting,
    approval: &scribe::Approval,
    mut client: Option<Scribe>,
) -> Result<()> {
    if client.is_none() {
        // Asked before the phase changes. The answer can take a moment, and
        // nobody should see a download that turns out not to be needed.
        nano::helper(s).await;
    }
    m.phase = Phase::Downloading;
    s.save(m)?;
    let mut local = if client.is_none() {
        scribe::Processing::Local.record(m, s)?;
        Some(Engine::choose(s).await?)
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
        let bytes = fs::read(&import)?;
        let pcm = wav_pcm(&bytes)?;
        m.duration_ms = pcm.len() as u64 / 32;
        // Upload only PCM samples. A user-supplied WAV can contain metadata
        // and extra bytes outside the audio range Arca accepted.
        let wav = folder.join("part.wav");
        let mut frame = 0;
        let mut declined = false;
        while frame < pcm.len() / 2 {
            let on_device = declined || client.is_none();
            let end = (frame + CHUNK_SAMPLES).min(pcm.len() / 2);
            let mut samples: Vec<_> = pcm[frame * 2..end * 2]
                .as_chunks::<2>()
                .0
                .iter()
                .copied()
                .map(i16::from_le_bytes)
                .collect();
            let count = chunk_length(&samples, on_device, end < pcm.len() / 2);
            samples.truncate(count);
            let chunk = Chunk {
                audio: &wav,
                channel: None,
                offset: (frame / 16) as i64,
            };
            let audio = DecoderAudio {
                samples,
                reduced_playback: false,
                playback_rms: Vec::new(),
            };
            let route = if on_device {
                Route::Local(&mut local)
            } else {
                Route::Cloud(&mut client, approval)
            };
            let rows = transcribe_chunk(s, m, route, chunk, audio).await?;
            declined = rows.is_none();
            if let Some(rows) = rows {
                segments.extend(rows);
                frame += count;
            }
        }
    } else {
        let sessions = OwnerSessions::open_existing(&s.chat.state, "desktop")?;
        let dir = sessions.open_prepared(&m.id.to_string())?;
        let artifacts = RecordingArtifacts::open_finished(dir.path())?;
        m.duration_ms = artifacts.elapsed().as_millis() as u64;
        let wav = folder.join("part.wav");
        for (offset, part) in artifacts.timeline() {
            for file in part.iter().filter(|f| f.frames > 0) {
                let pcm = RecordingPcm::open(std::slice::from_ref(&file.path))
                    .map_err(|_| Failure("could not read capture"))?;
                // Bound memory for long meetings and retain sample-exact timestamps.
                let mut frame = 0;
                let mut declined = false;
                while frame < pcm.total_samples() {
                    let on_device = declined || client.is_none();
                    let len = (pcm.total_samples() - frame).min(CHUNK_SAMPLES as u64);
                    let mut captured = read_capture(&pcm, frame, len, on_device).await?;
                    let count = chunk_length(
                        &captured.samples,
                        on_device,
                        frame + len < pcm.total_samples(),
                    );
                    captured.samples.truncate(count);
                    let channel = match file.channel {
                        Channel::Microphone => "mic",
                        Channel::SystemAudio => "system",
                    };
                    let chunk = Chunk {
                        audio: &wav,
                        channel: Some(channel),
                        offset: ((offset + frame) / 16) as i64,
                    };
                    let route = if on_device {
                        Route::Local(&mut local)
                    } else {
                        Route::Cloud(&mut client, approval)
                    };
                    let rows = transcribe_chunk(s, m, route, chunk, captured).await?;
                    declined = rows.is_none();
                    if let Some(rows) = rows {
                        segments.extend(rows);
                        frame += count as u64;
                    }
                }
            }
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

// whisper.cpp can stop on a partial byte token in a text field. Match
// the streaming decoder's replacement character, but still require the
// document, offsets and all other fields to parse normally.
fn read_whisper(path: &FsPath) -> Result<Whisper> {
    let bytes = fs::read(path)?;
    serde_json::from_str(&String::from_utf8_lossy(&bytes))
        .map_err(|_| Failure("invalid speech result"))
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
    let result = read_whisper(&output);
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
    /// Answers one window and keeps the worker in its slot for the next one.
    pub(super) async fn decode(
        s: &MeetingsApp,
        slot: &mut Option<Self>,
        pcm: &[u8],
        allow_download: bool,
    ) -> Result<Value> {
        let mut worker = Self::open(s, slot.take(), allow_download).await?;
        let mut reply = worker.transcribe(pcm).await;
        if reply.is_err() {
            // The idle expiry can win the race between try_wait and write.
            // Decoding local PCM has no externally visible side effects.
            drop(worker);
            worker = Self::open(s, None, allow_download).await?;
            reply = worker.transcribe(pcm).await;
        }
        if reply.is_err()
            && installed_model(s).is_some()
            && matches!(Engine::installed(s).await, Some(Engine::Nano(_)))
        {
            // Nano starts on this Mac but fails. Whisper stays in the slot,
            // so the next windows go straight to it.
            eprintln!("Arca speech: Nano failed twice, using Whisper");
            drop(worker);
            worker = Self::whisper(s, false).await?;
            reply = worker.transcribe(pcm).await;
        }
        let reply = reply?;
        *slot = Some(worker);
        Ok(reply)
    }

    async fn open(s: &MeetingsApp, cached: Option<Self>, allow_download: bool) -> Result<Self> {
        if let Some(mut worker) = cached
            && worker.child.try_wait()?.is_none()
        {
            return Ok(worker);
        }
        let engine = match Engine::installed(s).await {
            Some(engine) => engine,
            None if allow_download => Engine::choose(s).await?,
            None => return Err(Failure("no local speech model")),
        };
        if let Engine::Nano(nano) = &engine {
            match Self::start(&mut nano.live()).await {
                Ok(worker) => return Ok(worker),
                Err(e) => eprintln!("Arca speech: trying Whisper ({})", e.0),
            }
        }
        Self::whisper(s, allow_download).await
    }

    async fn whisper(s: &MeetingsApp, allow_download: bool) -> Result<Self> {
        let exe = decoder(s).ok_or(Failure("missing speech engine"))?;
        let weights = if allow_download {
            model(&s.model_dir).await?
        } else {
            installed_model(s).ok_or(Failure("no local speech model"))?
        };
        Self::start(Command::new(exe).arg(weights)).await
    }

    async fn start(command: &mut Command) -> Result<Self> {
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
        nano::phrases(reply)
    }
}

/// Whisper's persistent decoder.
fn decoder(s: &MeetingsApp) -> Option<PathBuf> {
    let exe = s
        .chat
        .binary
        .parent()?
        .parent()?
        .join("whisper/talk-decoder");
    exe.is_file().then_some(exe)
}

/// Checking availability never downloads or warms a second decoder.
pub(super) async fn local_ready(s: &MeetingsApp) -> bool {
    Engine::installed(s).await.is_some()
}

/// What the first captions on this Mac would download.
pub(super) async fn live_download(s: &MeetingsApp) -> Option<u64> {
    if local_ready(s).await {
        None
    } else if nano::helper(s).await.is_some() {
        Some(nano::BYTES)
    } else {
        decoder(s).map(|_| MODEL_BYTES)
    }
}

pub(super) async fn prepare_live(s: &MeetingsApp) -> Result<()> {
    if live_download(s).await.is_some() {
        Engine::choose(s).await?;
    }
    if !local_ready(s).await {
        return Err(Failure("no local speech engine"));
    }
    Ok(())
}

fn installed_model(s: &MeetingsApp) -> Option<PathBuf> {
    let path = s.model_dir.join("large-v3-turbo-q5_0.bin");
    path.metadata()
        .is_ok_and(|meta| meta.is_file() && meta.len() == MODEL_BYTES)
        .then_some(path)
}

pub(super) async fn prepare(State(s): State<MeetingsApp>) -> Result<Json<bool>> {
    let mut slot = s.talk_worker.lock().await;
    *slot = Some(TalkDecoder::open(&s, slot.take(), true).await?);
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
    let mut result = TalkDecoder::decode(&s, &mut slot, pcm, true).await?;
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
        let words = read_whisper(&path).unwrap().transcription;
        assert_eq!(words[0].text, "갱신� Pro");
        assert_eq!(words[1].text, "금요일까지");
        fs::write(&path, &bytes[..bytes.len() - 1]).unwrap();
        assert!(
            read_whisper(&path).is_err(),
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
}
