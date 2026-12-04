use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};

const CHUNK: usize = 96 * 1024;
const MAX_RECORD: usize = 32 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
pub(super) struct Replica {
    wire: Value,
    // Allows a later native retry to replace its projection without erasing phone-only fields.
    projection: Value,
}

const SHARE_KEYS: [&str; 4] = [
    "sharedAt",
    "sharedTo",
    "sharedSlackChannel",
    "sharedReceipts",
];

fn merge_share_fields(wire: &mut Value, previous: &Value) {
    // Sent state only spreads. A device that has not heard about a send is
    // silent about it, so an absent or null field must not erase the claim.
    if previous["sharedAt"].is_string() {
        for key in SHARE_KEYS {
            if !wire[key].is_string() && previous[key].is_string() {
                wire[key] = previous[key].clone();
            }
        }
    }
}

pub(super) fn record_share(
    s: &Meetings,
    id: Uuid,
    shared_at: &str,
    shared_to: Option<&str>,
    slack_channel: Option<&str>,
    receipts: Option<&str>,
) -> Result<()> {
    let mut m = s.get(id)?;
    if m.relay.is_none() {
        return Ok(());
    }
    let projection = project(&m);
    let replica = m.relay.as_mut().expect("checked above");
    replica.wire["sharedAt"] = json!(shared_at);
    if let Some(value) = shared_to {
        replica.wire["sharedTo"] = json!(value);
    }
    if let Some(value) = slack_channel {
        replica.wire["sharedSlackChannel"] = json!(value);
    }
    if let Some(value) = receipts {
        replica.wire["sharedReceipts"] = json!(value);
    }
    replica.projection = projection;
    s.save(&m)
}

pub(super) fn shared_at(m: &Meeting) -> Option<&str> {
    m.relay.as_ref()?.wire["sharedAt"].as_str()
}

pub(super) fn share_state(m: &Meeting) -> Value {
    let wire = m.relay.as_ref().map(|r| &r.wire);
    json!({
        "alreadySent": wire.is_some_and(|w| w["sharedAt"].is_string()),
        "sharedAt": wire.and_then(|w| w.get("sharedAt")),
        "sharedTo": wire.and_then(|w| w.get("sharedTo")),
        "sharedSlackChannel": wire.and_then(|w| w.get("sharedSlackChannel")),
        "sharedReceipts": wire.and_then(|w| w.get("sharedReceipts")),
    })
}

pub(super) fn wire(m: &Meeting) -> Option<&Value> {
    m.relay.as_ref().map(|r| &r.wire)
}

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn project(m: &Meeting) -> Value {
    let notes = m.notes.as_ref();
    let title = notes.map(|n| n.title.as_str()).unwrap_or("Meeting");
    let mut summary = notes.map(|n| n.tldr.clone()).unwrap_or_default();
    let mut people = vec![];
    if let Some(n) = notes {
        for topic in &n.topics {
            summary.push_str(&format!("\n\n## {}\n{}", topic.title, topic.body));
            if matches!(topic.title.as_str(), "Participants" | "참석자") {
                people.extend(
                    topic
                        .body
                        .lines()
                        .map(|name| json!({"name":name,"origin":"typed"})),
                );
            }
        }
    }
    let decisions = notes.map(|n| &n.decisions);
    let actions:Vec<_> = notes.into_iter().flat_map(|n| &n.promises).map(|p|
        json!({"text":p.what,"assigneeName":p.who,"dueText":p.due,"evidence":m.segments.get(p.segment).map(|s|vec![s.start_ms as f64 / 1000.0])})).collect();
    json!({"uid":m.id.to_string().to_uppercase(),"title":title,"createdAt":m.created_at,"updatedAt":m.created_at,
        "stateRaw":"ready","sourceRaw":"macMeeting","duration":m.duration_ms as f64 / 1000.0,
        "participants":people,"summaryMarkdown":summary,"roughMarkdown":"",
        "decisionsJSON":STANDARD.encode(serde_json::to_vec(&decisions.cloned().unwrap_or_default()).unwrap()),
        "actionItemsJSON":STANDARD.encode(serde_json::to_vec(&actions).unwrap()),
        "segments":m.segments.iter().map(|s|json!({"start":s.start_ms as f64/1000.0,"end":s.end_ms as f64/1000.0,
            "text":s.text,"channelRaw":s.channel.as_deref().unwrap_or("microphone"),"isFinal":true})).collect::<Vec<_>>()})
}

fn document(m: &Meeting) -> Value {
    let projection = project(m);
    let Some(replica) = &m.relay else {
        return projection;
    };
    let mut wire = replica.wire.clone();
    for (key, value) in projection.as_object().unwrap() {
        if replica.projection.get(key) != Some(value) {
            wire[key] = value.clone()
        }
    }
    wire
}

