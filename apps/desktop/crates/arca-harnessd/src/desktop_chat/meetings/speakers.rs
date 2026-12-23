use super::*;
use arca_audio::{
    Channel, OwnerSessions, RecordingArtifacts,
    transcribe::{RecordingPcm, encode_wav},
};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap},
    io::{Seek, SeekFrom, Write},
};

/// Local diarizer state. Only the effective per-turn label crosses the relay,
/// not local annotation IDs, audio or voice profiles.
#[derive(Default, Serialize, Deserialize)]
pub(super) struct Annotations {
    names: BTreeMap<String, String>,
    voices: BTreeMap<String, Speaker>,
    turns: BTreeMap<String, String>,
    // Archived turns can have different labels for one speaker identity.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    turn_names: BTreeMap<String, String>,
}

pub(in crate::desktop_chat) const FILE_NAME: &str = "speakers.json";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ArchivedSpeaker {
    key: String,
    name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Speaker {
    id: String,
    name: Option<String>,
    #[serde(default)]
    edited: bool,
    fallback: Fallback,
    number: Option<usize>,
}

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Fallback {
    Microphone,
    System,
    Mixed,
    Numbered,
}

#[derive(Clone, Copy, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
enum Availability {
    Ready,
    Processing,
    NoAudio,
    NoEngine,
    NoTranscript,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct View {
    revision: String,
    turns: Vec<Speaker>,
    editable: bool,
    resplit: Availability,
}

fn annotate_segments(m: &Meeting, speakers: &[Speaker]) -> Value {
    let mut segments = json!(m.segments);
    for (segment, speaker) in segments
        .as_array_mut()
        .expect("segment list")
        .iter_mut()
        .zip(speakers)
    {
        if let Some(name) = &speaker.name {
            segment["speaker"] = json!(name);
        } else if let Some(number) = speaker.number {
            segment["speakerNumber"] = json!(number);
        }
    }
    segments
}

impl View {
    pub(super) fn segments(&self, m: &Meeting) -> Value {
        annotate_segments(m, &self.turns)
    }
}

/// Plain-text row menu reads do not load audio or check model resources.
pub(super) fn export_segments(s: &Meetings, m: &Meeting) -> Result<Value> {
    Ok(annotate_segments(
        m,
        &resolved(m, &keys(m), &load(s, m.id)?),
    ))
}

fn digest(value: &impl Serialize) -> String {
    format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(value).expect("speaker values serialize"))
    )
}

pub(super) fn source(channel: Option<&str>) -> Fallback {
    match channel {
        Some("mic" | "microphone") => Fallback::Microphone,
        Some("system" | "systemAudio") => Fallback::System,
        _ => Fallback::Mixed,
    }
}

fn content_key(segment: &Segment) -> String {
    digest(&(
        segment.start_ms,
        segment.end_ms,
        &segment.text,
        source(segment.channel.as_deref()),
    ))
}

fn keys(m: &Meeting) -> Vec<String> {
    let mut counts = HashMap::<_, usize>::new();
    m.segments
        .iter()
        .map(|segment| {
            let key = content_key(segment);
            let count = counts.entry(key.clone()).or_default();
            let ordinal = *count;
            *count += 1;
            format!("{key}:{ordinal}")
        })
        .collect()
}

pub(super) fn archive_annotations(
    m: &Meeting,
    speakers: Vec<Option<ArchivedSpeaker>>,
) -> Option<Annotations> {
    if speakers.iter().all(Option::is_none) {
        return None;
    }
    let mut annotations = Annotations::default();
    for ((segment, key), attribution) in m.segments.iter().zip(keys(m)).zip(speakers) {
        let Some(attribution) = attribution else {
            continue;
        };
        let id = format!("swift:{}", digest(&(m.id, attribution.key)));
        let name = attribution.name;
        let voice = annotations
            .voices
            .entry(id.clone())
            .or_insert_with(|| Speaker {
                id: id.clone(),
                name: Some(name.clone()),
                edited: false,
                fallback: source(segment.channel.as_deref()),
                number: None,
            });
        if voice.name.as_ref() != Some(&name) {
            annotations.turn_names.insert(key.clone(), name);
        }
        annotations.turns.insert(key, id);
    }
    Some(annotations)
}

fn wire_key(turn: &Value) -> Option<String> {
    Some(content_key(&Segment {
        start_ms: (turn["start"].as_f64()? * 1000.).round() as i64,
        end_ms: (turn["end"].as_f64()? * 1000.).round() as i64,
        text: turn["text"].as_str()?.into(),
        channel: turn["channelRaw"].as_str().map(str::to_owned),
    }))
}

fn wire_turns(turns: &[Value]) -> BTreeMap<String, &Value> {
    let mut counts = HashMap::<_, usize>::new();
    turns
        .iter()
        .filter_map(|turn| {
            let key = wire_key(turn)?;
            let ordinal = counts.entry(key.clone()).or_default();
            let key = format!("{key}:{ordinal}");
            *ordinal += 1;
            Some((key, turn))
        })
        .collect()
}

fn inherited(m: &Meeting) -> BTreeMap<String, &Value> {
    sync::wire(m)
        .and_then(|wire| wire["segments"].as_array())
        .map_or_else(BTreeMap::new, |turns| wire_turns(turns))
}

