use super::*;
use base64::{Engine, engine::general_purpose::STANDARD};
use sha2::{Digest, Sha256};

mod actions_wire;
pub(super) mod filing;

const CHUNK: usize = 96 * 1024;
const MAX_RECORD: usize = 32 * 1024 * 1024;

#[derive(Serialize, Deserialize)]
pub(super) struct Replica {
    // This never comes from SessionWire; a peer cannot claim this Mac recorded it.
    #[serde(default)]
    pub(super) local_author: Option<bool>,
    pub(super) wire: Value,
    // Allows a later native retry to replace its projection without erasing phone-only fields.
    pub(super) projection: Value,
    /// The owner's action items of a phone recording in this Mac's ledger: item to receipt.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) filed: Option<filing::Filed>,
    /// The finished signal is still owed. Until then the phone may be writing the notes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) announce_by: Option<i64>,
}

pub(super) fn share_timestamp(marker: &Value) -> Option<i64> {
    if let Some(number) = marker.as_f64() {
        // Swift can emit fractional milliseconds. Use the same canonical precision on both peers.
        return (number.is_finite() && number.abs() <= 8_640_000_000_000_000.0)
            .then_some(number.round() as i64);
    }
    marker
        .as_str()?
        .parse::<jiff::Timestamp>()
        .ok()
        .map(|date| date.as_millisecond())
}

fn nonempty(marker: &Value) -> bool {
    !marker.is_null() && marker.as_str().is_none_or(|s| !s.trim().is_empty())
}

pub(super) fn share_claim(wire: &Value) -> bool {
    wire["sharedNeedsReconciliation"] == true
        || [
            "sharedAt",
            "sharedReceipts",
            "sharedTo",
            "sharedSlackChannel",
        ]
        .iter()
        .any(|key| nonempty(&wire[*key]))
}

fn normalize_share(wire: &mut Value) {
    if !share_claim(wire) {
        return;
    }
    let ms = share_timestamp(&wire["sharedAt"]);
    let malformed_fields = ["sharedReceipts", "sharedTo", "sharedSlackChannel"]
        .iter()
        .any(|key| !wire[*key].is_null() && !wire[*key].is_string());
    if ms.is_none() || malformed_fields {
        wire["sharedNeedsReconciliation"] = json!(true);
    }
    // An old phone must still see a claim. Zero is a placeholder, not delivery evidence.
    wire["sharedAt"] = json!(ms.unwrap_or(0));
    if let Some(fields) = wire.as_object_mut() {
        for key in ["sharedReceipts", "sharedTo", "sharedSlackChannel"] {
            if fields.get(key).is_some_and(|v| !v.is_string()) {
                fields.remove(key);
            }
        }
    }
}

pub(super) fn merge_share_fields(wire: &mut Value, previous: &Value) {
    normalize_share(wire);
    if !share_claim(previous) {
        return;
    }
    let had_incoming = share_claim(wire);
    let mut prior = previous.clone();
    normalize_share(&mut prior);
    let incoming_ledger = share::WireLedger::read(&wire["sharedReceipts"]);
    let prior_ledger = share::WireLedger::read(&prior["sharedReceipts"]);
    if let (Some(mut ledger), Some(incoming)) = (prior_ledger.clone(), incoming_ledger.as_ref())
        && ledger.key == incoming.key
    {
        ledger.merge(incoming);
        ledger.write(wire);
    } else {
        // Incompatible claims stay blocked and keep the saved evidence. A legacy omission is
        // silence, including omissions by clients that already echo the normalized timestamp.
        if had_incoming
            && (wire["sharedAt"] != prior["sharedAt"]
                || matches!((&prior_ledger, &incoming_ledger), (Some(_), Some(_))))
        {
            wire["sharedNeedsReconciliation"] = json!(true);
        }
        for key in ["sharedReceipts", "sharedTo", "sharedSlackChannel"] {
            if nonempty(&prior[key]) {
                wire[key] = prior[key].clone();
            }
        }
    }
    wire["sharedAt"] = prior["sharedAt"].clone();
    if prior["sharedNeedsReconciliation"] == true {
        wire["sharedNeedsReconciliation"] = json!(true);
    }
}

/// The title a person gave on the phone to a recording this Mac has no notes for.
pub(super) fn given_title(m: &Meeting) -> Option<&str> {
    wire(m).filter(|_| m.notes.is_none())?["title"]
        .as_str()
        .filter(|title| !title.trim().is_empty() && *title != UNTITLED)
}
const UNTITLED: &str = "Meeting";

pub(super) fn wire(m: &Meeting) -> Option<&Value> {
    m.relay.as_ref().map(|r| &r.wire)
}

pub(super) fn locally_authored(m: &Meeting) -> bool {
    m.relay.as_ref().is_none_or(|replica| {
        // Legacy imports never populated any of this local processing state.
        replica.local_author.unwrap_or_else(|| {
            m.provider.is_some()
                || m.model.is_some()
                || m.thread.is_some()
                || m.transcription_ms > 0
                || m.notes_ms > 0
        })
    })
}

