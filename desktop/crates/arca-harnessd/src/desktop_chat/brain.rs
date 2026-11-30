//! Desktop Brain: the local memory behind the Memory screen and the chat
//! highlight gestures. Chat turns land as Brain events; a background pass on
//! the same subscription engine extracts people, projects, promises, and
//! decisions from each turn; `/v3/gestures` writes highlight gestures through
//! command receipts. Everything is written through `arca-brain` commits, so
//! replays dedupe and every row cites the event it came from.

use super::*;
use arca_brain::{
    BrainError, BrainStore, Claim, ClaimEvidenceInput, ClaimPredicate, Commit, DueSpec, Entity,
    EntityKind, EventChannel, EventRole, EventTrust, EvidencePolarity, GestureInput,
    GestureMarkInput, NewClaim, NewEvent, NewPromise, NewSearchDoc, Promise, Provenance,
    SourceSpan,
};
use sha2_11::{Digest, Sha256};

const DEVICE: &str = "desktop-memory";
const ORIGIN: &str = "desktop";
const EXTRACTOR: &str = "desktop-chat-extract-v1";

fn hash(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
fn commit(op: &str, key: &str) -> Commit {
    let id = hash(key);
    Commit::new(DEVICE, format!("{op}:{id}"), id)
}
fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}
fn local_timezone() -> String {
    std::fs::read_link("/etc/localtime")
        .ok()
        .and_then(|p| {
            let p = p.to_string_lossy().into_owned();
            p.split_once("zoneinfo/").map(|(_, zone)| zone.to_owned())
        })
        .unwrap_or_else(|| "UTC".into())
}
fn brain_err(e: BrainError) -> Failure {
    eprintln!("Arca memory: {e}");
    Failure("memory store failed")
}

pub(super) struct Memory {
    pub store: BrainStore,
    pub owner: String,
    /// Local meetings (`<profile>/meetings/<id>/meeting.json`), for episode titles.
    meetings: PathBuf,
    biography: PathBuf,
    /// One extraction at a time on the shared memory thread.
    extracting: Mutex<()>,
    thread_file: PathBuf,
}

/// What the extraction pass returns for one chat turn.
#[derive(Deserialize, Default, Debug)]
#[serde(default)]
pub(super) struct Extraction {
    people: Vec<ExtractedPerson>,
    projects: Vec<ExtractedProject>,
    promises: Vec<ExtractedPromise>,
    decisions: Vec<ExtractedDecision>,
}
#[derive(Deserialize, Default, Debug)]
#[serde(default)]
struct ExtractedPerson {
    name: String,
    org: Option<String>,
    role: Option<String>,
}
#[derive(Deserialize, Default, Debug)]
#[serde(default)]
struct ExtractedProject {
    name: String,
    people: Vec<String>,
}
#[derive(Deserialize, Default, Debug)]
#[serde(default)]
struct ExtractedPromise {
    from: String,
    to: String,
    action: String,
    due: Option<String>,
    quote: String,
}
#[derive(Deserialize, Default, Debug)]
#[serde(default, rename_all = "camelCase")]
struct ExtractedDecision {
    key: String,
    text: String,
    why: Option<String>,
    decided_by: Option<String>,
    project: Option<String>,
    quote: String,
}

/// A highlight gesture as the chat sends it (`data/brain.ts` GestureRequest).
#[derive(Deserialize, serde::Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
pub(super) struct Gesture {
    kind: String,
    command_id: String,
    collection_id: String,
    action: Option<String>,
    target: GestureTarget,
}
#[derive(Deserialize, serde::Serialize, Debug, Clone)]
#[serde(rename_all = "camelCase")]
struct GestureTarget {
    thread_id: String,
    message_id: String,
    source_revision: String,
    #[serde(default)]
    start_byte: i64,
    #[serde(default)]
    end_byte: i64,
    #[serde(default)]
    quote: String,
    /// Who wrote the highlighted message: "user" text is the user's own writing.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    author: Option<String>,
}