pub(super) fn project(s: &Meetings, m: &Meeting) -> Vec<Value> {
    let keys = keys(m);
    let annotations = load(s, m.id).unwrap_or_default();
    let resolved = resolved(m, &keys, &annotations);
    let inherited = inherited(m);
    m.segments.iter().zip(keys).zip(resolved).map(|((segment, key), speaker)| {
        let channel = match source(segment.channel.as_deref()) {
            Fallback::Microphone => "microphone",
            Fallback::System => "systemAudio",
            _ => "mixed",
        };
        let mut turn = json!({"start":segment.start_ms as f64 / 1000., "end":segment.end_ms as f64 / 1000.,
                                "text":segment.text,"channelRaw":channel,"isFinal":true});
        let stored = inherited.get(&key);
        if let Some(name) = speaker.name.or_else(|| speaker.number.map(|n| format!("Speaker {n}"))) {
            turn["speakerName"] = json!(name);
            // Scoped to this transcript; do not expose internal diarizer identity.
            turn["speakerKey"] = stored.and_then(|turn| turn["speakerKey"].as_str())
                .map_or_else(|| json!(digest(&(m.id, &speaker.id))), |key| json!(key));
        }
        turn
    }).collect()
}

pub(super) fn merge_wire(wire: &mut Value, previous: &Value, inherit_names: bool) {
    let Some(old) = previous["segments"].as_array() else {
        return;
    };
    let Some(rows) = wire["segments"].as_array_mut() else {
        return;
    };
    let old = wire_turns(old);
    let mut counts = HashMap::<_, usize>::new();
    for turn in rows {
        let Some(key) = wire_key(turn) else { continue };
        let ordinal = counts.entry(key.clone()).or_default();
        let previous = old
            .get(&format!("{key}:{ordinal}"))
            .and_then(|v| v.as_object());
        *ordinal += 1;
        if let Some(previous) = previous
            && let Some(turn) = turn.as_object_mut()
        {
            for (key, value) in previous {
                if inherit_names || !matches!(key.as_str(), "speakerName" | "speakerKey") {
                    turn.entry(key.clone()).or_insert_with(|| value.clone());
                }
            }
        }
    }
}

pub(super) fn apply_wire_labels(
    s: &Meetings,
    m: &Meeting,
    incoming: &Value,
    previous: &Value,
) -> Result<Option<Annotations>> {
    let Some(incoming) = incoming["segments"].as_array() else {
        return Ok(None);
    };
    let Some(previous) = previous["segments"].as_array() else {
        return Ok(None);
    };
    let mut annotations = load(s, m.id)?;
    let keys = keys(m);
    let incoming = wire_turns(incoming);
    let previous = wire_turns(previous);
    let mut renamed = BTreeMap::new();
    for (key, speaker) in keys.iter().zip(resolved(m, &keys, &annotations)) {
        if !(speaker.edited || annotations.turns.contains_key(key)) {
            continue;
        }
        let Some(before) = previous.get(key) else {
            continue;
        };
        let Some(after) = incoming.get(key) else {
            continue;
        };
        let Some(name) = after["speakerName"]
            .as_str()
            .map(str::trim)
            .filter(|name| !name.is_empty())
        else {
            continue;
        };
        if before["speakerName"].as_str() == Some(name) {
            continue;
        }
        if name.chars().any(char::is_control) || name.chars().count() > 120 {
            return Err(Failure("invalid speaker name"));
        }
        if renamed
            .insert(speaker.id, name)
            .is_some_and(|old| old != name)
        {
            return Err(Failure("conflicting speaker names"));
        }
    }
    if !renamed.is_empty() {
        annotations
            .names
            .extend(renamed.into_iter().map(|(id, name)| (id, name.to_owned())));
        return Ok(Some(annotations));
    }
    Ok(None)
}

fn path(s: &Meetings, id: Uuid) -> PathBuf {
    s.folder(id).join(FILE_NAME)
}

fn load(s: &Meetings, id: Uuid) -> Result<Annotations> {
    let path = path(s, id);
    if path.try_exists()? {
        read(&path)
    } else {
        Ok(Annotations::default())
    }
}

fn resolved(m: &Meeting, keys: &[String], annotations: &Annotations) -> Vec<Speaker> {
    let inherited = inherited(m);
    m.segments
        .iter()
        .zip(keys)
        .map(|(segment, key)| {
            let fallback = source(segment.channel.as_deref());
            let mut speaker = annotations
                .turns
                .get(key)
                .and_then(|id| annotations.voices.get(id))
                .cloned()
                .unwrap_or_else(|| {
                    let stored = inherited.get(key);
                    let label = stored.and_then(|turn| turn["speakerName"].as_str());
                    let speaker_key = stored.and_then(|turn| turn["speakerKey"].as_str());
                    let fallback_id = match fallback {
                        Fallback::Microphone => "source:mic",
                        Fallback::System => "source:system",
                        _ => "source:mixed",
                    };
                    let local_fallback = sync::locally_authored(m)
                        && speaker_key.is_some_and(|key| key == digest(&(m.id, fallback_id)));
                    let name = label.or(speaker_key).filter(|name| !name.trim().is_empty());
                    let id = match speaker_key.or(name) {
                        Some(key) if !local_fallback => format!("stored:{}", digest(&key)),
                        _ => fallback_id.to_owned(),
                    };
                    Speaker {
                        id,
                        name: name.filter(|_| !local_fallback).map(str::to_owned),
                        edited: false,
                        fallback,
                        number: None,
                    }
                });
            if let Some(name) = annotations.names.get(&speaker.id) {
                speaker.name = Some(name.clone());
                speaker.edited = true;
            } else if let Some(name) = annotations.turn_names.get(key) {
                speaker.name = Some(name.clone());
            }
            speaker
        })
        .collect()
}