pub(super) fn manifest(m: &Meeting) -> Option<Value> {
    if !matches!(m.phase, Phase::Complete | Phase::TranscriptReady) {
        return None;
    }
    let doc = document(m);
    Some(json!({"id":m.id,"uid":doc["uid"],"rev":hash(&serde_json::to_vec(&doc).unwrap())}))
}

fn stable_id(uid: &str) -> Result<Uuid> {
    if uid.is_empty()
        || uid.len() > 128
        || !uid
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err(Failure("invalid recording identifier"));
    }
    Ok(Uuid::parse_str(uid).unwrap_or_else(|_| Uuid::new_v5(&Uuid::NAMESPACE_OID, uid.as_bytes())))
}

#[derive(Deserialize)]
struct Record {
    uid: String,
    title: String,
    #[serde(rename = "createdAt")]
    created: f64,
    duration: f64,
    segments: Vec<WireSegment>,
    #[serde(default)]
    participants: Vec<Value>,
    #[serde(rename = "summaryMarkdown")]
    summary: Option<String>,
    #[serde(rename = "roughMarkdown")]
    rough: Option<String>,
    #[serde(rename = "enhancedMarkdown")]
    enhanced: Option<String>,
}
#[derive(Deserialize)]
struct WireSegment {
    start: f64,
    end: f64,
    text: String,
    #[serde(rename = "channelRaw")]
    channel: String,
}

fn apply(s: &Meetings, id: Uuid, wire: Value, old: Option<Meeting>) -> Result<()> {
    let r: Record =
        serde_json::from_value(wire.clone()).map_err(|_| Failure("invalid meeting record"))?;
    if stable_id(&r.uid)? != id || wire["stateRaw"] != "ready" {
        return Err(Failure("invalid meeting identity or state"));
    }
    let mut m = old.unwrap_or_else(|| Meeting {
        relay: None,
        id,
        created_at: r.created.round() as i64,
        phase: Phase::Complete,
        choice: Choice::default(),
        segments: vec![],
        provider: None,
        model: None,
        thread: None,
        notes: None,
        transcription_ms: 0,
        notes_ms: 0,
        duration_ms: 0,
        error: None,
    });
    if !matches!(m.phase, Phase::Complete | Phase::TranscriptReady) {
        return Err(Failure("meeting is still processing"));
    }
    let prev = m
        .relay
        .as_ref()
        .map(|r| r.wire.clone())
        .unwrap_or_else(|| project(&m));
    let mut wire = wire;
    merge_share_fields(&mut wire, &prev);
    let fresh = !s.folder(id).join("meeting.json").exists();
    let changed = |k: &str| fresh || prev.get(k) != wire.get(k);
    if changed("segments") {
        m.segments = r
            .segments
            .into_iter()
            .map(|s| Segment {
                start_ms: (s.start * 1000.).round() as i64,
                end_ms: (s.end * 1000.).round() as i64,
                text: s.text,
                channel: Some(s.channel),
            })
            .collect();
    }
    m.duration_ms = (r.duration * 1000.).round() as u64;
    let n = m.notes.get_or_insert_with(|| Notes {
        title: String::new(),
        tldr: String::new(),
        topics: vec![],
        decisions: vec![],
        promises: vec![],
    });
    n.title = r.title;
    if changed("summaryMarkdown") {
        n.tldr = r.summary.unwrap_or_default();
    }
    for (key, label, value) in [
        ("roughMarkdown", "Notes", r.rough),
        ("enhancedMarkdown", "Enhanced notes", r.enhanced),
        (
            "participants",
            "Participants",
            Some(
                r.participants
                    .iter()
                    .filter_map(|p| p["name"].as_str())
                    .collect::<Vec<_>>()
                    .join("\n"),
            ),
        ),
    ] {
        if changed(key) {
            n.topics.retain(|t| t.title != label);
            if let Some(body) = value.filter(|v| !v.is_empty()) {
                n.topics.push(Topic {
                    title: label.into(),
                    body,
                })
            }
        }
    }
    if changed("decisionsJSON")
        && let Some(bytes) = wire["decisionsJSON"]
            .as_str()
            .and_then(|x| STANDARD.decode(x).ok())
        && let Ok(decisions) = serde_json::from_slice(&bytes)
    {
        n.decisions = decisions;
    }
    if changed("actionItemsJSON")
        && let Some(bytes) = wire["actionItemsJSON"]
            .as_str()
            .and_then(|x| STANDARD.decode(x).ok())
        && let Ok(items) = serde_json::from_slice::<Vec<Value>>(&bytes)
    {
        n.promises = items
            .into_iter()
            .filter_map(|a| {
                Some(Promise {
                    who: a["assigneeName"].as_str().unwrap_or_default().into(),
                    what: a["text"].as_str()?.into(),
                    beneficiary: None,
                    due: a["dueText"].as_str().map(String::from),
                    segment: a["evidence"]
                        .get(0)
                        .and_then(Value::as_f64)
                        .and_then(|t| {
                            m.segments
                                .iter()
                                .position(|s| s.start_ms == (t * 1000.).round() as i64)
                        })
                        .unwrap_or(0),
                    receipt: None,
                })
            })
            .collect();
    }
    m.relay = Some(Replica {
        projection: project(&m),
        wire,
    });
    fs::create_dir_all(s.folder(id))?;
    s.save(&m)
}