pub(super) fn locally_authored_for_sharing(s: &Meetings, m: &Meeting) -> bool {
    if m.is_swift_import() {
        return false;
    }
    let Some(replica) = &m.relay else {
        return true;
    };
    replica.local_author.unwrap_or_else(|| {
        // Locally generated notes do not prove who originally recorded a legacy row.
        // Only the original native import file or an owner-verified native capture does.
        retention::import_bytes(s, m.id).is_ok_and(|bytes| bytes > 0)
            || arca_audio::OwnerSessions::open_existing(&s.chat.state, "desktop")
                .and_then(|sessions| sessions.open_prepared(&m.id.to_string()))
                .is_ok()
    })
}

fn hash(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn project(s: &Meetings, m: &Meeting) -> Value {
    let notes = m.notes.as_ref();
    let title = notes.map(|n| n.title.as_str()).unwrap_or(UNTITLED);
    let summary = notes.map(|n| n.tldr.as_str()).unwrap_or_default();
    let topics: Vec<_> = notes
        .iter()
        .flat_map(|n| &n.topics)
        .filter(|topic| {
            !participants::is_roster_topic(&topic.title) && !is_legacy_phone_note(m, topic)
        })
        .collect();
    let decisions = notes.map(|n| &n.decisions);
    let actions = actions_wire::project(m);
    json!({"uid":m.id.to_string().to_uppercase(),"title":title,"createdAt":m.created_at,"updatedAt":m.created_at,
        "stateRaw":"ready","sourceRaw":"macMeeting","duration":m.duration_ms as f64 / 1000.0,
        "participants":participants::project(m),"summaryMarkdown":summary,"topics":topics,
        "decisionsJSON":STANDARD.encode(serde_json::to_vec(&decisions.cloned().unwrap_or_default()).unwrap()),
        "actionItemsJSON":actions_wire::encode(&actions),
        "segments":speakers::project(s, m)})
}

fn document(s: &Meetings, m: &Meeting) -> Value {
    let mut wire = content(s, m);
    // Only this host can vouch for its originals. Never relay a peer's assertion.
    let original = locally_authored_for_sharing(s, m);
    if original && m.relay.as_ref().is_some_and(|r| r.local_author.is_none()) {
        // Legacy originals need a round trip from an upgraded peer before a new send.
        wire["confirmAuthorityV1"] = json!(true);
    }
    wire["macOriginV1"] = json!(original);
    normalize_share(&mut wire);
    share::project(s, m.id, &mut wire);
    wire
}

fn content(s: &Meetings, m: &Meeting) -> Value {
    let projection = project(s, m);
    let Some(replica) = &m.relay else {
        return projection;
    };
    let mut wire = replica.wire.clone();
    for (key, value) in projection.as_object().unwrap() {
        if key != actions_wire::KEY && replica.projection.get(key) != Some(value) {
            match key.as_str() {
                "participants"
                    if replica.local_author.is_none()
                        && !locally_authored(m)
                        && m.participants.is_none()
                        && wire[key].is_array() => {}
                "participants" => {
                    let mut rows = value.as_array().cloned().unwrap_or_default();
                    participants::preserve_wire_fields(
                        &mut rows,
                        wire[key].as_array().map_or(&[], Vec::as_slice),
                    );
                    wire[key] = json!(rows);
                }
                // Topic data is opaque to older phones. Keep extensions on an
                // unambiguously matched topic when Mac edits its body.
                "topics" => wire[key] = preserve_topics(value, &wire[key]),
                "segments" => {
                    let previous = json!({"segments": wire[key]});
                    wire[key] = value.clone();
                    speakers::merge_wire(&mut wire, &previous, false);
                }
                _ => wire[key] = value.clone(),
            }
        }
    }
    if replica.local_author.is_none() {
        migrate_legacy_topics(m, &mut wire);
    }
    wire[actions_wire::KEY] = actions_wire::encode_for_relay(&document_actions(m));
    wire
}

fn is_legacy_phone_note(m: &Meeting, topic: &Topic) -> bool {
    let Some(replica) = &m.relay else {
        return false;
    };
    let key = match topic.title.as_str() {
        "Notes" => "roughMarkdown",
        "Enhanced notes" => "enhancedMarkdown",
        _ => return false,
    };
    replica.wire[key].as_str() == Some(topic.body.as_str())
}

fn preserve_topics(current: &Value, old: &Value) -> Value {
    let Some(rows) = current.as_array() else {
        return current.clone();
    };
    let Some(old) = old.as_array() else {
        return current.clone();
    };
    json!(
        rows.iter()
            .map(|row| {
                let mut matches = old.iter().filter(|v| v["title"] == row["title"]);
                if let Some(previous) = matches.next()
                    && matches.next().is_none()
                {
                    let mut merged = previous.clone();
                    merged["body"] = row["body"].clone();
                    merged
                } else {
                    row.clone()
                }
            })
            .collect::<Vec<_>>()
    )
}

fn migrate_legacy_topics(m: &Meeting, wire: &mut Value) {
    // The old Mac projected this exact suffix into its summary. Strip it
    // only when the original topics are still available to verify it.
    if !locally_authored(m) {
        return;
    }
    let Some(notes) = &m.notes else {
        return;
    };
    let suffix: String = notes
        .topics
        .iter()
        .filter(|topic| !is_legacy_phone_note(m, topic))
        .map(|topic| format!("\n\n## {}\n{}", topic.title, topic.body))
        .collect();
    if !suffix.is_empty()
        && let Some(summary) = wire["summaryMarkdown"]
            .as_str()
            .and_then(|s| s.strip_suffix(&suffix))
    {
        wire["summaryMarkdown"] = json!(summary);
    }
}

fn document_actions(m: &Meeting) -> Vec<Value> {
    let original = actions_wire::project(m);
    let Some(replica) = &m.relay else {
        return original;
    };
    let Some(received) = actions_wire::decode(&replica.wire[actions_wire::KEY]) else {
        return original;
    };
    actions_wire::reconcile_projection(
        m,
        original,
        &actions_wire::decode(&replica.projection[actions_wire::KEY]).unwrap_or_default(),
        received,
    )
}

pub(super) struct Index {
    pub(super) id: Uuid,
    uid: Value,
    // The indexed fields do not depend on the ledger. Revision calculation
    // joins current deadlines to these cached actions, rather than invalidating
    // and rereading every meeting file after any Brain transaction.
    rest_hash: String,
    actions: Vec<Value>,
    links: actions_wire::Links,
}

impl Index {
    fn take(m: &Meeting, doc: &mut Value) -> Self {
        let raw = doc.as_object_mut().unwrap().remove(actions_wire::KEY);
        let actions = raw
            .as_ref()
            .and_then(actions_wire::decode)
            .unwrap_or_default();
        let rest_hash = hash(&serde_json::to_vec(doc).unwrap());
        Self {
            id: m.id,
            uid: doc["uid"].clone(),
            rest_hash,
            actions,
            links: actions_wire::links(m),
        }
    }

    fn actions(&self, heads: &promises::Heads) -> Vec<Value> {
        actions_wire::with_heads(&self.actions, &self.links, heads)
    }

    fn revision(&self, actions: &Value) -> String {
        let mut digest = Sha256::new();
        digest.update(self.rest_hash.as_bytes());
        digest.update(actions.as_str().unwrap().as_bytes());
        format!("{:x}", digest.finalize())
    }

    fn manifest(&self, heads: &promises::Heads) -> Value {
        json!({"id":self.id,"uid":self.uid,"rev":self.revision(&actions_wire::encode(&self.actions(heads)))})
    }
}

pub(super) fn index(s: &Meetings, m: &Meeting) -> Option<Index> {
    if m.is_swift_import() || !matches!(m.phase, Phase::Complete | Phase::TranscriptReady) {
        return None;
    }
    Some(Index::take(m, &mut document(s, m)))
}

fn effective_document(s: &Meetings, m: &Meeting, heads: &promises::Heads) -> (Value, String) {
    let mut doc = document(s, m);
    let view = Index::take(m, &mut doc);
    let actions = actions_wire::encode(&view.actions(heads));
    let rev = view.revision(&actions);
    doc[actions_wire::KEY] = actions;
    (doc, rev)
}

pub(super) fn effective_actions(m: &Meeting, heads: &promises::Heads) -> Vec<Promise> {
    let actions = document_actions(m);
    actions_wire::effective(
        m,
        actions_wire::with_heads(&actions, &actions_wire::links(m), heads),
    )
}

#[cfg(test)]
pub(super) fn manifest(s: &Meetings, m: &Meeting) -> Option<Value> {
    Some(index(s, m)?.manifest(&promises::heads(s, m).ok()?))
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
    #[serde(rename = "summaryMarkdown")]
    summary: Option<String>,
    topics: Option<Vec<Topic>>,
}
#[derive(Deserialize)]
struct WireSegment {
    start: f64,
    end: f64,
    text: String,
    #[serde(rename = "channelRaw")]
    channel: String,
}

fn apply(
    s: &Meetings,
    id: Uuid,
    wire: Value,
    old: Option<Meeting>,
    current: Option<&Value>,
    heads: &promises::Heads,
) -> Result<Meeting> {
    let r: Record =
        serde_json::from_value(wire.clone()).map_err(|_| Failure("invalid meeting record"))?;
    if stable_id(&r.uid)? != id || wire["stateRaw"] != "ready" {
        return Err(Failure("invalid meeting identity or state"));
    }
    let local_author = old.as_ref().is_some_and(locally_authored);
    let recorded_origin = match old.as_ref() {
        None => Some(false),
        Some(m) if locally_authored_for_sharing(s, m) => Some(true),
        Some(m) => m
            .relay
            .as_ref()
            .map_or(Some(true), |replica| replica.local_author),
    };
    let mut m = old.unwrap_or_else(|| Meeting {
        device_only: false,
        origin: None,
        relay: None,
        participants: None,
        id,
        created_at: r.created.round() as i64,
        recording_window: None,
        phase: Phase::Complete,
        choice: Choice::default(),
        segments: vec![],
        provider: None,
        model: None,
        thread: None,
        notes: None,
        decisions_filed: false,
        transcription_ms: 0,
        transcription: None,
        notes_ms: 0,
        duration_ms: 0,
        language: None,
        missing: vec![],
        next_step: None,
        error: None,
    });
    if !matches!(m.phase, Phase::Complete | Phase::TranscriptReady) {
        return Err(Failure("meeting is still processing"));
    }
    let fresh = current.is_none();
    let prev = current.cloned().unwrap_or_default();
    let mut wire = wire;
    if let (Some(previous), Some(incoming)) = (prev.as_object(), wire.as_object_mut()) {
        // Older Swift clients re-encode the fields they know. Missing fields
        // do not clear future extensions or the separately stored topics.
        for (key, value) in previous {
            incoming.entry(key.clone()).or_insert_with(|| value.clone());
        }
    }
    if let Some(fields) = wire.as_object_mut() {
        fields.remove("macOriginV1");
        fields.remove("confirmAuthorityV1");
    }
    merge_share_fields(&mut wire, &prev);
    if wire["segments"].as_array().is_some_and(Vec::is_empty) && !m.segments.is_empty() {
        wire["segments"] = prev["segments"].clone();
    }
    let previous_participants = m.participants.clone();
    let roster_edits = if let Some(rows) =
        wire.get_mut("participants").and_then(Value::as_array_mut)
        && (fresh || m.participants.is_none() || prev["participants"].as_array() != Some(rows))
    {
        participants::apply_replica(
            s,
            &mut m,
            rows,
            prev["participants"].as_array().map_or(&[], Vec::as_slice),
            local_author,
        )?
    } else {
        None
    };
    speakers::merge_wire(&mut wire, &prev, true);
    if local_author {
        migrate_legacy_topics(&m, &mut wire);
    }
    let r: Record =
        serde_json::from_value(wire.clone()).map_err(|_| Failure("invalid meeting record"))?;
    let changed = |k: &str| fresh || prev.get(k) != wire.get(k);
    let segments_changed = changed("segments");
    let speaker_edits = if segments_changed {
        let labels = speakers::apply_wire_labels(s, &m, &wire, &prev)?;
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
        labels
    } else {
        None
    };
    m.duration_ms = (r.duration * 1000.).round() as u64;
    let decisions: Option<Vec<String>> = wire["decisionsJSON"]
        .as_str()
        .and_then(|x| STANDARD.decode(x).ok())
        .and_then(|bytes| serde_json::from_slice(&bytes).ok());
    let written = r.summary.as_deref().is_some_and(|s| !s.trim().is_empty())
        || r.topics.as_ref().is_some_and(|topics| !topics.is_empty())
        || decisions.as_ref().is_some_and(|rows| !rows.is_empty());
    // A new title or name on the phone does not make notes for a recording that waits for
    // them here; they would stop this Mac from writing the real ones.
    if fresh || written || m.notes.is_some() {
        let n = m.notes.get_or_insert_with(|| Notes {
            writer_model: None,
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
        if changed("topics")
            && let Some(topics) = r.topics
        {
            n.topics = topics;
        }
        if changed("decisionsJSON")
            && let Some(decisions) = decisions
        {
            m.decisions_filed |= local_author && n.decisions != decisions;
            n.decisions = decisions;
        }
        if written && m.phase == Phase::TranscriptReady {
            m.phase = Phase::Complete;
            m.next_step = None;
            m.error = None;
        }
    }
    let before = current
        .and_then(|doc| actions_wire::decode(&doc[actions_wire::KEY]))
        .unwrap_or_default();
    if !wire[actions_wire::KEY].is_null() || !before.is_empty() {
        wire[actions_wire::KEY] =
            actions_wire::accept(s, &m, &wire[actions_wire::KEY], before, heads)?;
    }
    // Never persist edits from a PUT whose actions failed the revision check.
    if previous_participants != m.participants {
        notes::link_participants(s, &mut m)?;
    }
    if let Some(edits) = roster_edits {
        participants::save_overrides(s, id, &edits)?;
    }
    if let Some(edits) = speaker_edits {
        speakers::save(s, id, &edits)?;
    }
    let previous = m.relay.take();
    m.relay = Some(Replica {
        local_author: recorded_origin,
        projection: Value::Null,
        wire,
        filed: previous.as_ref().and_then(|r| r.filed.clone()),
        announce_by: match previous {
            Some(replica) => replica.announce_by,
            None if fresh && is_news(s, &m)? => Some(now() + NOTES_WAIT_MS),
            None => None,
        },
    });
    if !fresh
        && local_author
        && segments_changed
        && m.notes
            .as_ref()
            .is_some_and(|notes| !notes.promises.is_empty())
    {
        notes::persist(s, &mut m)?;
    }
    let projection = project(s, &m);
    if let Some(replica) = &mut m.relay {
        replica.projection = projection;
    }
    filing::file(s, &mut m)?;
    fs::create_dir_all(s.folder(id))?;
    s.save(&m)?;
    decisions::follow(s, &m);
    Ok(m)
}

/// How long the phone gets to add the notes before its recording is announced without them.
const NOTES_WAIT_MS: i64 = 10 * 60 * 1000;
/// A recording that ended longer ago than this is history.
const NEWS_MS: i64 = 7 * 24 * 60 * 60 * 1000;

fn ended(m: &Meeting) -> i64 {
    m.created_at.saturating_add(m.duration_ms as i64)
}

fn is_recent(m: &Meeting) -> bool {
    ended(m) >= now() - NEWS_MS
}

/// When a phone first reached this Mac. What it recorded before that is its old library.
fn first_contact(s: &Meetings) -> Result<i64> {
    let path = s.dir.join("phone-library.json");
    if path.try_exists()? {
        return read(&path);
    }
    let at = now();
    write(&path, &at)?;
    Ok(at)
}

fn is_news(s: &Meetings, m: &Meeting) -> Result<bool> {
    Ok(ended(m) >= first_contact(s)? && is_recent(m))
}

/// Sends the finished signal of a phone recording once: with its notes when they are here,
/// or as a transcript when the wait is over. Its action items are in the ledger by then.
pub(super) fn announce(s: &MeetingsApp, m: &mut Meeting) {
    let written = m.notes.as_ref().is_some_and(|n| {
        !n.tldr.trim().is_empty() || !n.topics.is_empty() || !n.decisions.is_empty()
    });
    let Some(by) = m.relay.as_ref().and_then(|replica| replica.announce_by) else {
        return;
    };
    let wait = by - now();
    if !written && wait > 0 {
        let (app, id) = (s.clone(), m.id);
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(wait as u64 + 1)).await;
            let _guard = app.worker.lock().await;
            if let Ok(mut m) = app.get(id) {
                announce(&app, &mut m);
            }
        });
        return;
    }
    if let Some(replica) = &mut m.relay {
        replica.announce_by = None;
    }
    if s.save(m).is_ok() {
        s.report(m.id, if written { "notes" } else { "transcript" });
    }
}

