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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    analysis: Option<Analysis>,
    names: BTreeMap<String, String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pending_rename_from: Option<String>,
    voices: BTreeMap<String, Speaker>,
    turns: BTreeMap<String, String>,
    // Suggestions use existing voices for display. They never enter `turns`.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    uncertain_turns: BTreeMap<String, String>,
    // Archived turns can have different labels for one speaker identity.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    turn_names: BTreeMap<String, String>,
    // Display corrections stay on this Mac. Neither relay labels nor a fresh
    // clustering pass may turn a single-line correction into a group rename.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    corrections: BTreeMap<String, Correction>,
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
    #[serde(skip_deserializing, skip_serializing_if = "std::ops::Not::not")]
    uncertain: bool,
    #[serde(skip_deserializing, skip_serializing_if = "Option::is_none")]
    corrected_from: Option<Original>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
struct Original {
    number: Option<usize>,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Correction {
    Voice(String),
    Name(String),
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

#[derive(Clone, Copy, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Analysis {
    Complete,
    NoVoices,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct View {
    #[serde(skip_serializing_if = "Option::is_none")]
    analysis: Option<Analysis>,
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
        if speaker.uncertain {
            segment["speakerUncertain"] = json!(true);
        }
    }
    segments
}

impl View {
    pub(super) fn segments(&self, m: &Meeting) -> Value {
        annotate_segments(m, &self.turns)
    }
}

/// The turns and the labelled transcript for the row menu's plain text.
/// These reads do not load audio or check model resources.
pub(super) fn export(s: &Meetings, m: &Meeting, local: bool) -> Result<(Value, Value)> {
    let annotations = load(s, m.id)?;
    let keys = keys(m);
    let mut turns = resolved(m, &keys, &annotations);
    if local {
        correct_labels(&mut turns, &keys, &annotations);
        show_uncertain(&mut turns, &keys, &annotations);
    }
    Ok((json!(turns), annotate_segments(m, &turns)))
}

/// Keep the UI's meeting-local ordinals, never names, recording keys or
/// diarizer IDs. A channel alone is not evidence that two turns share a voice.
pub(super) fn ordinals(s: &Meetings, m: &Meeting) -> Vec<Option<usize>> {
    let Ok(annotations) = load(s, m.id) else {
        return Vec::new();
    };
    if annotations.turns.is_empty() {
        return Vec::new();
    }
    let keys = keys(m);
    if !annotations.corrections.is_empty() {
        let mut turns = resolved(m, &keys, &annotations);
        correct_labels(&mut turns, &keys, &annotations);
        return turns.iter().map(|voice| voice.number).collect();
    }
    keys.iter()
        .map(|key| annotations.voices.get(annotations.turns.get(key)?)?.number)
        .collect()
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
                corrected_from: None,
                fallback: source(segment.channel.as_deref()),
                number: None,
                uncertain: false,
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
        speaker_name(name)?;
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
                    let source_key = speaker_key.filter(|key| key.starts_with("source:"));
                    let local_fallback =
                        speaker_key.is_some_and(|key| key == digest(&(m.id, fallback_id)));
                    let name = label.or(speaker_key).filter(|name| !name.trim().is_empty());
                    let id = if let Some(key) = source_key {
                        key.to_owned()
                    } else {
                        match speaker_key.or(name) {
                            Some(key) if !local_fallback => format!("stored:{}", digest(&key)),
                            _ => fallback_id.to_owned(),
                        }
                    };
                    Speaker {
                        id,
                        name: name.filter(|_| !local_fallback).map(str::to_owned),
                        edited: false,
                        corrected_from: None,
                        fallback,
                        number: None,
                        uncertain: false,
                    }
                });
            if let Some(name) = annotations.names.get(&speaker.id) {
                speaker.name = (!name.is_empty()).then(|| name.clone());
                speaker.edited = true;
            } else if let Some(name) = annotations.turn_names.get(key) {
                speaker.name = Some(name.clone());
            }
            speaker
        })
        .collect()
}

fn editable(m: &Meeting) -> bool {
    !m.segments.is_empty()
        && matches!(
            m.phase,
            Phase::Complete | Phase::TranscriptReady | Phase::Failed
        )
}

pub(super) fn resources(s: &Meetings) -> Option<(PathBuf, PathBuf)> {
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
    capture_audio(s, m, &[Channel::Microphone, Channel::SystemAudio])
}

fn capture_audio(s: &Meetings, m: &Meeting, channels: &[Channel]) -> Option<Audio> {
    let sessions = OwnerSessions::open_existing(&s.chat.state, "desktop").ok()?;
    let dir = sessions.open_prepared(&m.id.to_string()).ok()?;
    let artifacts = RecordingArtifacts::open_finished(dir.path()).ok()?;
    let channel = channels.iter().copied().find(|&channel| {
        let track = match channel {
            Channel::Microphone => Fallback::Microphone,
            Channel::SystemAudio => Fallback::System,
        };
        artifacts
            .files
            .iter()
            .any(|file| file.channel == channel && file.frames > 0)
            && m.segments
                .iter()
                .any(|segment| source(segment.channel.as_deref()) == track)
    })?;
    Some(Audio::Capture { artifacts, channel })
}

pub(super) fn separating(s: &Meetings, id: Uuid) -> bool {
    s.separating
        .lock()
        .is_ok_and(|pending| pending.contains(&id))
}

/// Marks a meeting whose speaker numbers are still being worked out, until the
/// new ones are saved or the attempt ends in any other way.
struct Separating(MeetingsApp, Uuid);

impl Separating {
    fn mark(s: &MeetingsApp, id: Uuid) -> Result<Self> {
        s.separating
            .lock()
            .map_err(|_| Failure("speaker state unavailable"))?
            .insert(id);
        Ok(Self(s.clone(), id))
    }
}

impl Drop for Separating {
    fn drop(&mut self) {
        if let Ok(mut pending) = self.0.separating.lock() {
            pending.remove(&self.1);
        }
    }
}

fn view(s: &Meetings, m: &Meeting, annotations: &Annotations, pending: bool) -> View {
    let keys = keys(m);
    let turns = resolved(m, &keys, annotations);
    let resplit = if m.segments.is_empty() {
        Availability::NoTranscript
    } else if !editable(m) || pending {
        Availability::Processing
    } else if local_audio(s, m).is_none() {
        Availability::NoAudio
    } else if resources(s).is_none() {
        Availability::NoEngine
    } else {
        Availability::Ready
    };
    View {
        analysis: annotations.analysis,
        revision: digest(&(&keys, &turns, &annotations.corrections)),
        turns,
        editable: editable(m),
        resplit,
    }
}

pub(super) fn ownership_turns(s: &Meetings, m: &Meeting) -> Result<Vec<(String, Option<String>)>> {
    let annotations = load(s, m.id)?;
    let keys = keys(m);
    let inherited = inherited(m);
    Ok(keys
        .iter()
        .zip(resolved(m, &keys, &annotations))
        .map(|(key, speaker)| {
            let named = speaker.edited
                || annotations.turn_names.contains_key(key)
                || inherited
                    .get(key)
                    .is_some_and(|turn| turn["speakerName"].is_string());
            let name = if speaker.id.starts_with("source:") {
                None
            } else {
                annotations
                    .names
                    .get(&speaker.id)
                    .cloned()
                    .or(speaker.name.filter(|_| named))
            };
            (speaker.id, name)
        })
        .collect())
}

pub(super) fn name_voice(s: &Meetings, id: Uuid, voice: &str, name: &str) -> Result<()> {
    let mut annotations = load(s, id)?;
    annotations.names.insert(voice.to_owned(), name.to_owned());
    save(s, id, &annotations)
}

pub(super) fn detail(s: &Meetings, m: &Meeting) -> Result<View> {
    display(s, m, false)
}

fn correct_labels(turns: &mut [Speaker], keys: &[String], annotations: &Annotations) {
    if annotations.corrections.is_empty() {
        return;
    }
    // Resolve only voices still present in the underlying transcript. Never
    // chain two edits, and never reuse a number after a different split.
    let mut voices = HashMap::new();
    for speaker in turns.iter().filter(|s| s.number.is_some()) {
        voices
            .entry(speaker.id.clone())
            .or_insert_with(|| speaker.clone());
    }
    for (turn, key) in turns.iter_mut().zip(keys) {
        let Some(correction) = annotations.corrections.get(key) else {
            continue;
        };
        let original = Original {
            number: turn.number,
        };
        match correction {
            Correction::Voice(id) => {
                let Some(voice) = voices.get(id) else {
                    continue;
                };
                *turn = voice.clone();
            }
            Correction::Name(name) => {
                turn.id = format!("turn:{}", digest(key));
                turn.name = Some(name.clone());
                turn.edited = false;
                turn.number = None;
                turn.fallback = Fallback::Mixed;
            }
        }
        turn.corrected_from = Some(original);
    }
}

fn show_uncertain(turns: &mut [Speaker], keys: &[String], annotations: &Annotations) {
    for (turn, key) in turns.iter_mut().zip(keys) {
        if turn.number.is_none()
            && turn.name.is_none()
            && turn.corrected_from.is_none()
            && let Some(voice) = annotations.uncertain_turns.get(key)
            && let Some(speaker) = annotations.voices.get(voice)
        {
            // Keep the original identity and source for the existing rename action.
            turn.name = annotations
                .names
                .get(voice)
                .or(speaker.name.as_ref())
                .cloned();
            turn.number = speaker.number;
            turn.uncertain = true;
        }
    }
}