/// Only explicit edits that still apply to a turn in this transcript.
pub(in crate::desktop_chat) fn confirmed_names(meeting: &Value, path: &FsPath) -> Vec<String> {
    let Ok(annotations) = read::<Annotations>(path) else {
        return vec![];
    };
    let Ok(m) = Meeting::deserialize(meeting) else {
        return vec![];
    };
    resolved(&m, &keys(&m), &annotations)
        .into_iter()
        .filter(|speaker| speaker.edited)
        .filter_map(|speaker| speaker.name)
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}

fn editable(m: &Meeting) -> bool {
    !m.segments.is_empty()
        && matches!(
            m.phase,
            Phase::Complete | Phase::TranscriptReady | Phase::Failed
        )
}

fn resources(s: &Meetings) -> Option<(PathBuf, PathBuf)> {
    let resources = s.chat.binary.parent()?.parent()?.join("speaker-diarizer");
    let binary = resources.join("arca-speaker-diarizer");
    let models = resources.join("models");
    use std::os::unix::fs::PermissionsExt;
    let ready = binary
        .metadata()
        .is_ok_and(|file| file.is_file() && file.permissions().mode() & 0o111 != 0)
        && models.join("plda-parameters.json").is_file()
        && ["Segmentation", "FBank", "Embedding", "PldaRho"]
            .into_iter()
            .all(|name| {
                models
                    .join(format!("{name}.mlmodelc/coremldata.bin"))
                    .is_file()
            });
    ready.then_some((binary, models))
}

enum Audio {
    Import(PathBuf),
    Capture {
        artifacts: RecordingArtifacts,
        channel: Channel,
    },
}

fn local_audio(s: &Meetings, m: &Meeting) -> Option<Audio> {
    use std::os::unix::fs::MetadataExt;
    let folder = s.folder(m.id);
    let import = folder.join("import.wav");
    if import.symlink_metadata().is_ok_and(|metadata| {
        metadata.is_file()
            && metadata.len() > 44
            && folder
                .symlink_metadata()
                .is_ok_and(|dir| dir.is_dir() && metadata.uid() == dir.uid())
    }) && m
        .segments
        .iter()
        .any(|segment| source(segment.channel.as_deref()) == Fallback::Mixed)
    {
        return Some(Audio::Import(import));
    }
    let sessions = OwnerSessions::open_existing(&s.chat.state, "desktop").ok()?;
    let dir = sessions.open_prepared(&m.id.to_string()).ok()?;
    let artifacts = RecordingArtifacts::open_finished(dir.path()).ok()?;
    let channel = [
        (Channel::Microphone, Fallback::Microphone),
        (Channel::SystemAudio, Fallback::System),
    ]
    .into_iter()
    .find(|&(channel, track)| {
        artifacts
            .files
            .iter()
            .any(|file| file.channel == channel && file.frames > 0)
            && m.segments
                .iter()
                .any(|segment| source(segment.channel.as_deref()) == track)
    })?
    .0;
    Some(Audio::Capture { artifacts, channel })
}

fn view(s: &Meetings, m: &Meeting, annotations: &Annotations) -> View {
    let keys = keys(m);
    let turns = resolved(m, &keys, annotations);
    let resplit = if m.segments.is_empty() {
        Availability::NoTranscript
    } else if !editable(m) {
        Availability::Processing
    } else if local_audio(s, m).is_none() {
        Availability::NoAudio
    } else if resources(s).is_none() {
        Availability::NoEngine
    } else {
        Availability::Ready
    };
    View {
        revision: digest(&(&keys, &turns)),
        turns,
        editable: editable(m),
        resplit,
    }
}