pub(super) enum GestureOutcome {
    Done(Value),
    Conflict,
    Invalid(&'static str),
    /// Execute needs a run started on the engine; the caller starts it and
    /// then records the receipt with [`Memory::record_execute`].
    NeedsRun,
}

fn span_of(body: &str, quote: &str) -> SourceSpan {
    match (!quote.trim().is_empty())
        .then(|| body.find(quote))
        .flatten()
    {
        Some(start) => SourceSpan::Text {
            start_byte: start as i64,
            end_byte: (start + quote.len()) as i64,
        },
        None => SourceSpan::Record,
    }
}
fn text_value(text: &str) -> Value {
    json!({ "text": text })
}
fn clean(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

impl Memory {
    #[cfg(test)]
    pub fn open(
        path: &std::path::Path,
        thread_file: PathBuf,
    ) -> std::result::Result<Self, BrainError> {
        let store = BrainStore::open(path)?;
        Self::with_store(store, thread_file)
    }
    pub fn with_store(
        store: BrainStore,
        thread_file: PathBuf,
    ) -> std::result::Result<Self, BrainError> {
        let owner = store
            .create_entity(&commit("owner", "me"), EntityKind::Person, "Me")?
            .value
            .id;
        let profile = thread_file.parent().map(PathBuf::from).unwrap_or_default();
        Ok(Self {
            store,
            owner,
            meetings: profile.join("meetings"),
            biography: profile.join("biography"),
            extracting: Mutex::new(()),
            thread_file,
        })
    }

    fn entity(&self, kind: EntityKind, name: &str) -> std::result::Result<Entity, BrainError> {
        let name = clean(name);
        if kind == EntityKind::Person
            && matches!(
                name.to_lowercase().as_str(),
                "me" | "나" | "i" | "user" | "저"
            )
        {
            return self.store.get_entity(&self.owner);
        }
        let key = format!("{}\u{1f}{}", kind.as_str(), name.to_lowercase());
        Ok(self
            .store
            .create_entity(&commit("entity", &key), kind, &name)?
            .value)
    }

    /// Record one completed chat turn as a Brain event with its searchable text.
    pub fn ingest_turn(
        &self,
        thread: &str,
        message: &str,
        user: &str,
        assistant: &str,
        at: i64,
    ) -> std::result::Result<(String, String), BrainError> {
        let body = format!("{user}\n\n{assistant}");
        let title: String = user.lines().next().unwrap_or("").chars().take(80).collect();
        let key = format!("turn\u{1f}{thread}\u{1f}{message}");
        let event = self.store.record_event(
            &commit("event", &key),
            NewEvent {
                channel: EventChannel::T3,
                source_account: "desktop-chat".into(),
                source_object: thread.into(),
                source_revision: message.into(),
                segment_key: "turn".into(),
                thread_key: Some(thread.into()),
                occurred_at: at,
                trust: EventTrust::Direct,
                source_ref: json!({"threadId": thread, "messageId": message, "title": title}),
                content_hash: hash(&body),
            },
        )?;
        let id = event.value.id;
        self.store.add_search_doc(
            &commit("doc", &key),
            NewSearchDoc {
                event_id: id.clone(),
                span_key: "body".into(),
                normalized_text: body.clone(),
            },
        )?;
        self.store.link_event_entity(
            &commit("link", &format!("{key}\u{1f}owner")),
            &id,
            &self.owner,
            EventRole::Speaker,
        )?;
        Ok((id, body))
    }

    fn evidence(&self, event: &str, body: &str, quote: &str) -> Vec<ClaimEvidenceInput> {
        vec![ClaimEvidenceInput {
            event_id: event.into(),
            span: span_of(body, quote),
            polarity: EvidencePolarity::Supports,
            extractor_version: EXTRACTOR.into(),
        }]
    }

    fn edge(
        &self,
        event: &str,
        body: &str,
        subject: &Entity,
        predicate: ClaimPredicate,
        object: &Entity,
    ) -> std::result::Result<(), BrainError> {
        let slot = format!(
            "{}\u{1f}{}\u{1f}{}",
            subject.id,
            predicate.as_str(),
            object.id
        );
        self.store.add_claim(
            &commit("claim", &format!("{event}\u{1f}{slot}")),
            &subject.id,
            NewClaim {
                slot_key: slot,
                predicate,
                object_entity_id: Some(object.id.clone()),
                value: None,
                valid_from: None,
                confidence: 0.7,
                provenance: Provenance::Ai,
                source_event_id: event.into(),
                evidence: self.evidence(event, body, &object.display_name),
            },
        )?;
        Ok(())
    }

    fn mention(&self, event: &str, entity: &Entity) -> std::result::Result<(), BrainError> {
        if entity.id == self.owner {
            return Ok(());
        }
        self.store.link_event_entity(
            &commit("link", &format!("{event}\u{1f}{}", entity.id)),
            event,
            &entity.id,
            EventRole::Mentioned,
        )?;
        Ok(())
    }

    /// Write one extraction result against the turn event it came from.
    pub fn apply(
        &self,
        event: &str,
        body: &str,
        x: Extraction,
    ) -> std::result::Result<(), BrainError> {
        let tz = local_timezone();
        for p in x.people.iter().filter(|p| !clean(&p.name).is_empty()) {
            let person = self.entity(EntityKind::Person, &p.name)?;
            if person.id == self.owner {
                continue;
            }
            self.mention(event, &person)?;
            if let Some(org) = p.org.as_deref().filter(|o| !clean(o).is_empty()) {
                let org = self.entity(EntityKind::Org, org)?;
                self.mention(event, &org)?;
                self.edge(event, body, &person, ClaimPredicate::WorksAt, &org)?;
            }
            if let Some(role) = p.role.as_deref().map(clean).filter(|r| !r.is_empty()) {
                let slot = format!("{}\u{1f}role", person.id);
                self.store.add_claim(
                    &commit("claim", &format!("{event}\u{1f}{slot}")),
                    &person.id,
                    NewClaim {
                        slot_key: slot,
                        predicate: ClaimPredicate::Role,
                        object_entity_id: None,
                        value: Some(Value::String(role.clone())),
                        valid_from: None,
                        confidence: 0.7,
                        provenance: Provenance::Ai,
                        source_event_id: event.into(),
                        evidence: self.evidence(event, body, &role),
                    },
                )?;
            }
        }
        for p in x.projects.iter().filter(|p| !clean(&p.name).is_empty()) {
            let project = self.entity(EntityKind::Project, &p.name)?;
            self.mention(event, &project)?;
            for name in p.people.iter().filter(|n| !clean(n).is_empty()) {
                let person = self.entity(EntityKind::Person, name)?;
                if person.id != self.owner {
                    self.mention(event, &person)?;
                    self.edge(event, body, &person, ClaimPredicate::WorksOn, &project)?;
                }
            }
        }
        for p in x.promises.iter().filter(|p| !clean(&p.action).is_empty()) {
            let from = self.entity(EntityKind::Person, &p.from)?;
            let to = self.entity(EntityKind::Person, &p.to)?;
            if from.id == to.id {
                continue;
            }
            self.mention(event, &from)?;
            self.mention(event, &to)?;
            let due = p
                .due
                .as_deref()
                .filter(|d| d.len() == 10 && d.as_bytes()[4] == b'-' && d.as_bytes()[7] == b'-')
                .map(|d| DueSpec::LocalDate {
                    date: d.into(),
                    timezone: tz.clone(),
                });
            let key = hash(&format!(
                "{}\u{1f}{}\u{1f}{}",
                from.id,
                to.id,
                clean(&p.action).to_lowercase()
            ));
            self.store.add_promise(
                &commit("promise", &key),
                NewPromise {
                    commitment_key: key.clone(),
                    promisor_id: from.id.clone(),
                    beneficiary_id: to.id.clone(),
                    action: clean(&p.action),
                    source_event_id: event.into(),
                    source_span: span_of(body, &p.quote),
                    due,
                },
                None,
            )?;
        }
        for d in x.decisions.iter().filter(|d| !clean(&d.text).is_empty()) {
            let subject = match d.project.as_deref().filter(|p| !clean(p).is_empty()) {
                Some(name) => self.entity(EntityKind::Project, name)?,
                None => self.store.get_entity(&self.owner)?,
            };
            self.mention(event, &subject)?;
            let topic = if clean(&d.key).is_empty() {
                clean(&d.text).to_lowercase()
            } else {
                clean(&d.key).to_lowercase()
            };
            let slot = format!("{}\u{1f}decision\u{1f}{topic}", subject.id);
            let mut value = json!({"text": clean(&d.text)});
            if let Some(why) = d.why.as_deref().map(clean).filter(|w| !w.is_empty()) {
                value["why"] = json!(why);
            }
            if let Some(by) = d.decided_by.as_deref().map(clean).filter(|w| !w.is_empty()) {
                value["decidedBy"] = json!(by);
            }
            self.store.add_claim(
                &commit("claim", &format!("{event}\u{1f}{slot}")),
                &subject.id,
                NewClaim {
                    slot_key: slot,
                    predicate: ClaimPredicate::Decision,
                    object_entity_id: None,
                    value: Some(value),
                    valid_from: None,
                    confidence: 0.7,
                    provenance: Provenance::Ai,
                    source_event_id: event.into(),
                    evidence: self.evidence(event, body, &d.quote),
                },
            )?;
        }
        Ok(())
    }

    /// The extraction prompt for one turn, with the names and decision keys
    /// Brain already knows so repeated mentions resolve to the same rows.
    pub fn prompt(&self, body: &str) -> std::result::Result<String, BrainError> {
        let index = self.store.memory_index()?;
        let names = |kind: EntityKind| {
            index
                .entries
                .iter()
                .filter(|e| e.entity.kind == kind && e.entity.id != self.owner)
                .map(|e| e.entity.display_name.clone())
                .take(200)
                .collect::<Vec<_>>()
        };
        let keys: Vec<Value> = index
            .decisions
            .iter()
            .filter(|d| d.replaced_by.is_none())
            .map(|d| json!({"key": d.claim.slot_key.rsplit('\u{1f}').next(), "text": d.claim.value.as_ref().and_then(|v| v["text"].as_str())}))
            .take(100)
            .collect();
        Ok(format!(
            r#"You keep Arca's memory for the user. Read the chat turn between the markers and reply with one JSON object only, no prose and no code fence:
{{"people":[{{"name":"","org":null,"role":null}}],"projects":[{{"name":"","people":[]}}],"promises":[{{"from":"me","to":"","action":"","due":null,"quote":""}}],"decisions":[{{"key":"","text":"","why":null,"decidedBy":null,"project":null,"quote":""}}]}}
Rules:
- "me" is the user. Never list the user or the assistant as a person.
- Record only what the user states as fact. Skip the assistant's suggestions, questions, and hypotheticals.
- promises: something one side said they will do for the other. "from" owes it, "to" is owed it; one of them is "me". "due" is YYYY-MM-DD or null.
- decisions: something the user says was decided. "text" is one sentence in first person plural in the turn's language: Korean "우리는 …하기로 했다.", English "We decided to …". "key" is a short kebab-case topic; reuse a known key when the decision changes an earlier one. "project" names the project it belongs to, or null.
- "quote" is copied exactly from the turn.
- Use the known spellings of names. Use empty arrays when nothing applies.
Known people: {people}
Known projects: {projects}
Known decisions: {keys}
<<<TURN
{body}
TURN>>>"#,
            people = json!(names(EntityKind::Person)),
            projects = json!(names(EntityKind::Project)),
            keys = Value::Array(keys),
        ))
    }

    fn receipt(
        &self,
        g: &Gesture,
        hash: &str,
        memory_ref: Option<String>,
        run_id: Option<String>,
    ) -> std::result::Result<Option<Value>, BrainError> {
        let action = g.action.clone().unwrap_or_default();
        let stored = match self.store.add_gesture_receipt(GestureInput {
            user_id: self.owner.clone(),
            collection_id: g.collection_id.clone(),
            origin: ORIGIN.into(),
            command_id: g.command_id.clone(),
            request_hash: hash.into(),
            target_ref: format!(
                "{}/{}@{}",
                g.target.thread_id, g.target.message_id, g.target.source_revision
            ),
            action,
            mapping_version: 1,
            state: "accepted".into(),
            memory_ref,
            run_id,
        }) {
            Ok(r) => r,
            Err(BrainError::Conflict(_)) => return Ok(None),
            Err(e) => return Err(e),
        };
        Ok(Some(self.receipt_json(&stored.value, stored.existed)?))
    }

    fn receipt_json(
        &self,
        r: &arca_brain::GestureReceipt,
        existed: bool,
    ) -> std::result::Result<Value, BrainError> {
        let mut v = json!({"gestureId": r.gesture_id, "acceptedSeq": self.store.current_seq()?, "status": if existed {"deduplicated"} else {"accepted"}});
        if let Some(m) = &r.memory_ref {
            v["memoryRef"] = json!(m);
        }
        if let Some(run) = &r.run_id {
            v["runId"] = json!(run);
        }
        Ok(v)
    }

    /// The stored receipt for this command, a conflict for a reused command
    /// id with another body, or `None` when the gesture is new.
    fn replay(
        &self,
        g: &Gesture,
        hash: &str,
    ) -> std::result::Result<Option<GestureOutcome>, BrainError> {
        let id = gesture_id(&self.owner, &g.command_id);
        match self.store.get_gesture_receipt(&id) {
            Ok(r) if r.request_hash == hash => {
                Ok(Some(GestureOutcome::Done(self.receipt_json(&r, true)?)))
            }
            Ok(_) => Ok(Some(GestureOutcome::Conflict)),
            Err(BrainError::NotFound(_)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Remember and taste commit here; execute reports [`GestureOutcome::NeedsRun`].
    pub fn gesture(&self, g: &Gesture) -> std::result::Result<GestureOutcome, BrainError> {
        if g.kind != "highlight" {
            return Ok(GestureOutcome::Invalid(
                "only highlight gestures are supported",
            ));
        }
        let quote = g.target.quote.trim();
        if g.command_id.trim().is_empty()
            || g.collection_id.trim().is_empty()
            || g.target.thread_id.trim().is_empty()
            || g.target.message_id.trim().is_empty()
            || quote.is_empty()
            || quote.len() > 16 * 1024
            || g.target.start_byte < 0
            || g.target.end_byte < g.target.start_byte
        {
            return Ok(GestureOutcome::Invalid("invalid highlight"));
        }
        let hash = request_hash(g);
        if let Some(done) = self.replay(g, &hash)? {
            return Ok(done);
        }
        let predicate = match g.action.as_deref() {
            Some("remember") => ClaimPredicate::Note,
            Some("taste") => ClaimPredicate::Preference,
            Some("execute") => return Ok(GestureOutcome::NeedsRun),
            _ => return Ok(GestureOutcome::Invalid("unknown highlight action")),
        };
        let key = format!("gesture\u{1f}{}\u{1f}{}", self.owner, g.command_id);
        let event = self.store.record_event(
            &commit("event", &key),
            NewEvent {
                channel: EventChannel::T3,
                source_account: "desktop-chat".into(),
                source_object: g.target.thread_id.clone(),
                source_revision: g.target.source_revision.clone(),
                segment_key: format!("highlight:{}:{}-{}", g.target.message_id, g.target.start_byte, g.target.end_byte),
                thread_key: Some(g.target.thread_id.clone()),
                occurred_at: now_ms(),
                trust: EventTrust::Direct,
                source_ref: json!({"threadId": g.target.thread_id, "messageId": g.target.message_id, "title": quote.chars().take(80).collect::<String>()}),
                content_hash: hash.clone(),
            },
        )?;
        let event_id = event.value.id;
        self.store.add_search_doc(
            &commit("doc", &key),
            NewSearchDoc {
                event_id: event_id.clone(),
                span_key: "body".into(),
                normalized_text: quote.into(),
            },
        )?;
        // A highlight that names a person or project lands on that page; otherwise on the owner.
        let subject = if predicate == ClaimPredicate::Note {
            self.subject_for(quote)?
        } else {
            self.owner.clone()
        };
        if subject != self.owner {
            self.store.link_event_entity(
                &commit("link", &format!("{key}\u{1f}{subject}")),
                &event_id,
                &subject,
                EventRole::Mentioned,
            )?;
        }
        let slot = format!(
            "{subject}\u{1f}{}\u{1f}{}",
            predicate.as_str(),
            g.command_id
        );
        let claim = self.store.add_claim(
            &commit("claim", &key),
            &subject,
            NewClaim {
                slot_key: slot,
                predicate,
                object_entity_id: None,
                value: Some(match g.target.author.as_deref() {
                    Some(author @ ("user" | "assistant")) => {
                        json!({"text": quote, "author": author})
                    }
                    _ => text_value(quote),
                }),
                valid_from: None,
                confidence: 1.0,
                provenance: Provenance::User,
                source_event_id: event_id.clone(),
                evidence: vec![ClaimEvidenceInput {
                    event_id: event_id.clone(),
                    span: SourceSpan::Text {
                        start_byte: 0,
                        end_byte: quote.len() as i64,
                    },
                    polarity: EvidencePolarity::Supports,
                    extractor_version: "highlight".into(),
                }],
            },
        )?;
        let Some(receipt) = self.receipt(g, &hash, Some(claim.value.id), None)? else {
            return Ok(GestureOutcome::Conflict);
        };
        let family = if predicate == ClaimPredicate::Note {
            "remember"
        } else {
            "taste"
        };
        self.store.record_gesture_mark(
            &commit("mark", &key),
            GestureMarkInput {
                gesture_id: gesture_id(&self.owner, &g.command_id),
                user_id: self.owner.clone(),
                collection_id: g.collection_id.clone(),
                action_family: family.into(),
                canonical_target: format!(
                    "{}/{}:{}-{}",
                    g.target.thread_id, g.target.message_id, g.target.start_byte, g.target.end_byte
                ),
                event_id,
            },
        )?;
        Ok(GestureOutcome::Done(receipt))
    }

    pub fn record_execute(
        &self,
        g: &Gesture,
        run: &str,
    ) -> std::result::Result<GestureOutcome, BrainError> {
        Ok(
            match self.receipt(g, &request_hash(g), None, Some(run.into()))? {
                Some(v) => GestureOutcome::Done(v),
                None => GestureOutcome::Conflict,
            },
        )
    }

    fn subject_for(&self, quote: &str) -> std::result::Result<String, BrainError> {
        let lower = quote.to_lowercase();
        let index = self.store.memory_index()?;
        Ok(index
            .entries
            .iter()
            .filter(|e| {
                e.entity.id != self.owner
                    && matches!(e.entity.kind, EntityKind::Person | EntityKind::Project)
            })
            .filter(|e| lower.contains(&e.entity.display_name.to_lowercase()))
            .max_by_key(|e| e.entity.display_name.chars().count())
            .map_or_else(|| self.owner.clone(), |e| e.entity.id.clone()))
    }

    // ---- reads ----

    fn source(&self, event_id: &str, span: &SourceSpan) -> Value {
        let Ok(event) = self.store.get_event(event_id) else {
            return Value::Null;
        };
        let body = self
            .store
            .event_text(event_id)
            .ok()
            .flatten()
            .unwrap_or_default();
        let (quote, before, after) = match span {
            SourceSpan::Text {
                start_byte,
                end_byte,
            } => {
                let (s, e) = (*start_byte as usize, *end_byte as usize);
                match (body.get(..s), body.get(s..e), body.get(e..)) {
                    (Some(b), Some(q), Some(a)) => (q.to_owned(), tail(b, 80), head(a, 80)),
                    _ => (String::new(), String::new(), String::new()),
                }
            }
            _ => (head(&body, 160), String::new(), String::new()),
        };
        json!({"eventId": event.id, "channel": event.channel.as_str(), "occurredAt": event.occurred_at,
               "threadId": event.source_ref["threadId"], "title": event.source_ref["title"],
               "quote": quote, "before": before, "after": after})
    }

    fn promise_json(&self, p: &Promise) -> Value {
        let projects: Vec<String> = self
            .store
            .event_entities(&p.source_event_id)
            .unwrap_or_default()
            .into_iter()
            .filter(|e| e.kind == EntityKind::Project)
            .map(|e| e.id)
            .collect();
        json!({"id": p.id, "projectIds": projects, "promisorId": p.promisor_id, "beneficiaryId": p.beneficiary_id, "action": p.action,
               "status": p.status.as_str(), "dueAt": p.due_at, "dueLocalDate": p.due_local_date, "dueTimezone": p.due_timezone,
               "source": self.source(&p.source_event_id, &p.source_span)})
    }

    fn claim_source(&self, c: &Claim) -> Vec<Value> {
        self.store
            .claim_evidence(&c.id)
            .unwrap_or_default()
            .iter()
            .map(|e| {
                let mut v = self.source(&e.event_id, &e.span);
                v["polarity"] = json!(e.polarity.as_str());
                v
            })
            .collect()
    }

    fn claim_json(&self, c: &Claim) -> Value {
        let value = match (&c.object_entity_id, &c.value) {
            (Some(id), _) => self
                .store
                .get_entity(id)
                .map(|e| e.display_name)
                .unwrap_or_default(),
            (None, Some(Value::String(s))) => s.clone(),
            (None, Some(v)) => v["text"]
                .as_str()
                .map_or_else(|| v.to_string(), str::to_owned),
            (None, None) => String::new(),
        };
        json!({"id": c.id, "subjectId": c.subject_id, "slotKey": c.slot_key, "predicate": c.predicate.as_str(),
               "value": value, "objectEntityId": c.object_entity_id, "validFrom": c.valid_from, "validTo": c.valid_to,
               "provenance": c.provenance.as_str(), "superseded": c.recorded_to.is_some(),
               "why": c.value.as_ref().and_then(|v| v.get("why")), "decidedBy": c.value.as_ref().and_then(|v| v.get("decidedBy")),
               "evidence": self.claim_source(c)})
    }

    pub fn index_json(&self) -> std::result::Result<Value, BrainError> {
        let index = self.store.memory_index()?;
        let entries: Vec<Value> = index
            .entries
            .iter()
            .filter(|e| e.entity.id != self.owner)
            .map(|e| json!({"id": e.entity.id, "kind": e.entity.kind.as_str(), "name": e.entity.display_name,
                            "lastAt": e.last_interaction_at, "role": e.role,
                            "org": e.org.as_ref().map(|o| json!({"id": o.id, "name": o.display_name}))}))
            .collect();
        let decisions: Vec<Value> = index
            .decisions
            .iter()
            .map(|d| {
                let mut v = self.claim_json(&d.claim);
                v["replacedBy"] = json!(d.replaced_by);
                v
            })
            .collect();
        Ok(json!({"ownerId": self.owner, "entries": entries,
                  "memoryCount": index.claim_count + index.promises.len() as i64,
                  "promises": index.promises.iter().map(|p| self.promise_json(p)).collect::<Vec<_>>(),
                  "decisions": decisions}))
    }

    pub fn entity_json(&self, id: &str) -> std::result::Result<Value, BrainError> {
        let d = self.store.get_dossier(id)?;
        let history: Vec<Value> = self
            .store
            .claims_for_subject(id, None)?
            .iter()
            .filter(|c| c.recorded_to.is_some() || c.valid_to.is_some())
            .map(|c| self.claim_json(c))
            .collect();
        let events: Vec<Value> = self
            .store
            .entity_episodes(id, 40)?
            .iter()
            .map(|e| self.episode_json(e))
            .collect();
        let links: Vec<Value> = self
            .store
            .linked_entities(id)?
            .iter()
            .filter(|e| e.id != self.owner)
            .map(|e| json!({"id": e.id, "kind": e.kind.as_str(), "name": e.display_name}))
            .collect();
        Ok(
            json!({"entity": {"id": d.entity.id, "kind": d.entity.kind.as_str(), "name": d.entity.display_name},
                  "facts": d.facts.iter().map(|c| self.claim_json(c)).collect::<Vec<_>>(),
                  "history": history,
                  "owedBy": d.open_promises_as_promisor.iter().map(|p| self.promise_json(p)).collect::<Vec<_>>(),
                  "owedTo": d.open_promises_as_beneficiary.iter().map(|p| self.promise_json(p)).collect::<Vec<_>>(),
                  "events": events, "links": links}),
        )
    }

    /// One event as a link to its source: a chat thread or a local meeting.
    fn episode_json(&self, e: &arca_brain::Event) -> Value {
        let meeting = e.source_ref["meetingId"].as_str().and_then(|id| {
            let path = self.meetings.join(id).join("meeting.json");
            let m: Value = serde_json::from_slice(&std::fs::read(path).ok()?).ok()?;
            Some((id.to_owned(), m))
        });
        let (meeting_id, title, duration, tldr) = match &meeting {
            Some((id, m)) => (
                Some(id.clone()),
                m["notes"]["title"].as_str().map(str::to_owned),
                m["durationMs"].as_i64(),
                m["notes"]["tldr"].as_str().map(str::to_owned),
            ),
            None => (
                None,
                e.source_ref["title"].as_str().map(str::to_owned),
                None,
                None,
            ),
        };
        json!({"eventId": e.id, "channel": e.channel.as_str(), "occurredAt": e.occurred_at,
               "threadId": e.source_ref["threadId"], "meetingId": meeting_id, "title": title,
               "durationMs": duration, "tldr": tldr})
    }

    /// The user's own words saved with Remember, newest first. No AI output.
    pub fn writings_json(&self) -> std::result::Result<Value, BrainError> {
        let rows: Vec<Value> = self
            .store
            .claims_by_predicate(ClaimPredicate::Note)?
            .iter()
            .filter(|c| c.value.as_ref().is_some_and(|v| v["author"] == "user"))
            .map(|c| self.claim_json(c))
            .collect();
        Ok(json!({"writings": rows}))
    }

    fn day_file(&self, day: &str) -> PathBuf {
        self.biography.join(format!("{day}.json"))
    }

    /// Daily entries, newest first, for days before `before`: what happened
    /// (episodes), who you met, promises made and decisions taken that day,
    /// plus the generated summary when it is current for the day's events.
    pub fn days_json(
        &self,
        offset: i64,
        before: Option<&str>,
        limit: i64,
    ) -> std::result::Result<Value, BrainError> {
        let index = self.store.memory_index()?;
        let ledger = self.store.list_promises(None)?;
        let mut days = Vec::new();
        for (day, events) in self.store.activity_days(offset, before, limit)? {
            let ids: std::collections::BTreeSet<&str> =
                events.iter().map(|e| e.id.as_str()).collect();
            let mut people = std::collections::BTreeMap::new();
            let mut person = |id: &str| {
                if id == self.owner || people.contains_key(id) {
                    return;
                }
                if let Some(e) = index
                    .entries
                    .iter()
                    .find(|e| e.entity.id == id && e.entity.kind == EntityKind::Person)
                {
                    people.insert(id.to_owned(), e.entity.display_name.clone());
                }
            };
            for e in &events {
                for linked in self.store.event_entities(&e.id).unwrap_or_default() {
                    person(&linked.id);
                }
            }
            let promises: Vec<Value> = ledger
                .iter()
                .filter(|p| ids.contains(p.source_event_id.as_str()))
                .inspect(|p| {
                    person(&p.promisor_id);
                    person(&p.beneficiary_id);
                })
                .map(|p| self.promise_json(p))
                .collect();
            let decisions: Vec<Value> = index
                .decisions
                .iter()
                .filter(|d| {
                    self.store
                        .claim_evidence(&d.claim.id)
                        .unwrap_or_default()
                        .iter()
                        .any(|ev| ids.contains(ev.event_id.as_str()))
                })
                .map(|d| {
                    let mut v = self.claim_json(&d.claim);
                    v["replacedBy"] = json!(d.replaced_by);
                    v
                })
                .collect();
            let key = day_key(&events);
            let summary = std::fs::read(self.day_file(&day))
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                .filter(|v| v["key"] == key)
                .and_then(|v| v["text"].as_str().map(str::to_owned));
            days.push(json!({"day": day, "key": key, "summary": summary,
                "episodes": events.iter().map(|e| self.episode_json(e)).collect::<Vec<_>>(),
                "people": people.iter().map(|(id, name)| json!({"id": id, "name": name})).collect::<Vec<_>>(),
                "promises": promises, "decisions": decisions}));
        }
        Ok(json!({"days": days}))
    }

    /// The material and prompt for one day's summary, or `None` when the day
    /// has no events or its summary is already current.
    pub fn day_prompt(
        &self,
        day: &str,
        offset: i64,
        lang: &str,
    ) -> std::result::Result<Option<(String, String)>, BrainError> {
        let next = next_day(day);
        let Some((_, events)) = self
            .store
            .activity_days(offset, next.as_deref(), 1)?
            .into_iter()
            .find(|(d, _)| d == day)
        else {
            return Ok(None);
        };
        let key = day_key(&events);
        let current = std::fs::read(self.day_file(day))
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok());
        if current.is_some_and(|v| v["key"] == key) {
            return Ok(None);
        }
        let mut material = String::new();
        for e in events.iter().rev() {
            let ep = self.episode_json(e);
            let body = self.store.event_text(&e.id)?.unwrap_or_default();
            let text = match ep["tldr"].as_str() {
                Some(tldr) => format!("Meeting \"{}\": {tldr}", ep["title"].as_str().unwrap_or("")),
                None => body.chars().take(1500).collect(),
            };
            if !text.trim().is_empty() {
                material.push_str(&format!(
                    "- [{}] {}\n",
                    e.channel.as_str(),
                    text.replace('\n', " ")
                ));
            }
            if material.len() > 24_000 {
                break;
            }
        }
        if material.trim().is_empty() {
            return Ok(None);
        }
        let language = if lang == "ko" {
            "Korean (해요체 is wrong here; write plain diary style, 했다체)"
        } else {
            "English"
        };
        Ok(Some((
            key,
            format!(
                "Write the user's diary entry for {day} from the material below. Write in {language}, first person, 2 to 4 short sentences: what happened, who they met, what they promised or decided. Use only the material. No headings, no lists, no emoji, no quotes around the reply. Reply with the entry only.\n<<<DAY\n{material}DAY>>>"
            ),
        )))
    }

    pub fn save_day(&self, day: &str, key: &str, text: &str) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.biography)?;
        let tmp = self.day_file(day).with_extension("tmp");
        std::fs::write(&tmp, json!({"key": key, "text": text}).to_string())?;
        std::fs::rename(tmp, self.day_file(day))
    }

    pub fn search_json(&self, q: &str) -> std::result::Result<Value, BrainError> {
        let claims: Vec<Value> = self
            .store
            .search_claims(q)?
            .iter()
            .filter(|c| {
                matches!(
                    c.predicate,
                    ClaimPredicate::Note
                        | ClaimPredicate::Preference
                        | ClaimPredicate::Role
                        | ClaimPredicate::ContactPreference
                        | ClaimPredicate::ContractTerm
                        | ClaimPredicate::Affiliation
                )
            })
            .map(|c| self.claim_json(c))
            .collect();
        Ok(json!({"claims": claims}))
    }

    pub fn memory_thread(&self) -> Option<String> {
        std::fs::read_to_string(&self.thread_file)
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| s.len() == 64)
    }
}

/// Identity of one day's material: its sorted event ids.
fn day_key(events: &[arca_brain::Event]) -> String {
    let mut ids: Vec<&str> = events.iter().map(|e| e.id.as_str()).collect();
    ids.sort_unstable();
    hash(&ids.join(","))
}
/// The calendar day after `YYYY-MM-DD`, for an exclusive upper bound.
fn next_day(day: &str) -> Option<String> {
    let format = time::macros::format_description!("[year]-[month]-[day]");
    let date = time::Date::parse(day, format).ok()?.next_day()?;
    date.format(format).ok()
}

fn head(s: &str, n: usize) -> String {
    s.chars().take(n).collect()
}
fn tail(s: &str, n: usize) -> String {
    let count = s.chars().count();
    s.chars().skip(count.saturating_sub(n)).collect()
}
fn gesture_id(owner: &str, command: &str) -> String {
    arca_brain::gesture_id(owner, ORIGIN, command)
}
fn request_hash(g: &Gesture) -> String {
    hash(&serde_json::to_string(g).unwrap_or_default())
}

/// The JSON object in a model reply, tolerating a code fence or prose around it.
pub(super) fn parse_extraction(reply: &str) -> Option<Extraction> {
    let start = reply.find('{')?;
    let end = reply.rfind('}')?;
    serde_json::from_str(reply.get(start..=end)?).ok()
}

// ---- routes ----

pub(super) async fn gestures(State(s): State<App>, Json(g): Json<Gesture>) -> Response {
    let memory = s.memory.clone();
    let probe = g.clone();
    let outcome = tokio::task::spawn_blocking(move || memory.gesture(&probe)).await;
    let outcome = match outcome {
        Ok(Ok(o)) => o,
        Ok(Err(e)) => return brain_err(e).into_response(),
        Err(_) => return Failure("memory store failed").into_response(),
    };
    let outcome = match outcome {
        GestureOutcome::NeedsRun => match execute(&s, &g).await {
            Ok(run) => {
                let memory = s.memory.clone();
                match tokio::task::spawn_blocking(move || memory.record_execute(&g, &run)).await {
                    Ok(Ok(o)) => o,
                    Ok(Err(e)) => return brain_err(e).into_response(),
                    Err(_) => return Failure("memory store failed").into_response(),
                }
            }
            Err(f) => return f.into_response(),
        },
        other => other,
    };
    match outcome {
        GestureOutcome::Done(v) => Json(v).into_response(),
        GestureOutcome::Conflict => (StatusCode::CONFLICT, Json(json!({"code":"idempotencyConflict","message":"this command id was used for a different gesture"}))).into_response(),
        GestureOutcome::Invalid(m) => (StatusCode::BAD_REQUEST, Json(json!({"code":"badRequest","message":m}))).into_response(),
        GestureOutcome::NeedsRun => Failure("execute did not start").into_response(),
    }
}

/// Start the execute run: a new approval-required chat thread on the
/// subscription engine, briefed with the highlighted text.
async fn execute(s: &App, g: &Gesture) -> Result<String> {
    let quote = g.target.quote.trim();
    let korean = quote
        .chars()
        .any(|c| ('\u{ac00}'..='\u{d7a3}').contains(&c));
    let brief = if korean {
        format!(
            "다음을 실행해 주세요. 외부로 보내거나 되돌리기 어려운 일은 하기 전에 먼저 물어봐 주세요.\n\n> {quote}"
        )
    } else {
        format!("Please do this. Ask before anything external or hard to undo.\n\n> {quote}")
    };
    let title: String = quote.chars().take(60).collect();
    let thread = super::create(State(s.clone()), Json(approval(Some(title))))
        .await?
        .0;
    let id = thread["id"]
        .as_str()
        .ok_or(Failure("invalid run identity"))?
        .to_owned();
    let (rpc, mut stream, mid) = turns::start(s, &id, brief.clone(), approval(None)).await?;
    let app = s.clone();
    let run = id.clone();
    tokio::spawn(async move {
        if let Ok(last) = turns::follow(&rpc, &mut stream, &run, &mid, None).await {
            let answer = last["markdown"].as_str().unwrap_or("").to_owned();
            after_turn(app, run, mid, brief, answer);
        }
    });
    Ok(id)
}

/// Gesture runs and memory extraction never act without asking.
fn approval(title: Option<String>) -> Selection {
    Selection {
        title,
        access: Some("approval-required".into()),
        ..Default::default()
    }
}

/// Record a finished turn and queue its extraction. Never fails the chat.
pub(super) fn after_turn(s: App, thread: String, message: String, user: String, assistant: String) {
    if s.memory.memory_thread().as_deref() == Some(thread.as_str()) {
        return;
    }
    tokio::spawn(async move {
        let memory = s.memory.clone();
        let ingested = tokio::task::spawn_blocking(move || {
            memory.ingest_turn(&thread, &message, &user, &assistant, now_ms())
        })
        .await;
        let Ok(Ok((event, body))) = ingested else {
            eprintln!("Arca memory: turn not recorded");
            return;
        };
        if let Err(e) = extract(&s, &event, &body).await {
            eprintln!("Arca memory: extraction skipped ({})", e.0);
        }
    });
}

/// The hidden thread every memory turn (extraction, day summaries) runs in.
async fn memory_thread(s: &App) -> Result<String> {
    if let Some(id) = s.memory.memory_thread()
        && s.detail(&id).await.is_ok()
    {
        return Ok(id);
    }
    let t = super::create(State(s.clone()), Json(approval(Some("Arca memory".into()))))
        .await?
        .0;
    let id = t["id"]
        .as_str()
        .ok_or(Failure("invalid memory thread"))?
        .to_owned();
    std::fs::write(&s.memory.thread_file, &id)?;
    let _rows = super::list(State(s.clone())).await;
    Ok(id)
}

async fn extract(s: &App, event: &str, body: &str) -> Result<()> {
    let _one = s.memory.extracting.lock().await;
    let memory = s.memory.clone();
    let text = body.to_owned();
    let prompt = tokio::task::spawn_blocking(move || memory.prompt(&text))
        .await
        .map_err(|_| Failure("memory store failed"))?
        .map_err(brain_err)?;
    let thread = memory_thread(s).await?;
    let last = turns::background(s, &thread, prompt, approval(None)).await?;
    let Some(x) = parse_extraction(last["markdown"].as_str().unwrap_or("")) else {
        return Err(Failure("extraction reply was not JSON"));
    };
    let memory = s.memory.clone();
    let (event, body) = (event.to_owned(), body.to_owned());
    tokio::task::spawn_blocking(move || memory.apply(&event, &body, x))
        .await
        .map_err(|_| Failure("memory store failed"))?
        .map_err(brain_err)?;
    eprintln!("Arca memory: turn extracted");
    Ok(())
}

#[derive(Deserialize)]
pub(super) struct DaysQuery {
    #[serde(default)]
    offset: i64,
    before: Option<String>,
}
pub(super) async fn days(
    State(s): State<App>,
    axum::extract::Query(q): axum::extract::Query<DaysQuery>,
) -> Response {
    let m = s.memory.clone();
    read(move || m.days_json(q.offset, q.before.as_deref(), 7)).await
}
pub(super) async fn writings(State(s): State<App>) -> Response {
    let m = s.memory.clone();
    read(move || m.writings_json()).await
}
#[derive(Deserialize)]
pub(super) struct SummaryRequest {
    #[serde(default)]
    offset: i64,
    #[serde(default)]
    lang: String,
}
/// Write one missing day's entry on the subscription engine, like meeting notes.
pub(super) async fn summarize_day(
    State(s): State<App>,
    Path(day): Path<String>,
    Json(r): Json<SummaryRequest>,
) -> Response {
    if next_day(&day).is_none() {
        return (
            StatusCode::BAD_REQUEST,
            Json(json!({"code":"badRequest","message":"day must be YYYY-MM-DD"})),
        )
            .into_response();
    }
    let _one = s.memory.extracting.lock().await;
    let m = s.memory.clone();
    let d = day.clone();
    let prompt =
        match tokio::task::spawn_blocking(move || m.day_prompt(&d, r.offset, &r.lang)).await {
            Ok(Ok(p)) => p,
            Ok(Err(e)) => return brain_err(e).into_response(),
            Err(_) => return Failure("memory store failed").into_response(),
        };
    let Some((key, prompt)) = prompt else {
        return Json(json!({"day": day, "generated": false})).into_response();
    };
    let result = async {
        let thread = memory_thread(&s).await?;
        let last = turns::background(&s, &thread, prompt, approval(None)).await?;
        let text = last["markdown"].as_str().unwrap_or("").trim().to_owned();
        if text.is_empty() {
            return Err(Failure("empty day summary"));
        }
        s.memory.save_day(&day, &key, &text)?;
        Ok(text)
    }
    .await;
    match result {
        Ok(text) => Json(json!({"day": day, "generated": true, "summary": text})).into_response(),
        Err(f) => f.into_response(),
    }
}

pub(super) async fn index(State(s): State<App>) -> Response {
    let m = s.memory.clone();
    read(move || m.index_json()).await
}
pub(super) async fn entity(State(s): State<App>, Path(id): Path<String>) -> Response {
    let m = s.memory.clone();
    read(move || m.entity_json(&id)).await
}
#[derive(Deserialize)]
pub(super) struct Query {
    q: String,
}
pub(super) async fn search(
    State(s): State<App>,
    axum::extract::Query(q): axum::extract::Query<Query>,
) -> Response {
    let m = s.memory.clone();
    read(move || m.search_json(&q.q)).await
}
async fn read(
    f: impl FnOnce() -> std::result::Result<Value, BrainError> + Send + 'static,
) -> Response {
    match tokio::task::spawn_blocking(f).await {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err(BrainError::NotFound(_))) => (
            StatusCode::NOT_FOUND,
            Json(json!({"code":"notFound","message":"no such memory page"})),
        )
            .into_response(),
        Ok(Err(e)) => brain_err(e).into_response(),
        Err(_) => Failure("memory store failed").into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn memory() -> Memory {
        Memory::with_store(
            BrainStore::open_in_memory().unwrap(),
            PathBuf::from("/nonexistent"),
        )
        .unwrap()
    }
    fn highlight(action: &str, command: &str, quote: &str) -> Gesture {
        serde_json::from_value(json!({"kind":"highlight","commandId":command,"collectionId":"chat","action":action,
            "target":{"threadId":"t1","messageId":"m1","sourceRevision":"r1","startByte":0,"endByte":quote.len(),"quote":quote}})).unwrap()
    }
    fn done(o: GestureOutcome) -> Value {
        match o {
            GestureOutcome::Done(v) => v,
            _ => panic!("expected a receipt"),
        }
    }

    #[test]
    fn extraction_fills_people_projects_promises_and_decisions() {
        let m = memory();
        let user = "Hana Kim from Example Studio leads Pilot. I'll send Hana the estimate by 2026-12-05. We decided to launch on Monday.";
        let (event, body) = m.ingest_turn("t1", "m1", user, "Noted.", 1_000).unwrap();
        let x = parse_extraction(r#"```json
{"people":[{"name":"Hana Kim","org":"Example Studio","role":"Design lead"}],
 "projects":[{"name":"Pilot","people":["Hana Kim"]}],
 "promises":[{"from":"me","to":"Hana Kim","action":"Send the estimate","due":"2026-12-05","quote":"I'll send Hana the estimate by 2026-12-05."}],
 "decisions":[{"key":"launch-day","text":"We decided to launch on Monday.","project":"Pilot","decidedBy":"me","quote":"We decided to launch on Monday."}]}
```"#).unwrap();
        m.apply(&event, &body, x).unwrap();
        let index = m.index_json().unwrap();
        let entries = index["entries"].as_array().unwrap();
        let hana = entries.iter().find(|e| e["name"] == "Hana Kim").unwrap();
        assert_eq!(hana["kind"], "person");
        assert_eq!(hana["org"]["name"], "Example Studio");
        assert_eq!(hana["role"], "Design lead");
        assert_eq!(hana["lastAt"], 1_000);
        assert!(
            entries
                .iter()
                .any(|e| e["name"] == "Pilot" && e["kind"] == "project")
        );
        assert!(
            entries.iter().all(|e| e["id"] != index["ownerId"]),
            "the owner is not a person page"
        );
        let promise = &index["promises"][0];
        assert_eq!(promise["promisorId"], index["ownerId"]);
        assert_eq!(promise["beneficiaryId"], hana["id"]);
        assert_eq!(promise["dueLocalDate"], "2026-12-05");
        assert_eq!(
            promise["source"]["quote"],
            "I'll send Hana the estimate by 2026-12-05."
        );
        assert_eq!(promise["source"]["threadId"], "t1");
        assert_eq!(
            promise["projectIds"][0],
            entries.iter().find(|e| e["name"] == "Pilot").unwrap()["id"]
        );
        let decision = &index["decisions"][0];
        assert_eq!(decision["value"], "We decided to launch on Monday.");
        assert_eq!(decision["decidedBy"], "me");
        assert!(decision["replacedBy"].is_null());
        let pilot = entries.iter().find(|e| e["name"] == "Pilot").unwrap();
        let page = m.entity_json(pilot["id"].as_str().unwrap()).unwrap();
        assert_eq!(page["links"][0]["name"], "Hana Kim");
        assert_eq!(page["facts"][0]["predicate"], "decision");
    }

    #[test]
    fn a_later_decision_on_the_same_key_replaces_the_earlier_one() {
        let m = memory();
        let decide = |msg: &str, text: &str| {
            let (event, body) = m.ingest_turn("t1", msg, text, "ok", 1_000).unwrap();
            let x = parse_extraction(
                &json!({"decisions":[{"key":"launch-day","text":text,"quote":text}]}).to_string(),
            )
            .unwrap();
            m.apply(&event, &body, x).unwrap();
        };
        decide("m1", "We decided to launch on Monday.");
        decide("m2", "We decided to launch on Friday.");
        let index = m.index_json().unwrap();
        let decisions = index["decisions"].as_array().unwrap();
        let current = decisions
            .iter()
            .find(|d| d["value"] == "We decided to launch on Friday.")
            .unwrap();
        let old = decisions
            .iter()
            .find(|d| d["value"] == "We decided to launch on Monday.")
            .unwrap();
        assert!(current["replacedBy"].is_null());
        assert_eq!(
            old["replacedBy"], current["id"],
            "the replaced decision stays visible and links forward"
        );
    }

    #[test]
    fn remember_writes_a_note_on_the_named_person_and_dedupes_by_command() {
        let m = memory();
        let (event, body) = m
            .ingest_turn("t1", "m0", "I met Hana Kim", "ok", 1_000)
            .unwrap();
        m.apply(
            &event,
            &body,
            parse_extraction(r#"{"people":[{"name":"Hana Kim"}]}"#).unwrap(),
        )
        .unwrap();
        let g = highlight("remember", "cmd-1", "Hana Kim prefers evening calls");
        let first = done(m.gesture(&g).unwrap());
        assert_eq!(first["status"], "accepted");
        assert!(first["memoryRef"].is_string());
        let hana = m.index_json().unwrap()["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == "Hana Kim")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let page = m.entity_json(&hana).unwrap();
        assert!(
            page["facts"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["predicate"] == "note"
                    && f["value"] == "Hana Kim prefers evening calls"
                    && f["provenance"] == "user")
        );
        let replay = done(m.gesture(&g).unwrap());
        assert_eq!(replay["status"], "deduplicated");
        assert_eq!(replay["gestureId"], first["gestureId"]);
        assert_eq!(replay["memoryRef"], first["memoryRef"]);
        assert!(matches!(
            m.gesture(&highlight("remember", "cmd-1", "something else"))
                .unwrap(),
            GestureOutcome::Conflict
        ));
        assert_eq!(
            m.search_json("evening").unwrap()["claims"][0]["value"],
            "Hana Kim prefers evening calls"
        );
    }

    #[test]
    fn taste_stores_a_preference_and_execute_asks_for_a_run() {
        let m = memory();
        let taste = done(
            m.gesture(&highlight("taste", "cmd-t", "short answers"))
                .unwrap(),
        );
        assert_eq!(taste["status"], "accepted");
        let owner = m.owner.clone();
        let facts = m.entity_json(&owner).unwrap()["facts"].clone();
        assert!(
            facts
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["predicate"] == "preference" && f["value"] == "short answers")
        );
        let exec = highlight("execute", "cmd-x", "draft the follow-up mail");
        assert!(matches!(
            m.gesture(&exec).unwrap(),
            GestureOutcome::NeedsRun
        ));
        let receipt = done(m.record_execute(&exec, "thread-9").unwrap());
        assert_eq!(receipt["runId"], "thread-9");
        assert_eq!(done(m.gesture(&exec).unwrap())["status"], "deduplicated");
        assert!(matches!(
            m.gesture(&highlight("shout", "cmd-y", "x")).unwrap(),
            GestureOutcome::Invalid(_)
        ));
    }

    #[test]
    fn writings_hold_only_the_users_own_words() {
        let m = memory();
        let mut mine = highlight("remember", "w-1", "My own plan for the launch");
        mine.target.author = Some("user".into());
        let mut theirs = highlight("remember", "w-2", "Arca suggested this wording");
        theirs.target.author = Some("assistant".into());
        done(m.gesture(&mine).unwrap());
        done(m.gesture(&theirs).unwrap());
        let writings = m.writings_json().unwrap();
        let rows = writings["writings"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["value"], "My own plan for the launch");
    }

    #[test]
    fn biography_groups_a_day_with_people_promises_decisions_and_caches_its_entry() {
        let dir = tempfile::tempdir().unwrap();
        let m = Memory::with_store(
            BrainStore::open_in_memory().unwrap(),
            dir.path().join("memory-thread"),
        )
        .unwrap();
        // 2026-11-30 10:00 and 2026-12-01 09:00 KST, read with a +09:00 offset.
        let (day1, day2) = (1_796_000_400_000, 1_796_083_200_000);
        let (e1, b1) = m
            .ingest_turn(
                "t1",
                "m1",
                "Met Hana Kim. I'll send her the estimate. We decided to ship Friday.",
                "ok",
                day1,
            )
            .unwrap();
        m.apply(&e1, &b1, parse_extraction(r#"{"people":[{"name":"Hana Kim"}],
            "promises":[{"from":"me","to":"Hana Kim","action":"Send the estimate","quote":"I'll send her the estimate."}],
            "decisions":[{"key":"ship","text":"We decided to ship Friday.","quote":"We decided to ship Friday."}]}"#).unwrap()).unwrap();
        m.ingest_turn("t2", "m2", "Quiet morning", "ok", day2)
            .unwrap();
        let days = m.days_json(540, None, 7).unwrap();
        let days = days["days"].as_array().unwrap();
        assert_eq!(
            days.iter()
                .map(|d| d["day"].as_str().unwrap())
                .collect::<Vec<_>>(),
            ["2026-12-01", "2026-11-30"]
        );
        let busy = &days[1];
        assert_eq!(busy["people"][0]["name"], "Hana Kim");
        assert_eq!(busy["promises"][0]["action"], "Send the estimate");
        assert_eq!(busy["decisions"][0]["value"], "We decided to ship Friday.");
        assert_eq!(busy["episodes"][0]["threadId"], "t1");
        assert!(busy["summary"].is_null());
        let (key, prompt) = m.day_prompt("2026-11-30", 540, "en").unwrap().unwrap();
        assert!(prompt.contains("Met Hana Kim"));
        assert!(
            !prompt.contains("Quiet morning"),
            "only that day's material"
        );
        m.save_day("2026-11-30", &key, "I met Hana and promised the estimate.")
            .unwrap();
        assert!(
            m.day_prompt("2026-11-30", 540, "en").unwrap().is_none(),
            "a current entry is not regenerated"
        );
        let again = m.days_json(540, Some("2026-12-01"), 7).unwrap();
        assert_eq!(
            again["days"][0]["summary"],
            "I met Hana and promised the estimate."
        );
        let hana = m.index_json().unwrap()["entries"]
            .as_array()
            .unwrap()
            .iter()
            .find(|e| e["name"] == "Hana Kim")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        let page = m.entity_json(&hana).unwrap();
        assert_eq!(
            page["events"][0]["threadId"], "t1",
            "episodes include the person's events"
        );
    }
}