pub(super) fn display(s: &Meetings, m: &Meeting, local: bool) -> Result<View> {
    // Read the flag before the file. A pass that finishes between these
    // reads can cost one extra poll, but never leave stale labels marked ready.
    let pending = separating(s, m.id);
    let annotations = load(s, m.id)?;
    let mut result = view(s, m, &annotations, pending);
    if local && (!annotations.corrections.is_empty() || !annotations.uncertain_turns.is_empty()) {
        let keys = keys(m);
        correct_labels(&mut result.turns, &keys, &annotations);
        show_uncertain(&mut result.turns, &keys, &annotations);
    }
    Ok(result)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct TurnEdit {
    revision: String,
    segment: usize,
    speaker_id: String,
    // A reset requires explicit null rather than a missing field.
    #[serde(deserialize_with = "Deserialize::deserialize")]
    choice: Option<Correction>,
}

pub(super) async fn correct_turn(
    State(s): State<MeetingsApp>,
    Path(id): Path<Uuid>,
    phone: Option<Extension<super::super::idle::FromPhone>>,
    Json(request): Json<TurnEdit>,
) -> Result<Json<()>> {
    require_local(phone)?;
    let busy = || Failure("speaker edit busy");
    // A summary or an answer in progress was given the current numbers.
    let _action = s.recording_action.try_lock().map_err(|_| busy())?;
    let _guard = s.worker.try_lock().map_err(|_| busy())?;
    let m = s.get(id)?;
    let mut annotations = load(&s, id)?;
    let mut before = view(&s, &m, &annotations, separating(&s, id));
    if !before.editable || before.revision != request.revision {
        return Err(Failure("speaker transcript changed"));
    }
    let keys = keys(&m);
    let key = keys
        .get(request.segment)
        .ok_or(Failure("invalid transcript line"))?;
    let choice = match request.choice {
        Some(Correction::Voice(target)) => {
            if !before
                .turns
                .iter()
                .any(|turn| turn.id == target && turn.number.is_some())
            {
                return Err(Failure("speaker is not part of this transcript"));
            }
            (target != before.turns[request.segment].id).then_some(Correction::Voice(target))
        }
        Some(Correction::Name(name)) => {
            let name = speaker_name(&name)?;
            if name.is_empty() {
                return Err(Failure("invalid speaker name"));
            }
            Some(Correction::Name(name.to_owned()))
        }
        None => None,
    };
    correct_labels(&mut before.turns, &keys, &annotations);
    if before.turns[request.segment].id != request.speaker_id {
        return Err(Failure("speaker transcript changed"));
    }
    if let Some(choice) = choice {
        annotations.corrections.insert(key.clone(), choice);
    } else {
        annotations.corrections.remove(key);
    }
    save(&s, id, &annotations)?;
    Ok(Json(()))
}

fn speaker_name(input: &str) -> Result<&str> {
    let name = input.trim();
    if name.chars().count() > 120 || name.chars().any(char::is_control) {
        return Err(Failure("invalid speaker name"));
    }
    Ok(name)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Rename {
    revision: String,
    speaker_id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    mine: bool,
}

fn save_voice_effects(s: &Meetings, mut m: Meeting) -> Result<()> {
    if m.notes.is_some() && sync::locally_authored(&m) && !m.is_swift_import() {
        notes::persist(s, &mut m)?;
        return s.save(&m);
    }
    if m.relay.is_some() && !sync::locally_authored(&m) {
        sync::filing::file(s, &mut m)?;
        return s.save(&m);
    }
    s.refresh_index(&m)
}

pub(super) async fn rename(
    State(s): State<MeetingsApp>,
    Path(id): Path<Uuid>,
    Json(request): Json<Rename>,
) -> Result<Json<View>> {
    let _guard = s
        .worker
        .try_lock()
        .map_err(|_| Failure("speaker edit busy"))?;
    let mut m = s.get(id)?;
    let mut annotations = load(&s, id)?;
    let before = view(&s, &m, &annotations, separating(&s, id));
    if !before.editable {
        return Err(Failure("speaker transcript changed"));
    }
    if annotations.pending_rename_from.is_some() {
        let replay = annotations.pending_rename_from.as_deref() == Some(request.revision.as_str())
            && annotations
                .names
                .get(&request.speaker_id)
                .is_some_and(|name| {
                    name == if request.mine {
                        "Me"
                    } else {
                        request.name.trim()
                    }
                });
        save_voice_effects(&s, m)?;
        m = s.get(id)?;
        annotations.pending_rename_from = None;
        save(&s, id, &annotations)?;
        if replay {
            return Ok(Json(before));
        }
    }
    if before.revision != request.revision {
        return Err(Failure("speaker transcript changed"));
    }
    if !before
        .turns
        .iter()
        .any(|speaker| speaker.id == request.speaker_id)
    {
        return Err(Failure("speaker is not part of this transcript"));
    }
    let name = if request.mine {
        if request.speaker_id.starts_with("source:") {
            return Err(Failure("choose a separated voice"));
        }
        // Me is the ledger owner's reserved voice label, independent of profile spelling.
        "Me"
    } else {
        speaker_name(&request.name)?
    };
    if !name.is_empty()
        && notes::anonymous_name(&s, m.participants.as_deref().unwrap_or_default(), name)?
    {
        return Err(Failure("enter a person's name"));
    }
    annotations.pending_rename_from = Some(request.revision);
    annotations
        .names
        .insert(request.speaker_id, name.to_owned());
    save(&s, id, &annotations)?;
    let updated = view(&s, &m, &annotations, separating(&s, id));
    save_voice_effects(&s, m)?;
    annotations.pending_rename_from = None;
    save(&s, id, &annotations)?;
    Ok(Json(updated))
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

/// Drop the audio copies of an analysis that was cut off with the app. Nothing
/// reads them again, and audio retention only knows the recording itself.
pub(super) fn remove_work_files(folder: &FsPath) {
    for file in fs::read_dir(folder).into_iter().flatten().flatten() {
        if file.file_name().to_str().is_some_and(is_work_file)
            && file.file_type().is_ok_and(|kind| kind.is_file())
            && fs::remove_file(file.path()).is_err()
        {
            eprintln!("Could not remove an unfinished speaker analysis");
        }
    }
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
    let busy = || Failure("speaker separation is busy");
    let split = s.speaker_worker.try_lock().map_err(|_| busy())?;
    let m = s.get(id)?;
    let mut annotations = load(&s, id)?;
    let before = view(&s, &m, &annotations, separating(&s, id));
    if before.revision != request.revision || before.resplit != Availability::Ready {
        return Err(Failure("speaker separation is unavailable"));
    }
    // A summary or an answer in progress was given the current numbers, and one
    // that starts later waits for the mark. Holding the lock itself for the whole
    // analysis would also block questions about other meetings.
    let action = s.recording_action.try_lock().map_err(|_| busy())?;
    let _mark = Separating::mark(&s, id)?;
    drop(action);
    let result = analyze(&s, &m, &before.turns, &mut annotations).await?;
    // Automatic analysis already holds the meetings worker. Never wait on
    // that worker with the diarizer locked.
    drop(split);
    // Recognition, retries and sync may finish while the helper is running.
    // Only write if these are still the exact turns and names we started with.
    let _guard = s.worker.lock().await;
    let m = s.get(id)?;
    let latest = detail(&s, &m)?;
    if !latest.editable || before.revision != latest.revision {
        return Err(Failure("speaker transcript changed"));
    }
    match result {
        Assignment::NoVoices => Ok(Json(Outcome::NoVoices)),
        Assignment::NamesConflict => Ok(Json(Outcome::NamesConflict)),
        Assignment::Split(count) => {
            let present = keys(&m)
                .into_iter()
                .filter_map(|k| annotations.turns.get(&k))
                .collect::<BTreeSet<_>>();
            annotations.corrections.retain(|key, edit| match edit {
                Correction::Name(_) => true,
                Correction::Voice(target) => {
                    present.contains(target) && annotations.turns.get(key) != Some(target)
                }
            });
            annotations.analysis = Some(Analysis::Complete);
            save(&s, id, &annotations)?;
            save_voice_effects(&s, m)?;
            Ok(Json(Outcome::Split { count }))
        }
    }
}

/// Wait briefly for label evidence for the first summary. On a slower Mac
/// the same analysis can finish later, without restarting the helper or
/// regenerating a note. Summary retries never run the diarizer again.
pub(super) async fn after_transcription(
    s: &MeetingsApp,
    m: &Meeting,
    labels: &[live::Label],
) -> Result<()> {
    let budget = Duration::from_secs((m.duration_ms / 20_000).clamp(10, 120));
    separate_with_budget(s, m, labels, budget).await
}

async fn separate_with_budget(
    s: &MeetingsApp,
    m: &Meeting,
    labels: &[live::Label],
    budget: Duration,
) -> Result<()> {
    if m.segments.is_empty()
        || separating(s, m.id)
        || path(s, m.id).try_exists()?
        || resources(s).is_none()
    {
        return Ok(());
    }
    let id = m.id;
    let app = s.clone();
    // Snapshot before yielding the meeting worker. A queued analysis
    // must not silently adopt a later transcript as its input.
    let original = s.get(id)?;
    if original.segments != m.segments {
        return Err(Failure("speaker transcript changed"));
    }
    let labels = labels.to_vec();
    let mut pass = tokio::spawn(async move {
        let _split = app.speaker_worker.lock().await;
        let mut annotations = Annotations::default();
        let previous = resolved(&original, &keys(&original), &annotations);
        let result = analyze(&app, &original, &previous, &mut annotations).await?;
        annotations.analysis = Some(match result {
            Assignment::Split(_) => {
                preserve_numbers(&original, &mut annotations, &labels);
                Analysis::Complete
            }
            Assignment::NoVoices => Analysis::NoVoices,
            Assignment::NamesConflict => return Err(Failure("speaker names conflict")),
        });
        Ok((original, annotations))
    });
    match tokio::time::timeout(budget, &mut pass).await {
        Ok(result) => {
            // process_notes still owns the meetings worker here.
            let (_, annotations) = result.map_err(|_| Failure("local diarizer failed"))??;
            save(s, id, &annotations)
        }
        Err(_) => {
            let mark = Separating::mark(s, id)?;
            let app = s.clone();
            tokio::spawn(async move {
                let _mark = mark;
                // Never wait for the global writer while holding speaker_worker.
                let result = match pass.await {
                    Ok(Ok((original, annotations))) => {
                        let _guard = app.worker.lock().await;
                        save_late_analysis(&app, &original, annotations)
                    }
                    _ => Err(Failure("local diarizer failed")),
                };
                if result.is_err() {
                    eprintln!("Local speaker analysis unavailable, keeping channel labels");
                }
            });
            Ok(())
        }
    }
}

fn save_late_analysis(
    s: &Meetings,
    original: &Meeting,
    mut annotations: Annotations,
) -> Result<()> {
    let latest = s.get(original.id)?;
    if !editable(&latest)
        || latest.created_at != original.created_at
        || latest.is_swift_import()
        || latest.relay.is_some()
        || latest.segments != original.segments
        || local_audio(s, &latest).is_none()
    {
        return Ok(());
    }
    // A manual group name or another analysis takes precedence. A private
    // single-turn alias is keyed by transcript content and can survive a split.
    let edits = load(s, latest.id)?;
    if edits.analysis.is_some()
        || !edits.names.is_empty()
        || !edits.voices.is_empty()
        || !edits.turns.is_empty()
        || !edits.turn_names.is_empty()
    {
        return Ok(());
    }
    annotations.corrections = edits.corrections;
    save(s, latest.id, &annotations)?;
    s.refresh_index(&latest)
}

/// A live number is a display hint only. Keep the saved clustering intact.
/// Require distinct matching captions and turns, and a two-way majority:
/// neither a short interjection nor a split or merge should rename a guest.
fn preserve_numbers(m: &Meeting, a: &mut Annotations, labels: &[live::Label]) {
    if labels.is_empty()
        || a.voices
            .values()
            .any(|v| v.number.is_none() || v.name.is_some() || v.edited)
    {
        return;
    }
    let mut rows: Vec<_> = m
        .segments
        .iter()
        .zip(keys(m))
        .filter_map(|(row, key)| {
            let n = a.voices.get(a.turns.get(&key)?)?.number?;
            Some((row, n))
        })
        .collect();
    rows.sort_unstable_by_key(|(row, _)| row.start_ms);
    let mut by_live = BTreeMap::<usize, i64>::new();
    let mut by_saved = BTreeMap::<usize, i64>::new();
    let mut matches = BTreeMap::<_, (i64, BTreeSet<usize>)>::new();
    for label in labels {
        let track = source(Some(label.channel));
        if track == Fallback::Mixed || !(1..=a.voices.len().max(32)).contains(&label.number) {
            continue;
        }
        let before = rows.partition_point(|(row, _)| row.start_ms < label.end_ms);
        let mut hits = rows[..before]
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, (row, _))| source(row.channel.as_deref()) == track)
            .take_while(|(_, (row, _))| row.end_ms > label.start_ms)
            .filter_map(|(i, (row, n))| {
                let ms = row.end_ms.min(label.end_ms) - row.start_ms.max(label.start_ms);
                (ms >= 500 && ms * 3 >= (label.end_ms - label.start_ms) * 2).then_some((i, *n, ms))
            });
        if let Some((i, n, ms)) = hits.next()
            && hits.next().is_none()
        {
            *by_live.entry(label.number).or_default() += ms;
            *by_saved.entry(n).or_default() += ms;
            let (duration, turns) = matches.entry((n, label.number)).or_default();
            *duration += ms;
            turns.insert(i);
        }
    }
    let mut numbers = BTreeMap::new();
    for ((n, live), (ms, turns)) in matches {
        if turns.len() >= 2 && ms >= 1800 && ms * 3 >= 2 * by_saved[&n].max(by_live[&live]) {
            numbers.insert(n, live);
        }
    }
    if numbers.is_empty() {
        return;
    }
    // Keep unaffected numbers. Give displaced voices the lowest free
    // number in their original order, independent of random local IDs.
    let mut used: BTreeSet<_> = numbers.values().copied().collect();
    let original: BTreeSet<_> = a.voices.values().filter_map(|v| v.number).collect();
    for &n in &original {
        if !numbers.contains_key(&n) && used.insert(n) {
            numbers.insert(n, n);
        }
    }
    let mut unused = (1..).filter(|n| !used.contains(n));
    for n in original {
        numbers
            .entry(n)
            .or_insert_with(|| unused.next().expect("finite voices"));
    }
    for voice in a.voices.values_mut() {
        voice.number = voice.number.map(|n| numbers[&n]);
    }
}

fn track_timings(segments: &[Segment], track: Fallback) -> Vec<[i64; 2]> {
    let mut ranges: Vec<_> = segments
        .iter()
        .filter(|seg| source(seg.channel.as_deref()) == track)
        .map(|seg| [seg.start_ms, seg.end_ms])
        .collect();
    ranges.sort_unstable();
    ranges
}

fn change_timings(segments: &[Segment], track: Fallback) -> Vec<[i64; 2]> {
    let mut rows: Vec<_> = segments
        .iter()
        .filter(|row| source(row.channel.as_deref()) == track)
        .collect();
    rows.sort_unstable_by_key(|row| (row.start_ms, row.end_ms));
    rows.windows(2)
        .filter(|r| (0..=3000).contains(&r[1].start_ms.saturating_sub(r[0].end_ms)))
        .filter(|r| notes::identity::change_between(&r[0].text, &r[1].text))
        .map(|r| [r[0].start_ms, r[1].start_ms])
        .collect()
}

fn write_timings(output: impl std::io::Write, segments: &[Segment], track: Fallback) -> Result<()> {
    let turns = track_timings(segments, track);
    let changes = change_timings(segments, track);
    let remote = track == Fallback::System;
    if !remote && changes.is_empty() {
        serde_json::to_writer(output, &turns)
    } else {
        serde_json::to_writer(
            output,
            &json!({"turns":turns, "changes":changes, "remote":remote}),
        )
    }
    .map_err(|_| Failure("could not prepare speaker timing"))
}

fn nemotron_fallback(stderr: &[u8]) -> Option<&'static str> {
    stderr
        .split(|&byte| byte == b'\n')
        .find_map(|line| match line {
            b"arca-nemotron-fallback:checksum" => Some("checksum"),
            b"arca-nemotron-fallback:load" => Some("load"),
            b"arca-nemotron-fallback:inference" => Some("inference"),
            b"arca-nemotron-fallback:untrusted" => Some("untrusted"),
            _ => None,
        })
}