pub(super) async fn exchange(
    State(s): State<MeetingsApp>,
    Json(q): Json<Value>,
) -> Result<Json<Value>> {
    let _guard = s.worker.lock().await;
    let op = q["op"].as_str().unwrap_or_default();
    if op == "list" {
        let after = q["after"].as_str().unwrap_or_default();
        if s.unreadable.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(Failure("could not read local meetings"));
        }
        let index = s
            .recent
            .read()
            .map_err(|_| Failure("could not index local meetings"))?;
        let mut rows: Vec<_> = index
            .values()
            .filter_map(|entry| entry.replica.as_ref())
            .filter(|row| row["id"].as_str().is_some_and(|id| id > after))
            .collect();
        rows.sort_unstable_by_key(|row| row["id"].as_str());
        rows.truncate(64);
        return Ok(Json(json!({"rows":rows})));
    }
    let uid = q["uid"]
        .as_str()
        .ok_or(Failure("missing recording identifier"))?;
    let id = stable_id(uid)?;
    let old = if s.folder(id).join("meeting.json").try_exists()? {
        Some(s.get(id)?)
    } else {
        None
    };
    if old
        .as_ref()
        .is_some_and(|m| !matches!(m.phase, Phase::Complete | Phase::TranscriptReady))
    {
        return Err(Failure("meeting is still processing"));
    }
    let current = old.as_ref().map(document);
    if let Some(w) = &current
        && !w["uid"].as_str().is_some_and(|v| {
            v == uid || (Uuid::parse_str(v).is_ok() && v.eq_ignore_ascii_case(uid))
        })
    {
        return Err(Failure("meeting identifier collision"));
    }
    let bytes = current.as_ref().map(|v| serde_json::to_vec(v).unwrap());
    let rev = bytes.as_deref().map(hash);
    let offset = q["offset"]
        .as_u64()
        .and_then(|v| usize::try_from(v).ok())
        .unwrap_or(0);
    if op == "get" {
        if rev.as_deref() != q["rev"].as_str() {
            return Ok(Json(json!({"conflict":true})));
        }
        let data = bytes.ok_or(Failure("meeting missing"))?;
        let part = data.get(offset..).ok_or(Failure("invalid offset"))?;
        return Ok(Json(
            json!({"data":STANDARD.encode(&part[..part.len().min(CHUNK)]),"size":data.len()}),
        ));
    }
    if op != "put" {
        return Err(Failure("invalid operation"));
    }
    if rev.as_deref() != q["base"].as_str() {
        return Ok(Json(json!({"conflict":true})));
    }
    let upload = Uuid::parse_str(q["upload"].as_str().unwrap_or_default())
        .map_err(|_| Failure("invalid upload"))?;
    let size = q["size"]
        .as_u64()
        .filter(|n| *n > 0 && *n <= MAX_RECORD as u64)
        .ok_or(Failure("invalid size"))? as usize;
    let part = STANDARD
        .decode(q["data"].as_str().unwrap_or_default())
        .map_err(|_| Failure("invalid chunk"))?;
    if part.is_empty() || part.len() > CHUNK || offset > size || part.len() > size - offset {
        return Err(Failure("invalid chunk"));
    }
    // One bounded staging file per meeting. Offset and transfer ID reject interleaved uploads.
    use std::io::{Read, Seek, SeekFrom, Write};
    fs::create_dir_all(s.folder(id))?;
    let path = s.folder(id).join("library-upload.part");
    let mut file = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(offset == 0)
        .open(&path)?;
    if offset == 0 {
        file.write_all(upload.as_bytes())?
    } else {
        let mut header = [0; 16];
        file.read_exact(&mut header)?;
        if header != *upload.as_bytes() || file.seek(SeekFrom::End(0))? != 16 + offset as u64 {
            return Err(Failure("stale upload"));
        }
    }
    file.write_all(&part)?;
    if offset + part.len() < size {
        return Ok(Json(json!({"offset":offset+part.len()})));
    }
    file.seek(SeekFrom::Start(16))?;
    let mut data = Vec::with_capacity(size);
    file.read_to_end(&mut data)?;
    let wire: Value = serde_json::from_slice(&data).map_err(|_| Failure("invalid record"))?;
    let next = hash(&serde_json::to_vec(&wire).unwrap());
    apply(&s, id, wire, old)?;
    drop(file);
    let _ = fs::remove_file(path);
    Ok(Json(json!({"rev":next})))
}