pub(super) fn detail(s: &Meetings, m: &Meeting) -> Result<View> {
    Ok(view(s, m, &load(s, m.id)?))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Rename {
    revision: String,
    speaker_id: String,
    name: String,
}

pub(super) async fn rename(
    State(s): State<MeetingsApp>,
    Path(id): Path<Uuid>,
    Json(request): Json<Rename>,
) -> Result<Json<View>> {
    let _guard = s.worker.lock().await;
    let m = s.get(id)?;
    let mut annotations = load(&s, id)?;
    let before = view(&s, &m, &annotations);
    if !before.editable || before.revision != request.revision {
        return Err(Failure("speaker transcript changed"));
    }
    if !before
        .turns
        .iter()
        .any(|speaker| speaker.id == request.speaker_id)
    {
        return Err(Failure("speaker is not part of this transcript"));
    }
    let name = request.name.trim();
    if name.chars().count() > 120 || name.chars().any(char::is_control) {
        return Err(Failure("invalid speaker name"));
    }
    if name.is_empty() {
        annotations.names.remove(&request.speaker_id);
    } else {
        annotations
            .names
            .insert(request.speaker_id, name.to_owned());
    }
    save(&s, id, &annotations)?;
    s.refresh_index(&m)?;
    Ok(Json(view(&s, &m, &annotations)))
}

const TEMP_PREFIX: &str = "speaker-work-";
const TEMP_LEN: usize = 24;

fn work_file(folder: &FsPath, suffix: &str) -> Result<tempfile::NamedTempFile> {
    Ok(tempfile::Builder::new()
        .prefix(TEMP_PREFIX)
        .rand_bytes(TEMP_LEN)
        .suffix(suffix)
        .tempfile_in(folder)?)
}

pub(super) fn is_work_file(name: &str) -> bool {
    name.strip_prefix(TEMP_PREFIX)
        .and_then(|name| {
            name.strip_suffix(".wav")
                .or_else(|| name.strip_suffix(".tmp"))
        })
        .is_some_and(|id| {
            id.len() == TEMP_LEN && id.bytes().all(|byte| byte.is_ascii_alphanumeric())
        })
}

pub(super) fn save(s: &Meetings, id: Uuid, annotations: &Annotations) -> Result<()> {
    let mut output = work_file(&s.folder(id), ".tmp")?;
    serde_json::to_writer(output.as_file_mut(), annotations)
        .map_err(|_| Failure("could not serialize speakers"))?;
    output.as_file().sync_all()?;
    output
        .persist(path(s, id))
        .map_err(|_| Failure("could not save speakers"))?;
    Ok(())
}

#[derive(Deserialize)]
pub(super) struct Resplit {
    revision: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase", tag = "status")]
pub(super) enum Outcome {
    Split { count: usize },
    NoVoices,
    NamesConflict,
}

pub(super) async fn resplit(
    State(s): State<MeetingsApp>,
    Path(id): Path<Uuid>,
    Json(request): Json<Resplit>,
) -> Result<Json<Outcome>> {
    let _split = s
        .speaker_worker
        .try_lock()
        .map_err(|_| Failure("speaker separation is busy"))?;
    let m = s.get(id)?;
    let annotations = load(&s, id)?;
    let before = view(&s, &m, &annotations);
    if before.revision != request.revision || before.resplit != Availability::Ready {
        return Err(Failure("speaker separation is unavailable"));
    }
    let (binary, models) = resources(&s).ok_or(Failure("local diarizer is unavailable"))?;
    let audio = local_audio(&s, &m).ok_or(Failure("local recording audio is unavailable"))?;
    let folder = s.folder(id);
    let prepared = tokio::task::spawn_blocking(move || prepare(&folder, audio))
        .await
        .map_err(|_| Failure("could not prepare recording audio"))??;
    let output = tokio::process::Command::new(binary)
        .arg(models)
        .arg(prepared.path())
        .kill_on_drop(true)
        .stderr(std::process::Stdio::null())
        .output()
        .await?;
    if !output.status.success() {
        return Err(Failure("local diarizer failed"));
    }
    let spans = serde_json::from_slice::<Vec<Span>>(&output.stdout)
        .map_err(|_| Failure("invalid local diarizer result"))?;

    // Recognition, retries and sync may finish while the helper is running.
    // Only write if these are still the exact turns and names we started with.
    let _guard = s.worker.lock().await;
    let m = s.get(id)?;
    let mut annotations = load(&s, id)?;
    let latest = view(&s, &m, &annotations);
    if !latest.editable || before.revision != latest.revision {
        return Err(Failure("speaker transcript changed"));
    }
    let result = assign(&m, &prepared, &spans, &before.turns, &mut annotations);
    match result {
        Assignment::NoVoices => Ok(Json(Outcome::NoVoices)),
        Assignment::NamesConflict => Ok(Json(Outcome::NamesConflict)),
        Assignment::Split(count) => {
            save(&s, id, &annotations)?;
            s.refresh_index(&m)?;
            Ok(Json(Outcome::Split { count }))
        }
    }
}

struct Prepared {
    input: PathBuf,
    // Keep the private temporary file alive until its final reader exits.
    _temp: Option<tempfile::NamedTempFile>,
    track: Fallback,
    ranges: Vec<std::ops::Range<i64>>,
}

impl Prepared {
    fn path(&self) -> &FsPath {
        &self.input
    }
}

fn prepare(folder: &FsPath, audio: Audio) -> Result<Prepared> {
    let (artifacts, channel) = match audio {
        Audio::Import(input) => {
            let length = inference::wav_duration(&fs::read(&input)?)? as i64;
            return Ok(Prepared {
                input,
                _temp: None,
                track: Fallback::Mixed,
                ranges: std::iter::once(0..length).collect(),
            });
        }
        Audio::Capture { artifacts, channel } => (artifacts, channel),
    };
    let track = if channel == Channel::Microphone {
        Fallback::Microphone
    } else {
        Fallback::System
    };
    let mut output = work_file(folder, ".wav")?;
    let mut offset = 0;
    let mut final_frame = 0;
    let mut ranges = Vec::new();
    let mut header = encode_wav(&[]).map_err(|_| Failure("could not initialize WAV"))?;
    let header_len = header.len() as u64;
    for part in artifacts.files.chunk_by(|a, b| a.part == b.part) {
        if let Some(file) = part
            .iter()
            .find(|file| file.channel == channel && file.frames > 0)
        {
            let pcm = RecordingPcm::open(std::slice::from_ref(&file.path))
                .map_err(|_| Failure("could not read capture"))?;
            if file.frames != pcm.total_samples() {
                return Err(Failure("recording audio changed"));
            }
            final_frame = offset + file.frames;
            if final_frame >= u64::from((u32::MAX - 36) / 2) {
                return Err(Failure("recording audio exceeds WAV limit"));
            }
            output.seek(SeekFrom::Start(header_len + offset * 2))?;
            for start in (0..file.frames).step_by(16000 * 16) {
                let samples = pcm
                    .read(start, (file.frames - start).min(16000 * 16))
                    .map_err(|_| Failure("could not read capture"))?;
                let bytes: Vec<u8> = samples.into_iter().flat_map(i16::to_le_bytes).collect();
                output.write_all(&bytes)?;
            }
            ranges.push((offset / 16) as i64..(final_frame.div_ceil(16)) as i64);
        }
        // Same whole-millisecond per-part offset as Whisper. A sub-ms tail
        // can overlap the start of the next part by less than 16 samples.
        offset += part
            .iter()
            .map(|file| file.frames)
            .max()
            .unwrap_or_default()
            / 16
            * 16;
    }
    let bytes = (final_frame * 2) as u32;
    header[4..8].copy_from_slice(&(bytes + 36).to_le_bytes());
    header[40..44].copy_from_slice(&bytes.to_le_bytes());
    output.seek(SeekFrom::Start(0))?;
    output.write_all(&header)?;
    output.as_file().set_len(header_len + u64::from(bytes))?;
    output.flush()?;
    Ok(Prepared {
        input: output.path().to_owned(),
        _temp: Some(output),
        track,
        ranges,
    })
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Span {
    voice: String,
    start_ms: i64,
    end_ms: i64,
}

enum Assignment {
    Split(usize),
    NoVoices,
    NamesConflict,
}

fn assign(
    m: &Meeting,
    input: &Prepared,
    spans: &[Span],
    previous: &[Speaker],
    annotations: &mut Annotations,
) -> Assignment {
    let spans: Vec<_> = spans
        .iter()
        .filter(|span| !span.voice.is_empty() && span.start_ms >= 0 && span.end_ms > span.start_ms)
        .flat_map(|span| {
            input.ranges.iter().filter_map(move |range| {
                let start = span.start_ms.max(range.start);
                let end = span.end_ms.min(range.end);
                (start < end).then_some((span.voice.as_str(), start, end))
            })
        })
        .collect();
    let mut candidates = Vec::with_capacity(m.segments.len());
    let keys = keys(m);
    for segment in &m.segments {
        let selected = source(segment.channel.as_deref()) == input.track
            && segment.end_ms > segment.start_ms
            && input
                .ranges
                .iter()
                .any(|range| range.start < segment.end_ms && segment.start_ms < range.end);
        let mut cover = BTreeMap::<&str, i64>::new();
        if selected {
            for &(voice, start, end) in &spans {
                let start = segment.start_ms.max(start);
                let end = segment.end_ms.min(end);
                if start < end {
                    *cover.entry(voice).or_default() += end - start;
                }
            }
        }
        // Ignore equal coverage rather than attaching the words to an arbitrary voice.
        candidates.push(
            cover
                .iter()
                .max_by_key(|&(_, n)| n)
                .and_then(|(&voice, n)| {
                    (cover.values().filter(|other| *other == n).count() == 1).then_some(voice)
                }),
        );
    }
    let mut groups = BTreeMap::<&str, Vec<usize>>::new();
    for (index, candidate) in candidates.iter().enumerate() {
        if let Some(voice) = candidate {
            groups.entry(voice).or_default().push(index);
        }
    }
    if groups.is_empty() {
        return Assignment::NoVoices;
    }

    // Do not transfer manual or inherited names when more than one cluster
    // claims them, or when a cluster crosses two named identities.
    let mut seen = BTreeMap::<&str, BTreeSet<&str>>::new();
    for (&voice, indices) in &groups {
        for &index in indices {
            seen.entry(previous[index].id.as_str())
                .or_default()
                .insert(voice);
        }
    }
    let mut ordered: Vec<_> = groups.iter().collect();
    ordered.sort_by_key(|(_, indices)| {
        indices
            .iter()
            .map(|&index| (m.segments[index].start_ms, index))
            .min()
    });
    let mut next_number = annotations
        .voices
        .values()
        .filter_map(|voice| voice.number)
        .max()
        .unwrap_or(0)
        + 1;
    let mut updated = vec![];
    let inherited = inherited(m);
    for (_, indices) in ordered {
        let old: BTreeMap<_, _> = indices
            .iter()
            .map(|&index| (&previous[index].id, &previous[index]))
            .collect();
        let named: Vec<_> = old
            .values()
            .copied()
            .filter(|speaker| annotations.names.contains_key(&speaker.id))
            .collect();
        if named.len() > 1
            || named
                .first()
                .is_some_and(|speaker| seen[speaker.id.as_str()].len() > 1)
        {
            return Assignment::NamesConflict;
        }
        let reuse = named.first().copied().or_else(|| {
            (old.len() == 1)
                .then(|| *old.values().next().unwrap())
                .filter(|speaker| {
                    seen[speaker.id.as_str()].len() == 1
                        && (speaker.name.is_some() || speaker.number.is_some() || groups.len() == 1)
                })
        });
        let speaker = if let Some(speaker) = reuse {
            annotations
                .voices
                .get(&speaker.id)
                .cloned()
                .unwrap_or_else(|| {
                    let mut base = speaker.clone();
                    // Store only a baseline name here, never the user's override.
                    base.edited = false;
                    base.name = indices.iter().find_map(|&index| {
                        (previous[index].id == base.id)
                            .then(|| {
                                inherited.get(&keys[index]).and_then(|turn| {
                                    turn["speakerName"]
                                        .as_str()
                                        .or_else(|| turn["speakerKey"].as_str())
                                        .map(str::to_owned)
                                })
                            })
                            .flatten()
                    });
                    base
                })
        } else {
            let id = format!("voice:{}", Uuid::new_v4());
            let number = next_number;
            next_number += 1;
            Speaker {
                id,
                name: None,
                edited: false,
                fallback: Fallback::Numbered,
                number: Some(number),
            }
        };
        updated.push((speaker, indices));
    }
    for (speaker, indices) in updated {
        for &index in indices {
            let key = &keys[index];
            if annotations.turns.get(key) != Some(&speaker.id) {
                annotations.turn_names.remove(key);
            }
            annotations.turns.insert(key.clone(), speaker.id.clone());
        }
        annotations.voices.insert(speaker.id.clone(), speaker);
    }
    Assignment::Split(groups.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use arca_audio::{
        Recording,
        fake::{FixtureSource, ManualClock},
    };
    use tempfile::tempdir;

    fn segment(start_ms: i64, end_ms: i64, channel: Option<&str>, text: &str) -> Segment {
        Segment {
            start_ms,
            end_ms,
            channel: channel.map(str::to_owned),
            text: text.into(),
        }
    }

    fn request(revision: String, speaker_id: &str, name: &str) -> Json<Rename> {
        Json(Rename {
            revision,
            speaker_id: speaker_id.into(),
            name: name.into(),
        })
    }

    #[tokio::test]
    async fn legacy_rename_is_scoped_by_id_and_survives_reopen_without_wire_changes() {
        let folder = tempdir().unwrap();
        let open = || {
            super::super::tests::service_with(
                folder.path(),
                share::Share::new(Arc::new(share::Offline)),
            )
        };
        let s = open();
        let mut m = super::super::tests::fixture(&s);
        m.phase = Phase::Complete;
        m.segments = vec![
            segment(0, 2000, Some("mic"), "First"),
            segment(2000, 3000, Some("system"), "Second"),
            segment(4000, 5000, Some("mic"), "Third"),
        ];
        s.save(&m).unwrap();
        let original = fs::read(s.folder(m.id).join("meeting.json")).unwrap();
        let initial = detail(&s, &m).unwrap();
        assert!(initial.resplit == Availability::NoAudio);
        let Json(first) = rename(
            State(s.clone()),
            Path(m.id),
            request(initial.revision.clone(), "source:mic", " Computer audio "),
        )
        .await
        .unwrap();
        assert!(
            rename(
                State(s.clone()),
                Path(m.id),
                request(initial.revision, "source:system", "Stale")
            )
            .await
            .is_err()
        );
        let Json(second) = rename(
            State(s.clone()),
            Path(m.id),
            request(first.revision, "source:system", "Another person"),
        )
        .await
        .unwrap();
        assert_ne!(second.turns[0].id, second.turns[1].id);
        assert_eq!(second.turns[0].name.as_deref(), Some("Computer audio"));
        drop(s);
        let reopened = open();
        let restored = detail(&reopened, &reopened.get(m.id).unwrap()).unwrap();
        assert_eq!(
            restored
                .turns
                .iter()
                .map(|speaker| speaker.name.as_deref())
                .collect::<Vec<_>>(),
            [
                Some("Computer audio"),
                Some("Another person"),
                Some("Computer audio")
            ]
        );
        assert_eq!(
            fs::read(reopened.folder(m.id).join("meeting.json")).unwrap(),
            original
        );
    }

    #[tokio::test]
    async fn swift_roster_and_speaker_labels_are_preserved_and_speaker_edits_revise_wire() {
        use base64::{Engine, engine::general_purpose::STANDARD};
        let folder = tempdir().unwrap();
        let s = super::super::tests::service_with(
            folder.path(),
            share::Share::new(Arc::new(share::Offline)),
        );
        let id = Uuid::new_v4();
        let wire = json!({
            "uid": id, "title":"Fixture", "stateRaw":"ready", "createdAt":1796580600000u64,"duration":5,
            "participants":[{"name":"Rae","email":"rae@example.test","origin":"typed"}],
            "segments":[
                {"start":0,"end":2,"text":"First","channelRaw":"microphone","speakerKey":"Rae"},
                {"start":2,"end":3,"text":"Second","channelRaw":"systemAudio","speakerKey":"System"},
                {"start":3,"end":5,"text":"Third","channelRaw":"systemAudio"}
            ]
        });
        let bytes = serde_json::to_vec(&wire).unwrap();
        let _ = sync::exchange(State(s.clone()), Json(json!({"shareAuthorityV1":true,"op":"put","uid":id,"size":bytes.len(),"data":STANDARD.encode(bytes),"upload":Uuid::new_v4()}))).await.unwrap();
        let m = s.get(id).unwrap();
        let view = detail(&s, &m).unwrap();
        let revision = sync::manifest(&s, &m);
        assert_eq!(view.turns[0].name.as_deref(), Some("Rae"));
        assert_ne!(view.turns[1].id, view.turns[2].id);
        let Json(after) = rename(
            State(s.clone()),
            Path(id),
            request(view.revision, &view.turns[0].id, "Renamed"),
        )
        .await
        .unwrap();
        assert_eq!(after.turns[0].name.as_deref(), Some("Renamed"));
        let persisted = s.get(id).unwrap();
        let revised = sync::manifest(&s, &persisted).unwrap();
        assert_ne!(Some(revised.clone()), revision);
        let reply = sync::exchange(
            State(s.clone()),
            Json(json!({"shareAuthorityV1":true,"op":"get","uid":id,"rev":revised["rev"]})),
        )
        .await
        .unwrap()
        .0;
        let updated: Value =
            serde_json::from_slice(&STANDARD.decode(reply["data"].as_str().unwrap()).unwrap())
                .unwrap();
        assert_eq!(updated["participants"][0]["email"], "rae@example.test");
        assert_eq!(updated["segments"][0]["speakerName"], "Renamed");
        assert_eq!(updated["segments"][0]["speakerKey"], "Rae");
    }

    #[tokio::test]
    async fn rerun_uses_the_bundled_helper_and_keeps_words_times_and_saved_names() {
        use std::os::unix::fs::PermissionsExt;
        let folder = tempdir().unwrap();
        // The resources sit two levels above the daemon binary, as in the app bundle.
        let state = folder.path().join("Resources/harnessd");
        fs::create_dir_all(&state).unwrap();
        let s =
            super::super::tests::service_with(&state, share::Share::new(Arc::new(share::Offline)));
        let resources = folder.path().join("Resources/speaker-diarizer");
        let models = resources.join("models");
        for name in ["Segmentation", "FBank", "Embedding", "PldaRho"] {
            fs::create_dir_all(models.join(format!("{name}.mlmodelc"))).unwrap();
            fs::write(
                models.join(format!("{name}.mlmodelc/coremldata.bin")),
                b"fixture",
            )
            .unwrap();
        }
        fs::write(models.join("plda-parameters.json"), b"{}").unwrap();
        let helper = resources.join("arca-speaker-diarizer");
        fs::write(&helper, "#!/bin/sh\nprintf '%s' '[{\"voice\":\"S2\",\"startMs\":0,\"endMs\":1000},{\"voice\":\"S1\",\"startMs\":1000,\"endMs\":2000},{\"voice\":\"S2\",\"startMs\":2000,\"endMs\":3000}]'\n").unwrap();
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();

        let mut m = super::super::tests::fixture(&s);
        m.phase = Phase::Complete;
        m.segments = vec![
            segment(0, 1000, None, "First"),
            segment(1000, 2000, None, "Second"),
            segment(2000, 3000, None, "Third"),
        ];
        s.save(&m).unwrap();
        fs::write(
            s.folder(m.id).join("import.wav"),
            encode_wav(&vec![0; 48_000]).unwrap(),
        )
        .unwrap();
        let before = detail(&s, &m).unwrap();
        assert!(before.resplit == Availability::Ready);
        let Json(named) = rename(
            State(s.clone()),
            Path(m.id),
            request(before.revision, "source:mixed", "Rae"),
        )
        .await
        .unwrap();
        let Json(outcome) = resplit(
            State(s.clone()),
            Path(m.id),
            Json(Resplit {
                revision: named.revision.clone(),
            }),
        )
        .await
        .unwrap();
        assert!(matches!(outcome, Outcome::NamesConflict));
        let after = detail(&s, &s.get(m.id).unwrap()).unwrap();
        let names: Vec<_> = after
            .turns
            .iter()
            .map(|speaker| speaker.name.as_deref())
            .collect();
        // The single named identity cannot be given to two voices: the run is refused instead.
        assert_eq!(names, [Some("Rae"); 3]);

        let Json(reset) = rename(
            State(s.clone()),
            Path(m.id),
            request(after.revision, "source:mixed", ""),
        )
        .await
        .unwrap();
        let Json(outcome) = resplit(
            State(s.clone()),
            Path(m.id),
            Json(Resplit {
                revision: reset.revision.clone(),
            }),
        )
        .await
        .unwrap();
        assert!(matches!(outcome, Outcome::Split { count: 2 }));
        let split = detail(&s, &s.get(m.id).unwrap()).unwrap();
        assert_eq!(split.turns[0].id, split.turns[2].id);
        assert_ne!(split.turns[0].id, split.turns[1].id);
        assert_eq!(
            split
                .turns
                .iter()
                .map(|speaker| speaker.number)
                .collect::<Vec<_>>(),
            [Some(1), Some(2), Some(1)]
        );
        assert!(
            resplit(
                State(s.clone()),
                Path(m.id),
                Json(Resplit {
                    revision: reset.revision
                })
            )
            .await
            .is_err()
        );
        let persisted = s.get(m.id).unwrap();
        assert_eq!(digest(&persisted.segments), digest(&m.segments));
    }

    #[test]
    fn a_real_capture_keeps_track_gaps_and_whisper_offsets_instead_of_mixing_audio() {
        let folder = tempdir().unwrap();
        let sessions = OwnerSessions::open(folder.path(), "desktop").unwrap();
        let owner = sessions.create(&Uuid::new_v4().to_string()).unwrap();
        // Written as capture lays it out. A part without microphone audio, like the second, is in
        // recordings from before system audio had to wait for the microphone.
        let track = |part: &str, name: &str, frames: usize, value: i16| {
            let part = owner.path().join(part);
            fs::create_dir_all(&part).unwrap();
            let mut caf = [&b"caff\0\x01\0\0desc"[..], &32u64.to_be_bytes()].concat();
            caf.extend(16000f64.to_be_bytes());
            caf.extend(b"lpcm");
            caf.extend([2u32, 2, 1, 1, 16].iter().flat_map(|v| v.to_be_bytes()));
            caf.extend(b"data");
            caf.extend(u64::MAX.to_be_bytes());
            caf.extend(0u32.to_be_bytes());
            caf.extend(vec![value; frames].iter().flat_map(|v| v.to_le_bytes()));
            fs::write(part.join(name), caf).unwrap();
        };
        for (part, mic, value, system) in [
            ("", 16, 16384, 47),
            ("part-1", 0, 0, 48),
            ("part-2", 16, -16384, 16),
        ] {
            track(part, "microphone.caf", mic, value);
            track(part, "systemAudio.caf", system, 8192);
        }
        let mut recording = Recording::new(
            Box::new(FixtureSource::new([])),
            None,
            Box::new(ManualClock::default()),
        );
        recording.recover(&owner).unwrap();
        let artifacts = recording.stop().unwrap();
        let audio = prepare(
            folder.path(),
            Audio::Capture {
                artifacts,
                channel: Channel::Microphone,
            },
        )
        .unwrap();
        assert_eq!(audio.ranges, [0..1, 5..6]);
        let path = audio.path().to_owned();
        let wav = fs::read(&path).unwrap();
        let frames: Vec<i16> = wav[44..]
            .as_chunks::<2>()
            .0
            .iter()
            .copied()
            .map(i16::from_le_bytes)
            .collect();
        assert_eq!(&frames[..16], &[16384; 16]);
        assert_eq!(&frames[16..80], &[0; 64]);
        assert_eq!(&frames[80..], &[-16384; 16]);
        drop(audio);
        assert!(!path.exists());
    }

    #[test]
    fn mixed_audio_uses_model_spans_and_never_rewrites_transcript_or_guesses_conflicting_names() {
        let folder = tempdir().unwrap();
        let s = super::super::tests::service_with(
            folder.path(),
            share::Share::new(Arc::new(share::Offline)),
        );
        let mut m = super::super::tests::fixture(&s);
        m.segments = vec![
            segment(0, 1000, None, "First"),
            segment(1000, 2000, None, "Second"),
            segment(2000, 3000, None, "Third"),
            segment(1000, 2000, Some("system"), "Remote"),
            segment(4000, 5000, None, "No model coverage"),
        ];
        let original = digest(&m.segments);
        let wav = s.folder(m.id).join("import.wav");
        fs::write(&wav, encode_wav(&vec![0; 80_000]).unwrap()).unwrap();
        let prepared = prepare(folder.path(), local_audio(&s, &m).unwrap()).unwrap();
        let span = |voice: &str, start_ms, end_ms| Span {
            voice: voice.into(),
            start_ms,
            end_ms,
        };
        let spans = [
            span("S2", 0, 1000),
            span("S1", 1000, 2000),
            span("S2", 2000, 3000),
        ];
        let mut annotations = Annotations::default();
        let old = resolved(&m, &keys(&m), &annotations);
        assert!(matches!(
            assign(&m, &prepared, &spans, &old, &mut annotations),
            Assignment::Split(2)
        ));
        let separated = resolved(&m, &keys(&m), &annotations);
        assert_eq!(separated[0].id, separated[2].id);
        assert_ne!(separated[0].id, separated[1].id);
        assert_eq!(separated[3..], old[3..]);
        for speaker in &separated[..2] {
            annotations
                .names
                .insert(speaker.id.clone(), "Same visible name".into());
        }
        let names = resolved(&m, &keys(&m), &annotations);
        assert!(matches!(
            assign(&m, &prepared, &spans, &names, &mut annotations),
            Assignment::Split(2)
        ));
        assert_eq!(names, resolved(&m, &keys(&m), &annotations));
        let collapsed = [span("S3", 0, 3000)];
        assert!(matches!(
            assign(&m, &prepared, &collapsed, &names, &mut annotations),
            Assignment::NamesConflict
        ));
        assert!(matches!(
            assign(&m, &prepared, &[], &names, &mut annotations),
            Assignment::NoVoices
        ));
        assert_eq!(names, resolved(&m, &keys(&m), &annotations));
        assert_eq!(digest(&m.segments), original);
    }
}