pub(super) async fn exchange(
    State(s): State<MeetingsApp>,
    Json(q): Json<Value>,
) -> Result<Json<Value>> {
    let op = q["op"].as_str().unwrap_or_default();
    // A legacy phone could send an offline copy independently. Require the
    // origin-only protocol on both sides before transferring meeting records.
    if q["shareAuthorityV1"] != true {
        return Ok(Json(json!({"conflict":true,"reason":"updateRequired"})));
    }
    let _sharing = if op == "put" {
        Some(s.share.lock.lock().await)
    } else {
        None
    };
    let _guard = s.worker.lock().await;
    if op == "list" {
        first_contact(&s)?;
        let after = q["after"].as_str().unwrap_or_default();
        let index = s
            .recent
            .read()
            .map_err(|_| Failure("could not index local meetings"))?;
        let mut page: Vec<_> = index
            .values()
            .filter_map(|entry| entry.replica.as_ref())
            .filter(|entry| entry.id.to_string().as_str() > after)
            .collect();
        page.sort_unstable_by_key(|entry| entry.id);
        page.truncate(64);
        let heads = promises::heads_for(
            &s,
            page.iter()
                .flat_map(|entry| entry.links.values().map(|link| link.receipt.as_str())),
        )?;
        let rows: Vec<_> = page
            .into_iter()
            .map(|entry| entry.manifest(&heads))
            .collect();
        return Ok(Json(json!({"rows":rows,"shareAuthorityV1":true})));
    }
    let uid = q["uid"]
        .as_str()
        .ok_or(Failure("missing recording identifier"))?;
    let id = stable_id(uid)?;
    // Existing clients already handle stale get/put with this response. No remote tombstone
    // goes out: this Mac simply declines to re-import a recording its owner deleted here.
    if (op == "put" && s.share.sending(id)) || recording_tools::is_deleted(&s, id)? {
        return Ok(Json(json!({"conflict":true})));
    }
    let old = if s.folder(id).join("meeting.json").try_exists()? {
        Some(s.get(id)?)
    } else {
        None
    };
    if old.as_ref().is_some_and(Meeting::is_swift_import) {
        return Ok(Json(json!({"conflict":true})));
    }
    if old
        .as_ref()
        .is_some_and(|m| !matches!(m.phase, Phase::Complete | Phase::TranscriptReady))
    {
        return Err(Failure("meeting is still processing"));
    }
    let heads = match &old {
        Some(m) => promises::heads(&s, m)?,
        None => Default::default(),
    };
    let current = old.as_ref().map(|m| effective_document(&s, m, &heads));
    if let Some((w, _)) = &current
        && !w["uid"].as_str().is_some_and(|v| {
            v == uid || (Uuid::parse_str(v).is_ok() && v.eq_ignore_ascii_case(uid))
        })
    {
        return Err(Failure("meeting identifier collision"));
    }
    let rev = current.as_ref().map(|(_, rev)| rev.as_str());
    let offset = q["offset"]
        .as_u64()
        .and_then(|v| usize::try_from(v).ok())
        .unwrap_or(0);
    if op == "get" {
        if rev != q["rev"].as_str() {
            return Ok(Json(json!({"conflict":true})));
        }
        let (doc, _) = current.ok_or(Failure("meeting missing"))?;
        let data = serde_json::to_vec(&doc).unwrap();
        let part = data.get(offset..).ok_or(Failure("invalid offset"))?;
        return Ok(Json(
            json!({"data":STANDARD.encode(&part[..part.len().min(CHUNK)]),"size":data.len()}),
        ));
    }
    if op != "put" {
        return Err(Failure("invalid operation"));
    }
    if rev != q["base"].as_str() {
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
    let mut saved = match apply(
        &s,
        id,
        wire,
        old,
        current.as_ref().map(|(doc, _)| doc),
        &heads,
    ) {
        Ok(saved) => saved,
        Err(Failure(actions_wire::CONFLICT)) => {
            return Ok(Json(json!({"conflict":true,"reason":"actionItems"})));
        }
        Err(error) => return Err(error),
    };
    let (_, next) = effective_document(&s, &saved, &promises::heads(&s, &saved)?);
    drop(file);
    let _ = fs::remove_file(path);
    announce(&s, &mut saved);
    Ok(Json(json!({"rev":next})))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_chat::meetings::tests::{fixture, service_with};

    #[test]
    fn relay_edits_update_local_decisions_without_filing_phone_notes() {
        let dir = tempfile::tempdir().unwrap();
        let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
        let mut m = fixture(&s);
        notes::persist(&s, &mut m).unwrap();
        m.phase = Phase::Complete;
        s.save(&m).unwrap();
        let id = m.id;
        let previous = document(&s, &m);
        let mut incoming = previous.clone();
        incoming["decisionsJSON"] = json!(STANDARD.encode(br#"["Use titanium."]"#));
        apply(
            &s,
            id,
            incoming.clone(),
            Some(m),
            Some(&previous),
            &Default::default(),
        )
        .unwrap();
        assert_eq!(
            s.chat.memory.index_json().unwrap()["decisions"][0]["value"],
            "Use titanium."
        );
        let dir = tempfile::tempdir().unwrap();
        let other = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
        apply(&other, id, incoming, None, None, &Default::default()).unwrap();
        assert_eq!(
            other.chat.memory.index_json().unwrap()["decisions"],
            json!([])
        );
    }

    #[test]
    fn m2_phone_email_edits_keep_the_saved_id_and_withdraw_old_evidence() {
        let folder = tempfile::tempdir().unwrap();
        let s = service_with(folder.path(), share::Share::new(Arc::new(share::Offline)));
        let mut m = fixture(&s);
        m.phase = Phase::Complete;
        m.participants = Some(
            serde_json::from_value(json!([
                {"name":"Jordan","source":"typed","email":"wrong@example.test"}
            ]))
            .unwrap(),
        );
        notes::link_participants(&s, &mut m).unwrap();
        s.save(&m).unwrap();
        let saved = m.participants.as_ref().unwrap()[0]
            .person_id
            .clone()
            .unwrap();
        for address in [Some("right@example.test"), None] {
            let before = document(&s, &m);
            let mut edit = before.clone();
            edit["participants"][0]["email"] = json!(address);
            edit["participants"][0]["emailOrigin"] = json!("typed");
            edit["participants"][0]["personId"] = json!("untrusted");
            m = apply(&s, m.id, edit, Some(m), Some(&before), &Default::default()).unwrap();
            assert_eq!(
                m.participants.as_ref().unwrap()[0].person_id.as_ref(),
                Some(&saved)
            );
            let active = s
                .brain()
                .list_aliases(&saved)
                .unwrap()
                .into_iter()
                .filter(|a| a.valid_to.is_none())
                .map(|a| a.lookup_key)
                .collect::<Vec<_>>();
            assert_eq!(active, address.into_iter().collect::<Vec<_>>());
        }
    }

    #[tokio::test]
    async fn phone_contact_requires_the_same_email_as_the_local_page() {
        use crate::desktop_chat::agent_loop::{promises::Signals, recordings};
        let folder = tempfile::tempdir().unwrap();
        let s = service_with(folder.path(), share::Share::new(Arc::new(share::Offline)));
        let mut first = fixture(&s);
        first.participants = serde_json::from_value(json!([
            {"name":"Ari Finch","email":"ari@a.example","source":"typed"}
        ]))
        .unwrap();
        notes::link_participants(&s, &mut first).unwrap();
        let ari = first.participants.unwrap()[0].person_id.clone().unwrap();

        for (email, expected) in [("ari@b.example", None), ("ARI@a.example", Some(&ari))] {
            let id = Uuid::new_v4();
            fs::create_dir_all(s.folder(id)).unwrap();
            let saved = apply(
                &s,
                id,
                json!({
                    "uid":id, "title":"New conversation",
                    "createdAt": first.created_at, "duration":5, "stateRaw":"ready",
                    "segments":[],
                    "participants":[{"name":"Ari Finch","email":email,"origin":"typed"}]
                }),
                None,
                None,
                &Default::default(),
            )
            .unwrap();
            let participant = &saved.participants.as_ref().unwrap()[0];
            let bound = participant.person_id.as_ref().expect("phone roster page");
            assert_eq!(bound == &ari, expected.is_some());
            assert_eq!(participant.email.as_deref(), Some(email));
            let rows = recordings::all(folder.path());
            let signals = Signals::read(&s.chat.memory, &[], &rows);
            assert_eq!(
                signals.attended.get(&id.to_string()),
                Some(&std::collections::HashSet::from([bound.clone()]))
            );
        }
    }

    #[tokio::test]
    async fn native_edit_rights_topics_and_brain_links_survive_relay_and_reopen() {
        let folder = tempfile::tempdir().unwrap();
        let s = service_with(folder.path(), share::Share::new(Arc::new(share::Offline)));
        let mut m = fixture(&s);
        m.phase = Phase::Complete;
        let id = m.id;
        let notes = m.notes.as_mut().unwrap();
        notes.topics.push(Topic {
            title: "Technical detail".into(),
            body: "Two fixtures".into(),
        });
        notes.promises[0].receipt = Some("local-brain-receipt".into());
        s.save(&m).unwrap();
        fs::write(
            s.folder(id).join("draft.json"),
            br#"{"text":"private draft fixture","includeInNotes":true}"#,
        )
        .unwrap();
        let before = document(&s, &m);
        assert!(before.get("roughMarkdown").is_none());
        assert!(!before.to_string().contains("private draft fixture"));
        assert_eq!(before["topics"][0]["body"], "Two fixtures");
        assert_eq!(before["macOriginV1"], true);
        let mut edit = before.clone();
        edit["title"] = json!("Renamed on phone");
        edit["summaryMarkdown"] = json!("Edited summary only");
        edit.as_object_mut().unwrap().remove("topics");
        edit["extension"] = json!({"future": true});
        apply(&s, id, edit, Some(m), Some(&before), &Default::default()).unwrap();
        let reopened = service_with(folder.path(), share::Share::new(Arc::new(share::Offline)));
        let m = reopened.get(id).unwrap();
        assert!(locally_authored(&m));
        assert!(actions::can_resummarize(&m));
        assert!(corrections::correctable(&m));
        let notes = m.notes.as_ref().unwrap();
        assert_eq!(notes.title, "Renamed on phone");
        assert_eq!(notes.tldr, "Edited summary only");
        assert_eq!(notes.topics[0].body, "Two fixtures");
        assert_eq!(
            notes.promises[0].receipt.as_deref(),
            Some("local-brain-receipt")
        );
        assert_eq!(document(&reopened, &m)["extension"]["future"], true);
        assert!(!reopened.folder(id).join("import.wav").exists());

        // A different host receiving the exact Mac wire cannot inherit editing rights.
        let other = tempfile::tempdir().unwrap();
        let other = service_with(other.path(), share::Share::new(Arc::new(share::Offline)));
        fs::create_dir_all(other.folder(id)).unwrap();
        let mut forwarded = document(&reopened, &m);
        forwarded["localAuthor"] = json!(true);
        apply(&other, id, forwarded, None, None, &Default::default()).unwrap();
        assert_eq!(
            document(&other, &other.get(id).unwrap())["macOriginV1"],
            false
        );
        let other = other.get(id).unwrap();
        assert!(!locally_authored(&other));
        assert!(!actions::can_resummarize(&other));
        assert!(!corrections::correctable(&other));
    }

    use tempfile::tempdir;

    pub(super) async fn request(s: &MeetingsApp, mut q: Value) -> Value {
        q["shareAuthorityV1"] = json!(true);
        exchange(State(s.clone()), Json(q)).await.unwrap().0
    }

    pub(super) async fn upload(s: &MeetingsApp, uid: &Value, rev: &Value, wire: &Value) -> Value {
        let bytes = serde_json::to_vec(wire).unwrap();
        request(
            s,
            json!({"op":"put","uid":uid,"base":rev,"offset":0,"upload":Uuid::new_v4(),
            "size":bytes.len(),"data":STANDARD.encode(bytes)}),
        )
        .await
    }

    pub(super) async fn get(s: &MeetingsApp, entry: &Value) -> Value {
        let reply = request(s, json!({"op":"get","uid":entry["uid"],"rev":entry["rev"]})).await;
        serde_json::from_slice(&STANDARD.decode(reply["data"].as_str().unwrap()).unwrap()).unwrap()
    }

    #[tokio::test]
    async fn deadlines_change_the_cached_revision_and_reverse_edits_keep_receipts() {
        let path = tempdir().unwrap();
        let s = service_with(path.path(), share::Share::new(Arc::new(share::Offline)));
        let mut original = fixture(&s);
        original.phase = Phase::Complete;
        original.choice.timezone = "Pacific/Kiritimati".into();
        original.notes.as_mut().unwrap().promises.push(Promise {
            proposed_owner: None,
            voice_promisor: None,
            voice_name: None,
            who: "Alex".into(),
            what: "Review minutes".into(),
            beneficiary: None,
            due_segment: None,
            due: None,
            segment: 0,
            receipt: None,
        });
        notes::persist(&s, &mut original).unwrap();
        s.save(&original).unwrap();
        let first = request(&s, json!({"op":"list"})).await["rows"][0].clone();
        let offline = get(&s, &first).await;
        let original_items = actions_wire::decode(&offline[actions_wire::KEY]).unwrap();
        let receipts: Vec<_> = original
            .notes
            .as_ref()
            .unwrap()
            .promises
            .iter()
            .map(|p| p.receipt.clone().unwrap())
            .collect();
        let heads = promises::heads(&s, &original).unwrap();
        let input = serde_json::from_value(json!({"receipt":receipts[0],"due":"2026-12-19","expectedSeq":heads[&receipts[0]].seq,"editId":"fixture"})).unwrap();
        let _ = promises::edit_due(State(s.clone()), Path(original.id), None, Json(input))
            .await
            .unwrap();
        let second = request(&s, json!({"op":"list"})).await["rows"][0].clone();
        assert_ne!(first["rev"], second["rev"]);
        assert_eq!(
            upload(&s, &first["uid"], &first["rev"], &offline).await["conflict"],
            true
        );
        let mut current = get(&s, &second).await;
        let mut items = actions_wire::decode(&current[actions_wire::KEY]).unwrap();
        assert_eq!(items[0]["dueDay"], "2026-12-19");
        assert!(items[0]["due"].is_null());
        assert_eq!(items[0]["id"], original_items[0]["id"]);
        items[1]["text"] = json!("Review the final minutes");
        items[1]["dueDay"] = json!("2026-12-21");
        items[1]["futureEvidence"] = json!({"label":"preserve me"});
        items[1]["todoTaskUID"] = json!("foreign-task-id");
        current[actions_wire::KEY] = actions_wire::encode(&items);
        let ack = upload(&s, &second["uid"], &second["rev"], &current).await;
        let third = request(&s, json!({"op":"list"})).await["rows"][0].clone();
        assert_eq!(ack["rev"], third["rev"]);
        let mut current = get(&s, &third).await;
        let mut items = actions_wire::decode(&current[actions_wire::KEY]).unwrap();
        assert_eq!(items[0]["dueDay"], "2026-12-19");
        assert_eq!(items[1]["futureEvidence"]["label"], "preserve me");
        assert!(items[1]["todoTaskUID"].is_null());
        assert_eq!(items[1]["evidence"], original_items[1]["evidence"]);
        items[0].as_object_mut().unwrap().remove("dueDay");
        items[0].as_object_mut().unwrap().remove("dueText");
        items[0]["dueCleared"] = json!(true);
        current[actions_wire::KEY] = actions_wire::encode(&items);
        let ack = upload(&s, &third["uid"], &third["rev"], &current).await;
        let fourth = request(&s, json!({"op":"list"})).await["rows"][0].clone();
        assert_eq!(ack["rev"], fourth["rev"]);
        assert_eq!(request(&s, json!({"op":"list"})).await["rows"][0], fourth);

        let reopened = s.get(original.id).unwrap();
        let decoded = reopened.notes.as_ref().unwrap();
        assert_eq!(decoded.promises[0].due.as_deref(), Some("2026-12-04"));
        assert_eq!(decoded.promises[1].what, "Review minutes");
        assert_eq!(decoded.promises[1].due, None);
        let ledger = promises::heads(&s, &reopened).unwrap();
        assert!(ledger[&receipts[0]].due_local_date.is_none());
        assert_eq!(
            ledger[&receipts[1]].due_local_date.as_deref(),
            Some("2026-12-21")
        );
        assert_eq!(
            ledger[&receipts[1]].due_timezone.as_deref(),
            Some("Pacific/Kiritimati")
        );
        assert_eq!(s.brain().list_promises(None).unwrap().len(), 2);
        let Json(output) = recording_tools::text(State(s.clone()), Path(original.id), None)
            .await
            .unwrap();
        assert!(output["notes"]["promises"][0]["due"].is_null());
        assert_eq!(
            output["notes"]["promises"][1]["what"],
            "Review the final minutes"
        );
        assert_eq!(output["notes"]["promises"][1]["receipt"], receipts[1]);
        assert_eq!(manifest(&s, &reopened).unwrap(), fourth);
        let mut regenerated = reopened;
        regenerated.notes.as_mut().unwrap().promises[1].what = "Check minutes".into();
        s.save(&regenerated).unwrap();
        assert_eq!(
            promises::effective_notes(&s, &regenerated)
                .unwrap()
                .unwrap()
                .promises[1]
                .what,
            "Review the final minutes"
        );
    }

    #[tokio::test]
    async fn unsupported_peers_cannot_acquire_an_independent_sendable_copy() {
        let dir = tempdir().unwrap();
        let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
        for op in ["list", "get", "put"] {
            let r = exchange(State(s.clone()), Json(json!({"op":op})))
                .await
                .unwrap()
                .0;
            assert_eq!(r["reason"], "updateRequired");
            assert!(r.get("rows").is_none() && r.get("data").is_none());
        }
    }

    #[tokio::test]
    async fn changed_legacy_action_identity_does_not_take_over_a_receipt() {
        let path = tempdir().unwrap();
        let s = service_with(path.path(), share::Share::new(Arc::new(share::Offline)));
        let mut m = fixture(&s);
        m.phase = Phase::Complete;
        notes::persist(&s, &mut m).unwrap();
        s.save(&m).unwrap();
        let entry = request(&s, json!({"op":"list"})).await["rows"][0].clone();
        let mut wire = get(&s, &entry).await;
        let mut items = actions_wire::decode(&wire[actions_wire::KEY]).unwrap();
        items[0].as_object_mut().unwrap().remove("id");
        items[0]["text"] = json!("Unrelated action");
        wire["participants"] = json!([{"name":"Alex","origin":"typed"}]);
        wire[actions_wire::KEY] = actions_wire::encode(&items);
        assert_eq!(
            upload(&s, &entry["uid"], &entry["rev"], &wire).await["reason"],
            "actionItems"
        );
        assert_eq!(request(&s, json!({"op":"list"})).await["rows"][0], entry);
        assert!(!s.folder(m.id).join("participants-user.json").exists());
    }
}