async fn analyze(
    s: &Meetings,
    m: &Meeting,
    previous: &[Speaker],
    annotations: &mut Annotations,
) -> Result<Assignment> {
    let (binary, models) = resources(s).ok_or(Failure("local diarizer is unavailable"))?;
    let mut audio = local_audio(s, m).ok_or(Failure("local recording audio is unavailable"))?;
    let mut count = 0;
    loop {
        let folder = s.folder(m.id);
        let prepared = tokio::task::spawn_blocking(move || prepare(&folder, audio))
            .await
            .map_err(|_| Failure("could not prepare recording audio"))??;
        // A cold Core ML load can take tens of seconds before inference and a possible fallback.
        let limit = Duration::from_secs((m.duration_ms / 3000).clamp(75, 1200));
        // Only timestamps and a system-audio flag cross stdin. An unnamed file
        // avoids the command line limit and a full pipe if the helper exits early.
        let mut timing = tempfile::tempfile_in(s.folder(m.id))?;
        write_timings(&mut timing, &m.segments, prepared.track)?;
        timing.rewind()?;
        let output = tokio::time::timeout(
            limit,
            tokio::process::Command::new(&binary)
                .arg(&models)
                .arg(prepared.path())
                .arg("--turns")
                .stdin(timing)
                .kill_on_drop(true)
                .output(),
        )
        .await
        .map_err(|_| Failure("local diarizer timed out"))??;
        let fallback = nemotron_fallback(&output.stderr);
        if let Some(reason) = fallback {
            eprintln!("Arca meetings: Nemotron fallback ({reason})");
        }
        if !output.status.success() {
            return Err(Failure("local diarizer failed"));
        }
        let spans = serde_json::from_slice::<Vec<Span>>(&output.stdout)
            .map_err(|_| Failure("invalid local diarizer result"))?;
        // Voice IDs are local to each invocation. Assign tracks separately,
        // but commit them together only after every track has succeeded.
        match assign(
            m,
            &prepared,
            &spans,
            previous,
            annotations,
            fallback.is_none(),
        ) {
            Assignment::NamesConflict => return Ok(Assignment::NamesConflict),
            Assignment::Split(n) => count += n,
            Assignment::NoVoices => {}
        }
        if prepared.track == Fallback::Microphone
            && let Some(system) = capture_audio(s, m, &[Channel::SystemAudio])
        {
            audio = system;
        } else {
            break;
        }
    }
    Ok(if count == 0 {
        Assignment::NoVoices
    } else {
        Assignment::Split(count)
    })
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
    let mut final_frame = 0;
    let mut ranges = Vec::new();
    let mut header = encode_wav(&[]).map_err(|_| Failure("could not initialize WAV"))?;
    let header_len = header.len() as u64;
    for (offset, part) in artifacts.timeline() {
        // Swift consumes whole-millisecond offsets like Whisper. Round the
        // accumulated start once, retaining any sub-ms tail for the next part.
        let offset = offset / 16 * 16;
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
                    .read_for_recognition(start, (file.frames - start).min(16000 * 16))
                    .map_err(|_| Failure("could not read capture"))?;
                let bytes: Vec<u8> = samples.into_iter().flat_map(i16::to_le_bytes).collect();
                output.write_all(&bytes)?;
            }
            ranges.push((offset / 16) as i64..(final_frame.div_ceil(16)) as i64);
        }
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
    suggest: bool,
) -> Assignment {
    let mut spans: Vec<_> = spans
        .iter()
        .filter(|span| !span.voice.is_empty() && span.start_ms >= 0 && span.end_ms > span.start_ms)
        .flat_map(|span| {
            let begin = input
                .ranges
                .partition_point(|range| range.end <= span.start_ms);
            input.ranges[begin..]
                .iter()
                .take_while(move |range| range.start < span.end_ms)
                .filter_map(move |range| {
                    let start = span.start_ms.max(range.start);
                    let end = span.end_ms.min(range.end);
                    (start < end).then_some((span.voice.as_str(), start, end))
                })
        })
        .collect();
    // Neither a model response nor an imported transcript has to arrive
    // sorted. Walk time once but keep the original indices for citations.
    spans.sort_unstable_by_key(|&(_, start, _)| start);
    let mut order = m
        .segments
        .iter()
        .enumerate()
        .filter(|(_, seg)| {
            source(seg.channel.as_deref()) == input.track && seg.end_ms > seg.start_ms
        })
        .collect::<Vec<_>>();
    order.sort_unstable_by_key(|(_, seg)| seg.start_ms);
    let mut first = 0;
    let mut groups = BTreeMap::<&str, Vec<usize>>::new();
    let mut uncertain = BTreeMap::<&str, Vec<usize>>::new();
    for (index, segment) in order {
        while first < spans.len() && spans[first].2 <= segment.start_ms {
            first += 1;
        }
        let mut cover = BTreeMap::<&str, i64>::new();
        for &(voice, start, end) in &spans[first..] {
            if start >= segment.end_ms {
                break;
            }
            let start = segment.start_ms.max(start);
            let end = segment.end_ms.min(end);
            if start < end {
                *cover.entry(voice).or_default() += end - start;
            }
        }
        // ASR boundaries can include the end of the preceding reply. Do
        // not give a whole sentence to a sliver of speech or a near tie.
        if let Some((&voice, &n)) = cover.iter().max_by_key(|&(_, n)| n) {
            let duration = segment.end_ms.saturating_sub(segment.start_ms);
            let minimum = (duration.min(1200) / 3).max(1);
            if n >= minimum {
                if cover
                    .iter()
                    .all(|(&other, &coverage)| other == voice || coverage * 5 < n * 4)
                {
                    groups.entry(voice).or_default().push(index);
                } else if suggest {
                    uncertain.entry(voice).or_default().push(index);
                }
            }
        }
    }
    let keys = keys(m);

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
    for (&voice, indices) in ordered {
        let old: BTreeMap<_, _> = indices
            .iter()
            .map(|&index| (&previous[index].id, &previous[index]))
            .collect();
        let named: Vec<_> = old
            .values()
            .copied()
            .filter(|speaker| {
                annotations
                    .names
                    .get(&speaker.id)
                    .is_some_and(|name| !name.is_empty())
            })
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
                        && (speaker.name.is_some() || speaker.number.is_some())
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
                corrected_from: None,
                fallback: Fallback::Numbered,
                number: Some(number),
                uncertain: false,
            }
        };
        updated.push((voice, speaker, indices));
    }
    for (segment, key) in m.segments.iter().zip(&keys) {
        if source(segment.channel.as_deref()) == input.track {
            annotations.uncertain_turns.remove(key);
        }
    }
    for (voice, speaker, indices) in updated {
        for &index in indices {
            let key = &keys[index];
            if annotations.turns.get(key) != Some(&speaker.id) {
                annotations.turn_names.remove(key);
            }
            annotations.turns.insert(key.clone(), speaker.id.clone());
        }
        if let Some(indices) = uncertain.get(voice) {
            for &index in indices {
                let key = &keys[index];
                if !annotations.turns.contains_key(key) {
                    annotations
                        .uncertain_turns
                        .insert(key.clone(), speaker.id.clone());
                }
            }
        }
        annotations.voices.insert(speaker.id.clone(), speaker);
    }
    if groups.is_empty() {
        Assignment::NoVoices
    } else {
        Assignment::Split(groups.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arca_audio::{
        Recording,
        fake::{FixtureSource, ManualClock},
    };
    use tempfile::tempdir;

    #[test]
    fn only_an_allowlisted_nemotron_fallback_reason_can_reach_the_log() {
        assert_eq!(
            nemotron_fallback(b"unrelated native log\narca-nemotron-fallback:checksum\n"),
            Some("checksum")
        );
        for message in [
            &b"arca-nemotron-fallback:checksum /private/audio.wav"[..],
            b"arca-nemotron-fallback:other",
            b"prefix arca-nemotron-fallback:load",
        ] {
            assert_eq!(nemotron_fallback(message), None);
        }
    }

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
            mine: false,
        })
    }

    #[test]
    fn long_tracks_can_be_sparse_or_unsorted_and_one_voice_per_device_is_still_distinct() {
        let folder = tempdir().unwrap();
        let s = super::super::tests::service_with(
            folder.path(),
            share::Share::new(Arc::new(share::Offline)),
        );
        let mut m = super::super::tests::fixture(&s);
        m.segments = vec![
            segment(5000, 6500, Some("mic"), "I agree"),
            segment(500, 1900, Some("system"), "Can you take this?"),
            segment(2700, 3600, Some("mic"), "No input here"),
            segment(800, 1800, Some("mic"), "Yes"),
        ];
        let mut a = Annotations::default();
        let old = resolved(&m, &keys(&m), &a);
        let spans = [(5000, 6800), (2500, 3800), (0, 1800)].map(|(start_ms, end_ms)| Span {
            voice: "same local id".into(),
            start_ms,
            end_ms,
        });
        for track in [Fallback::Microphone, Fallback::System] {
            let p = Prepared {
                input: folder.path().into(),
                _temp: None,
                track,
                ranges: vec![0..2100, 4100..6800],
            };
            assert!(matches!(
                assign(&m, &p, &spans, &old, &mut a, false),
                Assignment::Split(1)
            ));
        }
        let turns = resolved(&m, &keys(&m), &a);
        assert!(turns[0].number.is_some());
        assert!(turns[1].number.is_some());
        assert_ne!(turns[0].number, turns[1].number);
        assert_eq!(turns[0], turns[3]);
        assert_eq!(turns[2], old[2]);
    }

    #[test]
    fn an_edge_or_a_near_tie_is_not_evidence_for_a_speaker() {
        let dir = tempdir().unwrap();
        let s = super::super::tests::service_with(
            dir.path(),
            share::Share::new(Arc::new(share::Offline)),
        );
        let mut m = super::super::tests::fixture(&s);
        m.segments = vec![
            segment(0, 1000, None, "Proposal"),
            segment(1000, 2600, None, "네, 그러죠"),
            segment(2600, 3600, None, "Two people interrupt"),
            segment(3600, 3950, None, "Yes"),
        ];
        let prepared = Prepared {
            input: dir.path().join("meeting.wav"),
            _temp: None,
            track: Fallback::Mixed,
            ranges: std::iter::once(0..3950).collect(),
        };
        let span = |voice: &str, start_ms, end_ms| Span {
            voice: voice.into(),
            start_ms,
            end_ms,
        };
        let spans = [
            span("a", 0, 1067),
            span("a", 2600, 3130),
            span("b", 3130, 3950),
        ];
        let mut annotations = Annotations::default();
        let old = resolved(&m, &keys(&m), &annotations);
        assert!(matches!(
            assign(&m, &prepared, &spans, &old, &mut annotations, false),
            Assignment::Split(2)
        ));
        let turns = resolved(&m, &keys(&m), &annotations);
        assert_eq!(&turns[1..3], &old[1..3]);
        assert_eq!(turns[0].number, Some(1));
        assert_eq!(turns[3].number, Some(2));
    }

    #[test]
    fn tied_voices_across_a_turn_do_not_create_an_assignment() {
        let dir = tempdir().unwrap();
        let s = super::super::tests::service_with(
            dir.path(),
            share::Share::new(Arc::new(share::Offline)),
        );
        let mut m = super::super::tests::fixture(&s);
        for (case, duration, ranges) in [
            ("exact tie", 1000, vec![("a", 0, 500), ("b", 500, 1000)]),
            (
                "three voices",
                1000,
                vec![("a", 0, 800), ("b", 200, 840), ("c", 800, 1000)],
            ),
            ("overlap", 1000, vec![("a", 0, 840), ("b", 160, 1000)]),
            ("very short fragment", 90, vec![("a", 20, 40)]),
        ] {
            m.segments = vec![segment(0, duration, None, "Yes")];
            let prepared = Prepared {
                input: dir.path().join("meeting.wav"),
                _temp: None,
                track: Fallback::Mixed,
                ranges: std::iter::once(0..duration).collect(),
            };
            let spans = ranges
                .into_iter()
                .map(|(voice, start_ms, end_ms)| Span {
                    voice: voice.into(),
                    start_ms,
                    end_ms,
                })
                .collect::<Vec<_>>();
            let mut annotations = Annotations::default();
            let previous = resolved(&m, &keys(&m), &annotations);
            assert!(
                matches!(
                    assign(&m, &prepared, &spans, &previous, &mut annotations, true),
                    Assignment::NoVoices
                ),
                "{case}"
            );
            assert!(annotations.turns.is_empty(), "{case}");
        }
    }

    #[tokio::test]
    async fn uncertain_turns_are_local_labels_and_do_not_supply_promise_owners() {
        let dir = tempdir().unwrap();
        let s = super::super::tests::service_with(
            dir.path(),
            share::Share::new(Arc::new(share::Offline)),
        );
        let mut m = super::super::tests::fixture(&s);
        m.segments = vec![
            segment(0, 1000, None, "My name is Alex."),
            segment(1000, 2000, None, "I'll send the report."),
            segment(2000, 3000, None, "Thanks."),
        ];
        m.notes = None;
        m.phase = Phase::TranscriptReady;
        s.save(&m).unwrap();
        let prepared = Prepared {
            input: dir.path().join("meeting.wav"),
            _temp: None,
            track: Fallback::Mixed,
            ranges: std::iter::once(0..3000).collect(),
        };
        let spans = [("a", 0, 2000), ("b", 1150, 3000)].map(|(voice, start_ms, end_ms)| Span {
            voice: voice.into(),
            start_ms,
            end_ms,
        });
        let keys = keys(&m);
        let mut annotations = Annotations::default();
        let previous = resolved(&m, &keys, &annotations);
        assert!(matches!(
            assign(&m, &prepared, &spans, &previous, &mut annotations, true),
            Assignment::Split(2)
        ));
        save(&s, m.id, &annotations).unwrap();

        let local = display(&s, &m, true).unwrap();
        assert!(local.turns[1].uncertain);
        assert_eq!(local.turns[1].id, "source:mixed");
        assert_eq!(local.segments(&m)[1]["speakerUncertain"], true);
        let (turns, segments) = export(&s, &m, true).unwrap();
        assert_eq!(turns[1]["uncertain"], true);
        assert_eq!(segments[1]["speakerNumber"], 1);
        assert_eq!(segments[1]["speakerUncertain"], true);
        let (turns, segments) = export(&s, &m, false).unwrap();
        assert!(turns[1]["number"].is_null());
        assert!(segments[1]["speakerNumber"].is_null());
        assert!(project(&s, &m)[1]["speakerKey"].is_null());
        assert!(!detail(&s, &m).unwrap().turns[1].uncertain);
        assert_eq!(ordinals(&s, &m), [Some(1), None, Some(2)]);

        s.set_model_call(|_| {
            Ok(
                json!({"title":"Handoff","tldr":"Send report","topics":[],"decisions":[],
                "promises":[{"who":"Alex","what":"Send report","segment":1}]})
                .to_string(),
            )
        });
        let input = serde_json::from_value(
            json!({"expectedRevision":actions::revision(&m).unwrap(),"expectedNoteModel":null}),
        )
        .unwrap();
        let _ = actions::resummarize(State(s.clone()), Path(m.id), None, Json(input))
            .await
            .unwrap();
        assert_eq!(
            s.get(m.id).unwrap().notes.unwrap().promises[0].who,
            "Unknown"
        );

        // Correcting the guess names this line only and can be undone.
        let wire = project(&s, &m);
        for (choice, name, uncertain) in [
            (json!({"name":"Rae"}), Some("Rae"), false),
            (Value::Null, local.turns[1].name.as_deref(), true),
        ] {
            let shown = display(&s, &m, true).unwrap();
            let Json(()) = correct_turn(
                State(s.clone()),
                Path(m.id),
                None,
                Json(serde_json::from_value(json!({
                    "revision":shown.revision, "segment":1, "speakerId":shown.turns[1].id, "choice":choice
                })).unwrap()),
            )
            .await
            .unwrap();
            let shown = display(&s, &m, true).unwrap();
            assert_eq!(shown.turns[1].name.as_deref(), name);
            assert_eq!(shown.turns[1].uncertain, uncertain);
            assert_eq!(shown.turns[0], local.turns[0]);
            assert_eq!(project(&s, &m), wire);
            assert_eq!(ordinals(&s, &m), [Some(1), None, Some(2)]);
        }

        let _ = rename(
            State(s.clone()),
            Path(m.id),
            Json(Rename {
                revision: local.revision,
                speaker_id: local.turns[1].id.clone(),
                name: "Rae".into(),
                mine: false,
            }),
        )
        .await
        .unwrap();
        let edited = display(&s, &m, true).unwrap();
        assert_eq!(edited.turns[1].name.as_deref(), Some("Rae"));
        assert!(!edited.turns[1].uncertain);
        assert_eq!(edited.turns[0].name, local.turns[0].name);
        assert_eq!(edited.turns[0].id, local.turns[0].id);
        assert_eq!(ordinals(&s, &m), [Some(1), None, Some(2)]);

        let mut annotations = load(&s, m.id).unwrap();
        let previous = resolved(&m, &keys, &annotations);
        assert!(matches!(
            assign(&m, &prepared, &spans, &previous, &mut annotations, false),
            Assignment::Split(2)
        ));
        assert!(!annotations.uncertain_turns.contains_key(&keys[1]));
        save(&s, m.id, &annotations).unwrap();
        let split = display(&s, &m, true).unwrap();
        assert_eq!(split.turns[1].name.as_deref(), Some("Rae"));
        assert!(!split.turns[1].uncertain);
        assert_eq!(ordinals(&s, &m), [Some(1), None, Some(2)]);
    }

    #[test]
    fn saving_matches_repeated_live_turns_per_track_without_changing_voice_groups() {
        let dir = tempdir().unwrap();
        let s = super::super::tests::service_with(
            dir.path(),
            share::Share::new(Arc::new(share::Offline)),
        );
        let mut m = super::super::tests::fixture(&s);
        m.segments = vec![
            segment(3000, 4600, Some("microphone"), "Second"),
            segment(1800, 2900, Some("mic"), "Brief guest"),
            segment(50, 1700, Some("mic"), "First"),
            segment(0, 1700, Some("system"), "Remote first"),
            segment(3000, 4500, Some("system"), "Remote second"),
        ];
        let mut a = Annotations::default();
        let old = resolved(&m, &keys(&m), &a);
        let spans = [(0, 1700, "a"), (1750, 2900, "b"), (3000, 4600, "a")].map(
            |(start_ms, end_ms, voice)| Span {
                start_ms,
                end_ms,
                voice: voice.into(),
            },
        );
        for track in [Fallback::Microphone, Fallback::System] {
            let input = Prepared {
                input: dir.path().into(),
                _temp: None,
                track,
                ranges: std::iter::once(0..4600).collect(),
            };
            assert!(matches!(
                assign(&m, &input, &spans, &old, &mut a, false),
                Assignment::Split(_)
            ));
        }
        let numbers = |a: &Annotations| {
            resolved(&m, &keys(&m), a)
                .into_iter()
                .map(|v| v.number.unwrap())
                .collect::<Vec<_>>()
        };
        let ids = a.turns.clone();
        assert_eq!(numbers(&a), [1, 2, 1, 3, 3]);
        let label = |channel, start_ms, number| live::Label {
            channel,
            start_ms,
            end_ms: start_ms + 1350,
            number,
        };
        // One reply, mismatched channels or ties cannot identify a speaker.
        for labels in [
            vec![label("mic", 120, 3)],
            vec![label("other", 0, 3), label("other", 2900, 3)],
            vec![label("mic", 100, 3), label("mic", 3000, 2)],
            vec![
                label("mic", 100, 3),
                label("mic", 3000, 3),
                label("system", 0, 3),
                label("system", 3000, 3),
            ],
        ] {
            preserve_numbers(&m, &mut a, &labels);
            assert_eq!(numbers(&a), [1, 2, 1, 3, 3]);
        }
        preserve_numbers(
            &m,
            &mut a,
            &[
                label("mic", 120, 3),
                label("system", 150, 1),
                label("mic", 1750, 1),
                label("mic", 3070, 3),
                label("system", 3200, 1),
            ],
        );
        assert_eq!(numbers(&a), [3, 2, 3, 1, 1]);
        assert_eq!(a.turns, ids);
    }

    #[tokio::test]
    async fn new_speaker_assignments_invalidate_an_in_flight_summary() {
        let folder = tempdir().unwrap();
        let s = super::super::tests::service_with(
            folder.path(),
            share::Share::new(Arc::new(share::Offline)),
        );
        let mut m = super::super::tests::fixture(&s);
        m.notes = None;
        m.phase = Phase::TranscriptReady;
        s.save(&m).unwrap();
        let app = Arc::downgrade(&s);
        let id = m.id;
        s.set_model_call(move |_| {
            let s = app.upgrade().unwrap();
            let mut annotations = Annotations::default();
            let key = keys(&s.get(id).unwrap())[0].clone();
            annotations.turns.insert(key, "new".into());
            annotations.voices.insert(
                "new".into(),
                Speaker {
                    id: "new".into(),
                    name: None,
                    edited: false,
                    corrected_from: None,
                    fallback: Fallback::Numbered,
                    number: Some(2),
                    uncertain: false,
                },
            );
            save(&s, id, &annotations).unwrap();
            Ok(
                json!({"title":"Brief","tldr":"Report due","topics":[],"decisions":[],
                "promises":[{"who":"Me","what":"send report","segment":0}]})
                .to_string(),
            )
        });
        let input = serde_json::from_value(
            json!({"expectedRevision":actions::revision(&m).unwrap(),"expectedNoteModel":null}),
        )
        .unwrap();
        let reply = actions::resummarize(State(s.clone()), Path(id), None, Json(input)).await;
        assert!(matches!(reply,Err(Failure(message)) if message.contains("changed")));
        assert!(s.get(id).unwrap().notes.is_none());
    }

    #[tokio::test]
    async fn clearing_a_name_hides_the_inherited_archive_name_after_reload() {
        let folder = tempdir().unwrap();
        let (s, mut m, _) = pending_transcript(folder.path());
        m.phase = Phase::Complete;
        let archived = serde_json::from_value(json!([{"key":"voice-1","name":"Robin"}])).unwrap();
        save(&s, m.id, &archive_annotations(&m, archived).unwrap()).unwrap();
        s.save(&m).unwrap();
        let before = detail(&s, &m).unwrap();
        assert_eq!(before.turns[0].name.as_deref(), Some("Robin"));
        let _ = rename(
            State(s.clone()),
            Path(m.id),
            request(before.revision, &before.turns[0].id, ""),
        )
        .await
        .unwrap();
        let saved = s.get(m.id).unwrap();
        assert_eq!(detail(&s, &saved).unwrap().turns[0].name, None);
        assert_ne!(project(&s, &saved)[0]["speakerName"], "Robin");
    }

    #[tokio::test]
    async fn speaker_numbers_stay_put_while_a_summary_or_answer_uses_them() {
        let folder = tempdir().unwrap();
        let (s, mut m, calls) = pending_transcript(folder.path());
        process_notes(&s, &mut m, NotesRun::Automatic)
            .await
            .unwrap();
        let before = display(&s, &m, true).unwrap();
        let edit = || {
            correct_turn(
                State(s.clone()),
                Path(m.id),
                None,
                Json(TurnEdit {
                    revision: before.revision.clone(),
                    segment: 0,
                    speaker_id: before.turns[0].id.clone(),
                    choice: Some(Correction::Voice(before.turns[1].id.clone())),
                }),
            )
        };
        let running = s.recording_action.lock().await;
        assert!(matches!(edit().await, Err(Failure("speaker edit busy"))));
        let redo = Json(Resplit {
            revision: before.revision.clone(),
        });
        assert!(resplit(State(s.clone()), Path(m.id), redo).await.is_err());
        assert_eq!(fs::read(&calls).unwrap(), b"x", "the helper ran again");
        assert_eq!(ordinals(&s, &m), [Some(1), Some(2)]);
        drop(running);
        assert!(edit().await.is_ok());
        assert_eq!(ordinals(&s, &m), [Some(2), Some(2)]);
    }

    #[tokio::test]
    async fn redoing_the_speakers_stops_a_new_summary_before_it_is_paid_for() {
        let folder = tempdir().unwrap();
        let (s, mut m, calls) = pending_transcript(folder.path());
        process_notes(&s, &mut m, NotesRun::Automatic)
            .await
            .unwrap();
        let helper = calls.with_extension("");
        fs::write(
            &helper,
            r#"#!/bin/sh
while [ ! -e "$0.go" ]; do sleep 0.02; done
echo '[{"voice":"a","startMs":0,"endMs":1000},{"voice":"b","startMs":1000,"endMs":2000}]'
"#,
        )
        .unwrap();
        let paid = Arc::new(std::sync::atomic::AtomicUsize::new(0));
        let count = paid.clone();
        s.set_model_call(move |_| {
            count.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(json!({"title":"Brief","tldr":"Nothing due","topics":[],"decisions":[],"promises":[]}).to_string())
        });
        let summarize = || {
            let request =
                json!({"expectedRevision":actions::revision(&m).unwrap(),"expectedNoteModel":null});
            actions::resummarize(
                State(s.clone()),
                Path(m.id),
                None,
                Json(serde_json::from_value(request).unwrap()),
            )
        };
        let revision = detail(&s, &m).unwrap().revision;
        let redo = tokio::spawn(resplit(
            State(s.clone()),
            Path(m.id),
            Json(Resplit { revision }),
        ));
        tokio::time::timeout(Duration::from_secs(4), async {
            while detail(&s, &m).unwrap().resplit != Availability::Processing {
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("a redo is visible while it runs");
        assert!(summarize().await.is_err());
        assert_eq!(paid.load(std::sync::atomic::Ordering::SeqCst), 0);
        fs::write(helper.with_extension("go"), b"").unwrap();
        let Json(outcome) = redo.await.unwrap().unwrap();
        assert!(matches!(outcome, Outcome::Split { count: 2 }));
        assert!(detail(&s, &m).unwrap().resplit == Availability::Ready);
        assert!(summarize().await.is_ok());
        assert_eq!(paid.load(std::sync::atomic::Ordering::SeqCst), 1);
    }

    #[tokio::test]
    async fn manual_summary_uses_anonymous_turns_and_never_discloses_saved_names() {
        let folder = tempdir().unwrap();
        let s = super::super::tests::service_with(
            folder.path(),
            share::Share::new(Arc::new(share::Offline)),
        );
        let mut m = super::super::tests::fixture(&s);
        m.notes = None;
        m.phase = Phase::TranscriptReady;
        m.segments = vec![
            segment(0, 1000, None, "제가 맡을게요."),
            segment(1000, 2000, None, "아니요, 제가 받을게요."),
            segment(2000, 3000, None, "네."),
        ];
        let mut annotations = Annotations::default();
        let prepared = Prepared {
            input: folder.path().join("test.wav"),
            _temp: None,
            track: Fallback::Mixed,
            ranges: std::iter::once(0..3000).collect(),
        };
        let old = resolved(&m, &keys(&m), &annotations);
        let spans = [("a", 0), ("b", 1000), ("a", 2000)].map(|(id, start_ms)| Span {
            voice: id.into(),
            start_ms,
            end_ms: start_ms + 1000,
        });
        assign(&m, &prepared, &spans, &old, &mut annotations, false);
        let turns = resolved(&m, &keys(&m), &annotations);
        annotations
            .names
            .insert(turns[0].id.clone(), "Private saved name".into());
        save(&s, m.id, &annotations).unwrap();
        s.save(&m).unwrap();
        s.set_model_call(|text| {
            assert_eq!(text.matches("\"speaker\":1").count(), 2);
            assert_eq!(text.matches("\"speaker\":2").count(), 1);
            assert!(!text.contains("Private saved name") && !text.contains("voice:"));
            Ok(json!({"title":"업무 인계","tldr":"화자 2가 맡습니다.", "topics":[], "decisions":[],
                "promises":[{"who":"제가","what":"업무 인수","segment":1}]}).to_string())
        });
        let request = serde_json::from_value(
            json!({"expectedRevision": actions::revision(&m).unwrap(), "expectedNoteModel":null}),
        )
        .unwrap();
        let _ = actions::resummarize(State(s.clone()), Path(m.id), None, Json(request))
            .await
            .unwrap();
        let after = s.get(m.id).unwrap();
        let p = &after.notes.unwrap().promises[0];
        assert_eq!(p.who, "화자 2");
        let receipt = p.receipt.as_ref().unwrap();
        let reviews = s
            .brain()
            .list_open_reviews(Some(super::super::ownership::KIND))
            .unwrap();
        assert!(reviews.iter().any(|review| &review.target_id == receipt));
    }

    fn pending_transcript(root: &FsPath) -> (MeetingsApp, Meeting, PathBuf) {
        use std::os::unix::fs::PermissionsExt;
        let state = root.join("harnessd");
        fs::create_dir_all(&state).unwrap();
        let s =
            super::super::tests::service_with(&state, share::Share::new(Arc::new(share::Offline)));
        let mut m = super::super::tests::fixture(&s);
        m.phase = Phase::Transcribing;
        m.notes = None;
        m.segments = vec![
            segment(0, 1000, None, "One"),
            segment(1000, 2000, None, "Two"),
        ];
        s.save(&m).unwrap();
        write(
            &s.dir.join("preferences.json"),
            &Preferences {
                disabled: true,
                ..Default::default()
            },
        )
        .unwrap();
        fs::write(
            s.folder(m.id).join("import.wav"),
            encode_wav(&vec![1; 32_000]).unwrap(),
        )
        .unwrap();
        let resources = root.join("speaker-diarizer");
        let models = resources.join("models");
        for name in ["Segmentation", "FBank", "Embedding", "PldaRho"] {
            let model = models.join(format!("{name}.mlmodelc"));
            fs::create_dir_all(&model).unwrap();
            fs::write(model.join("coremldata.bin"), b"fixture").unwrap();
        }
        fs::write(models.join("plda-parameters.json"), b"{}").unwrap();
        let helper = resources.join("arca-speaker-diarizer");
        fs::write(
            &helper,
            r#"#!/bin/sh
printf x >> "$0.calls"
echo '[{"voice":"a","startMs":0,"endMs":1000},{"voice":"b","startMs":1000,"endMs":2000}]'
"#,
        )
        .unwrap();
        fs::set_permissions(&helper, fs::Permissions::from_mode(0o700)).unwrap();
        (s, m, helper.with_extension("calls"))
    }

    #[tokio::test]
    async fn resume_interrupted_local_analysis_uses_saved_transcript_once() {
        let folder = tempdir().unwrap();
        let (s, mut m, calls) = pending_transcript(folder.path());
        process_notes(&s, &mut m, NotesRun::Automatic)
            .await
            .unwrap();
        assert!(m.phase == Phase::TranscriptReady);
        assert_eq!(ordinals(&s, &m), [Some(1), Some(2)]);
        process_notes(&s, &mut m, NotesRun::Automatic)
            .await
            .unwrap();
        assert_eq!(fs::read(calls).unwrap(), b"x");
        assert!(s.chat.engine.lock().await.is_none());
    }

    async fn wait_for_analysis(s: &Meetings, m: &Meeting) -> View {
        tokio::time::timeout(Duration::from_secs(4), async {
            loop {
                let view = detail(s, m).unwrap();
                if view.resplit != Availability::Processing {
                    return view;
                }
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("late speaker pass did not finish")
    }

    #[tokio::test]
    async fn late_analysis_keeps_a_private_turn_edit_and_labels_the_other_turns() {
        let dir = tempdir().unwrap();
        let (s, mut m, calls) = pending_transcript(dir.path());
        let busy = s.speaker_worker.lock().await;
        for _ in 0..2 {
            separate_with_budget(&s, &m, &[], Duration::from_millis(10))
                .await
                .unwrap();
        }
        m.phase = Phase::TranscriptReady;
        s.save(&m).unwrap();
        let record = fs::read(s.folder(m.id).join("meeting.json")).unwrap();
        let before = display(&s, &m, true).unwrap();
        let _ = correct_turn(
            State(s.clone()),
            Path(m.id),
            None,
            Json(TurnEdit {
                revision: before.revision,
                segment: 0,
                speaker_id: before.turns[0].id.clone(),
                choice: Some(Correction::Name("Private".into())),
            }),
        )
        .await
        .unwrap();
        drop(busy);
        let ready = wait_for_analysis(&s, &m).await;
        assert_eq!(json!(ready)["analysis"], "complete");
        let local = display(&s, &m, true).unwrap();
        assert_eq!(local.turns[0].name.as_deref(), Some("Private"));
        assert_eq!(
            local.turns[0].corrected_from.as_ref().unwrap().number,
            Some(1)
        );
        assert_eq!(local.turns[1].number, Some(2));
        let remote = display(&s, &m, false).unwrap();
        assert_eq!(remote.turns[0].number, Some(1));
        assert!(!json!(remote).to_string().contains("Private"));
        assert_eq!(fs::read(calls).unwrap(), b"x");
        assert_eq!(
            fs::read(s.folder(m.id).join("meeting.json")).unwrap(),
            record
        );
    }

    #[tokio::test]
    async fn late_analysis_finishes_once_and_never_replaces_a_manual_edit_or_new_transcript() {
        for change in ["none", "edit", "transcript", "silent", "failure"] {
            let dir = tempdir().unwrap();
            let (s, mut m, calls) = pending_transcript(dir.path());
            if change == "silent" || change == "failure" {
                let body = if change == "silent" {
                    "echo '[]'"
                } else {
                    "exit 1"
                };
                fs::write(calls.with_extension(""), format!("#!/bin/sh\n{body}\n")).unwrap();
            }
            let busy = s.speaker_worker.lock().await;
            let writing = s.worker.lock().await;
            separate_with_budget(&s, &m, &[], Duration::from_millis(10))
                .await
                .unwrap();
            m.phase = Phase::TranscriptReady;
            s.save(&m).unwrap();
            let before = detail(&s, &m).unwrap();
            assert!(before.resplit == Availability::Processing);
            assert!(before.editable);
            assert!(!path(&s, m.id).exists());
            drop(writing);
            match change {
                "edit" => {
                    let _ = rename(
                        State(s.clone()),
                        Path(m.id),
                        request(before.revision, "source:mixed", "Local"),
                    )
                    .await
                    .unwrap();
                }
                "transcript" => {
                    m.segments[0].text = "revised".to_owned();
                    s.save(&m).unwrap();
                }
                _ => {}
            }
            let record = fs::read(s.folder(m.id).join("meeting.json")).unwrap();
            drop(busy);
            let view = wait_for_analysis(&s, &m).await;
            assert_eq!(
                fs::read(s.folder(m.id).join("meeting.json")).unwrap(),
                record
            );
            match change {
                "edit" => {
                    assert!(
                        view.turns
                            .iter()
                            .all(|v| v.name.as_deref() == Some("Local"))
                    );
                }
                "transcript" | "failure" => assert!(!path(&s, m.id).exists()),
                "silent" => {
                    assert!(path(&s, m.id).exists());
                    assert_eq!(json!(view)["analysis"], "noVoices");
                }
                _ => {
                    assert_eq!(ordinals(&s, &m), [Some(1), Some(2)]);
                    assert_eq!(fs::read(calls).unwrap(), b"x");
                    assert_eq!(json!(view)["analysis"], "complete");
                }
            }
            assert!(s.chat.engine.lock().await.is_none());
        }
    }

    #[tokio::test]
    async fn first_transcription_separates_both_tracks_before_stopping_at_manual_notes() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempdir().unwrap();
        let state = dir.path().join("harnessd");
        fs::create_dir(&state).unwrap();
        let s =
            super::super::tests::service_with(&state, share::Share::new(Arc::new(share::Offline)));
        let mut m = super::super::tests::fixture(&s);
        m.segments.clear();
        m.notes = None;
        write(
            &s.dir.join("preferences.json"),
            &Preferences {
                disabled: true,
                transcription_language: Some("en".into()),
                ..Default::default()
            },
        )
        .unwrap();
        let sessions = OwnerSessions::open(&state, "desktop").unwrap();
        let owner = sessions.create(&m.id.to_string()).unwrap();
        // The system track now arrives on a separate thread during capture.
        // Use saved tracks to test transcription independently of that delivery.
        write_track(owner.path(), "microphone.caf", 48_000, 9830);
        write_track(owner.path(), "systemAudio.caf", 48_000, 9830);
        let mut capture = Recording::new(
            Box::new(FixtureSource::new([])),
            None,
            Box::new(ManualClock::default()),
        );
        capture.recover(&owner).unwrap();
        capture.stop().unwrap();
        let resources = dir.path().join("speaker-diarizer");
        let models = resources.join("models");
        for name in ["Segmentation", "FBank", "Embedding", "PldaRho"] {
            let model = models.join(format!("{name}.mlmodelc"));
            fs::create_dir_all(&model).unwrap();
            fs::write(model.join("coremldata.bin"), b"fixture").unwrap();
        }
        fs::write(models.join("plda-parameters.json"), b"{}").unwrap();
        fs::create_dir_all(&s.model_dir).unwrap();
        fs::File::create(s.model_dir.join("large-v3-turbo-q5_0.bin"))
            .unwrap()
            .set_len(inference::MODEL_BYTES)
            .unwrap();
        let script = |file: PathBuf, body: &str| {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(&file, format!("#!/bin/sh\n{body}\n")).unwrap();
            fs::set_permissions(file, fs::Permissions::from_mode(0o700)).unwrap();
        };
        script(
            dir.path().join("whisper/whisper-cli"),
            r#"while [ $# -gt 0 ]; do [ "$1" = -of ] && out="$2"; shift; done
echo '{"transcription":[{"offsets":{"from":0,"to":1000},"text":"One"},{"offsets":{"from":1000,"to":2000},"text":"Two"},{"offsets":{"from":2000,"to":3000},"text":"Three"}]}' > "$out.json""#,
        );
        let helper = resources.join("arca-speaker-diarizer");
        script(
            helper.clone(),
            r#"echo '[{"voice":"S1","startMs":0,"endMs":1000},{"voice":"S2","startMs":1000,"endMs":2000},{"voice":"S1","startMs":2000,"endMs":3000}]'"#,
        );
        process_notes(&s, &mut m, NotesRun::Automatic)
            .await
            .unwrap();
        let saved = s.get(m.id).unwrap();
        assert!(saved.phase == Phase::TranscriptReady);
        let before = detail(&s, &saved).unwrap();
        assert_eq!(before.turns.len(), 6);
        assert_eq!(before.turns[..2], before.turns[4..]);
        assert_eq!(
            before
                .turns
                .iter()
                .map(|v| &v.id)
                .collect::<BTreeSet<_>>()
                .len(),
            4
        );
        assert!(before.turns.iter().all(|v| v.number.is_some()));
        let Json(outcome) = resplit(
            State(s.clone()),
            Path(m.id),
            Json(Resplit {
                revision: before.revision.clone(),
            }),
        )
        .await
        .unwrap();
        assert!(matches!(outcome, Outcome::Split { count: 4 }));
        assert_eq!(before.revision, detail(&s, &saved).unwrap().revision);
        script(helper, "exit 1");
        process_notes(&s, &mut m, NotesRun::Automatic)
            .await
            .unwrap();
        assert_eq!(before.revision, detail(&s, &m).unwrap().revision);
        m.segments.clear();
        process_notes(&s, &mut m, NotesRun::Automatic)
            .await
            .unwrap();
        assert!(m.phase == Phase::TranscriptReady);
        assert_eq!(m.segments.len(), 6);
        assert!(
            fs::read_dir(s.folder(m.id))
                .unwrap()
                .all(|file| !is_work_file(file.unwrap().file_name().to_str().unwrap()))
        );
    }

    #[tokio::test]
    async fn editing_either_a_group_or_one_turn_never_queues_behind_another_meeting() {
        let folder = tempdir().unwrap();
        let s = super::super::tests::service_with(
            folder.path(),
            share::Share::new(Arc::new(share::Offline)),
        );
        let mut m = super::super::tests::fixture(&s);
        m.phase = Phase::Complete;
        s.save(&m).unwrap();
        let before = detail(&s, &m).unwrap();
        let change = serde_json::from_value(json!({
            "revision":before.revision,"speakerId":before.turns[0].id,"segment":0,"choice":{"name":"Rae"}
        })).unwrap();
        let _other_meeting = s.worker.lock().await;
        tokio::time::timeout(Duration::from_millis(200), async {
            assert!(matches!(
                correct_turn(State(s.clone()), Path(m.id), None, Json(change)).await,
                Err(Failure("speaker edit busy"))
            ));
            assert!(matches!(
                rename(
                    State(s.clone()),
                    Path(m.id),
                    request(before.revision, &before.turns[0].id, "Rae")
                )
                .await,
                Err(Failure("speaker edit busy"))
            ));
        })
        .await
        .unwrap();
        assert!(!path(&s, m.id).exists());
    }

    #[tokio::test]
    async fn a_local_turn_correction_survives_reopen_without_relabeling_the_group_or_relay() {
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
            segment(0, 2000, None, "First"),
            segment(0, 2000, None, "First"),
            segment(2000, 4000, None, "Second"),
        ];
        s.save(&m).unwrap();
        let mut a = Annotations::default();
        let input = Prepared {
            input: folder.path().into(),
            _temp: None,
            track: Fallback::Mixed,
            ranges: std::iter::once(0..4000).collect(),
        };
        let spans = [
            Span {
                start_ms: 0,
                end_ms: 2000,
                voice: "A".into(),
            },
            Span {
                start_ms: 2000,
                end_ms: 4000,
                voice: "B".into(),
            },
        ];
        assert!(matches!(
            assign(
                &m,
                &input,
                &spans,
                &detail(&s, &m).unwrap().turns,
                &mut a,
                false
            ),
            Assignment::Split(2)
        ));
        save(&s, m.id, &a).unwrap();
        let before = detail(&s, &m).unwrap();
        let wire = project(&s, &m);
        let original = fs::read(s.folder(m.id).join("meeting.json")).unwrap();
        let edit = |revision: &str, index: usize, choice: Value| {
            Json(serde_json::from_value(json!({
            "revision":revision,"segment":index,"speakerId":before.turns[1].id,"choice":choice
        })).unwrap())
        };
        let change = || edit(&before.revision, 1, json!({"voice":before.turns[2].id}));
        for (index, choice) in [
            (0, json!({"voice":"unrelated"})),
            (9, json!({"name":"Rae"})),
            (2, json!({"name":"Rae"})),
            (1, json!({"name":"a\nb"})),
            (1, json!({"name":"   "})),
        ] {
            assert!(
                correct_turn(
                    State(s.clone()),
                    Path(m.id),
                    None,
                    edit(&before.revision, index, choice)
                )
                .await
                .is_err()
            );
        }
        assert!(
            correct_turn(
                State(s.clone()),
                Path(m.id),
                Some(Extension(crate::desktop_chat::idle::FromPhone)),
                change()
            )
            .await
            .is_err()
        );
        let Json(()) = correct_turn(State(s.clone()), Path(m.id), None, change())
            .await
            .unwrap();
        assert!(
            correct_turn(State(s.clone()), Path(m.id), None, change())
                .await
                .is_err()
        );
        drop(s);
        let s = open();
        let local = display(&s, &m, true).unwrap();
        assert_eq!(local.turns[0], before.turns[0]);
        assert_eq!(local.turns[1].id, before.turns[2].id);
        assert_eq!(
            local.turns[1].corrected_from.as_ref().unwrap().number,
            Some(1)
        );
        assert_eq!(local.turns[2], before.turns[2]);
        assert_eq!(ordinals(&s, &m), [Some(1), Some(2), Some(2)]);
        // A manual resplit must see the underlying groups, not copy this edit onto another line.
        assert_eq!(detail(&s, &m).unwrap().turns, before.turns);
        let request =
            |v: &View, choice: Value| {
                Json(serde_json::from_value(json!({
            "revision":v.revision, "segment":1, "speakerId":v.turns[1].id, "choice":choice
        })).unwrap())
            };
        let Json(()) = correct_turn(
            State(s.clone()),
            Path(m.id),
            None,
            request(&local, json!({"name":"  Private alias  "})),
        )
        .await
        .unwrap();
        let local = display(&s, &m, true).unwrap();
        assert_eq!(local.segments(&m)[1]["speaker"], "Private alias");
        assert_eq!(local.turns[0], before.turns[0]);
        assert_eq!(ordinals(&s, &m), [Some(1), None, Some(2)]);
        assert_eq!(display(&s, &m, false).unwrap().turns, before.turns);
        assert_eq!(project(&s, &m), wire);
        let phone = Some(Extension(crate::desktop_chat::idle::FromPhone));
        let Json(remote) = super::super::detail(State(s.clone()), Path(m.id), phone)
            .await
            .unwrap();
        assert!(!remote.to_string().contains("Private alias"));
        let Json(remote) = recording_tools::text(State(s.clone()), Path(m.id), phone)
            .await
            .unwrap();
        assert!(!remote.to_string().contains("Private alias"));
        assert_eq!(remote["turns"], json!(before.turns));
        let Json(export) = recording_tools::text(State(s.clone()), Path(m.id), None)
            .await
            .unwrap();
        assert_eq!(export["segments"][1]["speaker"], "Private alias");
        // Copied notes name a task's owner from the line it was taken on.
        assert_eq!(export["turns"], json!(local.turns));
        assert_eq!(export["turns"][1]["correctedFrom"]["number"], 1);
        assert!(
            serde_json::from_value::<TurnEdit>(json!({
                "revision":local.revision, "speakerId":local.turns[1].id, "segment":1
            }))
            .is_err()
        );
        let mut changed = s.get(m.id).unwrap();
        changed.segments[1].text = "Different speech".into();
        assert!(
            display(&s, &changed, true).unwrap().turns[1]
                .corrected_from
                .is_none()
        );
        let Json(()) = correct_turn(
            State(s.clone()),
            Path(m.id),
            None,
            request(&local, Value::Null),
        )
        .await
        .unwrap();
        assert_eq!(display(&s, &m, true).unwrap().turns, before.turns);
        assert_eq!(ordinals(&s, &m), [Some(1), Some(1), Some(2)]);
        assert_eq!(
            fs::read(s.folder(m.id).join("meeting.json")).unwrap(),
            original
        );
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
        notes::persist(&s, &mut m).unwrap();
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

    fn write_track(part: &FsPath, name: &str, frames: usize, value: i16) {
        fs::create_dir_all(part).unwrap();
        let mut caf = [&b"caff\0\x01\0\0desc"[..], &32u64.to_be_bytes()].concat();
        caf.extend(16000f64.to_be_bytes());
        caf.extend(b"lpcm");
        caf.extend([2u32, 2, 1, 1, 16].iter().flat_map(|v| v.to_be_bytes()));
        caf.extend(b"data");
        caf.extend(u64::MAX.to_be_bytes());
        caf.extend(0u32.to_be_bytes());
        caf.extend(vec![value; frames].iter().flat_map(|v| v.to_le_bytes()));
        fs::write(part.join(name), caf).unwrap();
    }

    #[test]
    fn a_real_capture_keeps_track_gaps_and_whisper_offsets_instead_of_mixing_audio() {
        let folder = tempdir().unwrap();
        let sessions = OwnerSessions::open(folder.path(), "desktop").unwrap();
        let owner = sessions.create(&Uuid::new_v4().to_string()).unwrap();
        // Written as capture lays it out. A part without microphone audio, like the second, is in
        // recordings from before system audio had to wait for the microphone.
        for (part, mic, value, system) in [
            ("", 16, 16384, 47),
            ("part-1", 0, 0, 48),
            ("part-2", 16, -16384, 16),
        ] {
            let part = owner.path().join(part);
            write_track(&part, "microphone.caf", mic, value);
            write_track(&part, "systemAudio.caf", system, 8192);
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
    fn a_turn_hint_needs_a_nearby_explicit_handoff_or_different_introductions() {
        let rows = [
            segment(4300, 5900, Some("system"), "네. 제가 자료 보내겠습니다."),
            segment(4600, 5900, Some("mic"), "기획팀 박민지입니다."),
            segment(100, 1300, Some("system"), "영업팀 김소영입니다."),
            segment(
                1500,
                4100,
                Some("system"),
                "기획팀 박민지입니다. 소영님, 맡아 주세요.",
            ),
            segment(6000, 6700, Some("system"), "알겠습니다."),
            segment(6900, 7800, Some("system"), "다연님께서 검토 중입니다."),
            segment(7900, 8500, Some("system"), "네, 제가 할게요."),
            segment(8800, 9800, Some("system"), "소영님, 대신해 주실 수 있나요?"),
            segment(9900, 11500, Some("system"), "이번에는 어렵습니다."),
            segment(12500, 14600, Some("system"), "민지님이 좀 나눠주시면요."),
            segment(15200, 16600, Some("system"), "네, 제가 절반 맡을게요."),
            segment(16700, 17600, Some("system"), "민지님, 부탁해요."),
            segment(31000, 33500, Some("system"), "네, 제가 맡을게요."),
        ];
        let changes = change_timings(&rows, Fallback::System);
        assert_eq!(changes, [[100, 1500], [1500, 4300], [12500, 15200]]);
        assert!(change_timings(&rows, Fallback::Microphone).is_empty());
    }

    #[test]
    fn only_remote_audio_gets_a_second_pass_for_short_single_voice_clusters() {
        let rows = vec![
            segment(10, 1700, Some("system"), "Client secret"),
            segment(2300, 4200, Some("mic"), "Private name"),
            segment(4500, 6000, None, "Private import"),
        ];
        let data = |track| {
            let mut input = Vec::new();
            write_timings(&mut input, &rows, track).unwrap();
            serde_json::from_slice::<Value>(&input).unwrap()
        };
        assert_eq!(
            data(Fallback::System),
            json!({"turns":[[10,1700]],"changes":[], "remote":true})
        );
        assert_eq!(data(Fallback::Microphone), json!([[2300, 4200]]));
        assert_eq!(data(Fallback::Mixed), json!([[4500, 6000]]));
    }

    #[test]
    fn the_helper_receives_each_track_in_time_order_without_reordering_the_source() {
        let rows = vec![
            segment(4200, 4900, Some("system"), "second"),
            segment(0, 1500, Some("mic"), "other channel"),
            segment(500, 3200, Some("system"), "first"),
        ];
        assert_eq!(
            track_timings(&rows, Fallback::System),
            [[500, 3200], [4200, 4900]]
        );
        assert_eq!(rows[0].text, "second");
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
            assign(&m, &prepared, &spans, &old, &mut annotations, false),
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
            assign(&m, &prepared, &spans, &names, &mut annotations, false),
            Assignment::Split(2)
        ));
        assert_eq!(names, resolved(&m, &keys(&m), &annotations));
        let collapsed = [span("S3", 0, 3000)];
        assert!(matches!(
            assign(&m, &prepared, &collapsed, &names, &mut annotations, false),
            Assignment::NamesConflict
        ));
        assert!(matches!(
            assign(&m, &prepared, &[], &names, &mut annotations, false),
            Assignment::NoVoices
        ));
        assert_eq!(names, resolved(&m, &keys(&m), &annotations));
        assert_eq!(digest(&m.segments), original);
    }
}
