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

pub(super) const DEVICE: &str = "desktop-memory";
const ORIGIN: &str = "desktop";
const EXTRACTOR: &str = "desktop-chat-extract-v1";

pub(super) const EXTRACTION_SCHEMA: &str = r#"{"people":[{"name":"","org":null,"role":null}],"projects":[{"name":"","people":[]}],"promises":[{"from":"me","fromKind":"person","to":"","toKind":"person","action":"","due":null,"quote":""}],"decisions":[{"key":"","text":"","why":null,"decidedBy":null,"project":null,"quote":""}]}"#;
pub(super) const EXTRACTION_PEOPLE_RULES: &str = r#"- "people", project people, and promise sides of kind "person" require real names of individual humans (except "me" in a promise).
- Skip unnamed or role-only labels such as "상대방", "화자 1", "개발 담당", "friend", and "이름 미상". Omit the entire promise if a side is unnamed.
- Companies, services, banks, apps, and group chats never belong in people lists. Use "org" in "fromKind" or "toKind" for those promise sides and "person" for named humans or "me"."#;

pub(super) fn hash(text: &str) -> String {
    Sha256::digest(text.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
pub(super) fn commit(op: &str, key: &str) -> Commit {
    let id = hash(key);
    Commit::new(DEVICE, format!("{op}:{id}"), id)
}
pub(super) fn person_commit(name: &str, email: Option<&str>, location: &str) -> Commit {
    let key = arca_brain::person_name_key(name);
    let email = email.unwrap_or_default().to_lowercase();
    commit(
        "person",
        &format!("{key}\u{1f}{}\u{1f}{email}\u{1f}{location}", name.trim()),
    )
}

pub(super) fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}
pub(super) fn local_timezone() -> String {
    std::fs::read_link("/etc/localtime")
        .ok()
        .and_then(|p| {
            let p = p.to_string_lossy().into_owned();
            p.split_once("zoneinfo/").map(|(_, zone)| zone.to_owned())
        })
        .unwrap_or_else(|| "UTC".into())
}
pub(super) fn brain_err(e: BrainError) -> Failure {
    eprintln!("Arca memory: {e}");
    Failure("memory store failed")
}

pub(super) struct Memory {
    pub store: BrainStore,
    pub owner: String,
    /// The entity that owes the user every ask they give in chat (`asks.rs`).
    pub arca: String,
    pub asks: super::asks::Notebook,
    /// Local meetings (`<profile>/meetings/<id>/meeting.json`), for episode titles.
    meetings: PathBuf,
    biography: PathBuf,
    /// Serialize extraction and day-summary requests on the selected subscription.
    pub(super) extracting: Mutex<()>,
    executing: Mutex<()>,
    thread_file: PathBuf,
    /// Notes written in Memory waiting to be sorted (`notes.rs`).
    pub(super) notes: Arc<super::notes::Queue>,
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
#[serde(default, rename_all = "camelCase")]
struct ExtractedPromise {
    from: String,
    from_kind: Option<PromiseSideKind>,
    to: String,
    to_kind: Option<PromiseSideKind>,
    action: String,
    due: Option<String>,
    quote: String,
}
#[derive(Deserialize, Debug)]
#[serde(rename_all = "lowercase")]
enum PromiseSideKind {
    Person,
    Org,
}
impl PromiseSideKind {
    fn entity_kind(side: Option<Self>) -> EntityKind {
        match side {
            Some(Self::Org) => EntityKind::Org,
            None | Some(Self::Person) => EntityKind::Person,
        }
    }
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
    /// Wire hint only. The route overwrites this from the engine projection.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    author: Option<String>,
}

pub(super) enum GestureOutcome {
    Done(Value),
    Conflict,
    Invalid(&'static str),
    /// Execute needs a run started on the engine; the caller starts it and
    /// reserves a durable launch id before asking the engine.
    NeedsRun,
}

pub(super) fn span_of(body: &str, quote: &str) -> SourceSpan {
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

fn is_person_name(name: &str) -> bool {
    // ponytail: Catch obvious Korean and English placeholders only; the extractor classifies named entities.
    static PLACEHOLDER: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"(?i)이름\s+미상|\(미상\)|^(?:화자\s*\d*|speaker\s*\d+|상대방|friend|other)$|\s담당$",
        )
        .expect("valid person placeholder pattern")
    });
    let name = name.trim();
    !name.is_empty() && !PLACEHOLDER.is_match(name)
}

pub(super) fn is_placeholder_person(entity: &Entity) -> bool {
    entity.kind == EntityKind::Person && !is_person_name(&entity.display_name)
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
        // A topic, not a person: Arca never shows up among the people you met.
        let arca = store
            .create_entity(
                &commit("entity", "agent\u{1f}arca"),
                EntityKind::Topic,
                "Arca",
            )?
            .value
            .id;
        let profile = thread_file.parent().map(PathBuf::from).unwrap_or_default();
        // A profile at the file system root (tests) keeps its notebook in memory only.
        let notebook = match profile.file_name() {
            Some(_) => profile.join("asks.json"),
            None => PathBuf::new(),
        };
        Ok(Self {
            store,
            owner,
            arca,
            asks: super::asks::Notebook::open(notebook),
            meetings: profile.join("meetings"),
            biography: profile.join("biography"),
            extracting: Mutex::new(()),
            executing: Mutex::new(()),
            thread_file,
            notes: Default::default(),
        })
    }

    pub(super) fn person(
        &self,
        owners: &[String],
        name: &str,
        email: Option<&str>,
        observation: Option<arca_brain::MeetingPerson<'_>>,
    ) -> std::result::Result<Entity, BrainError> {
        let email = email.map(str::trim).filter(|value| !value.is_empty());
        let key = arca_brain::person_name_key(name);
        let exact_owner = owners
            .iter()
            .any(|owner| super::people_identity::full_owner_match(&key, owner));
        // The directory decides whether two observations belong together.
        // Only retrying this observation may replay the page-creation receipt.
        let location = observation
            .map(|o| format!("{}/{}", o.event, o.row))
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string());
        self.store.resolve_person(
            &person_commit(name, email, &location),
            name,
            email,
            (&self.owner, exact_owner),
            observation,
        )
    }

    fn entity(
        &self,
        kind: EntityKind,
        name: &str,
        owners: &[String],
    ) -> std::result::Result<Entity, BrainError> {
        let name = clean(name);
        if kind == EntityKind::Person {
            if matches!(
                name.to_lowercase().as_str(),
                "me" | "나" | "i" | "user" | "저" | "본인" | "owner"
            ) {
                return self.store.get_entity(&self.owner);
            }
            return self.person(owners, &name, None, None);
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
    #[cfg(test)]
    pub fn apply(
        &self,
        event: &str,
        body: &str,
        x: Extraction,
    ) -> std::result::Result<(), BrainError> {
        self.apply_with_owners(event, body, x, &[])
    }

    pub(super) fn apply_with_owners(
        &self,
        event: &str,
        body: &str,
        x: Extraction,
        owners: &[String],
    ) -> std::result::Result<(), BrainError> {
        let tz = local_timezone();
        for p in x.people.iter().filter(|p| is_person_name(&p.name)) {
            let person = self.entity(EntityKind::Person, &p.name, owners)?;
            if person.id == self.owner {
                continue;
            }
            self.mention(event, &person)?;
            if let Some(org) = p.org.as_deref().filter(|o| !clean(o).is_empty()) {
                let org = self.entity(EntityKind::Org, org, owners)?;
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
            let project = self.entity(EntityKind::Project, &p.name, owners)?;
            self.mention(event, &project)?;
            for name in p.people.iter().filter(|n| is_person_name(n)) {
                let person = self.entity(EntityKind::Person, name, owners)?;
                if person.id != self.owner {
                    self.mention(event, &person)?;
                    self.edge(event, body, &person, ClaimPredicate::WorksOn, &project)?;
                }
            }
        }
        for p in x
            .promises
            .into_iter()
            .filter(|p| !clean(&p.action).is_empty())
        {
            let from_kind = PromiseSideKind::entity_kind(p.from_kind);
            let to_kind = PromiseSideKind::entity_kind(p.to_kind);
            if p.from.trim().is_empty()
                || p.to.trim().is_empty()
                || (from_kind == EntityKind::Person && !is_person_name(&p.from))
                || (to_kind == EntityKind::Person && !is_person_name(&p.to))
            {
                continue;
            }
            let from = self.entity(from_kind, &p.from, owners)?;
            let to = self.entity(to_kind, &p.to, owners)?;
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
                Some(name) => self.entity(EntityKind::Project, name, owners)?,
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
                .filter(|e| !is_placeholder_person(&e.entity))
                .map(|e| e.entity.display_name.clone())
                .take(200)
                .collect::<Vec<_>>()
        };
        let keys: Vec<Value> = index
            .decisions
            .iter()
            .filter(|d| d.replaced_by.is_none())
            // A meeting's decision has no topic key to reuse and must not push out those that do.
            .filter_map(|d| Some((d.claim.slot_key.rsplit_once('\u{1f}')?.1, d)))
            .map(|(key, d)| json!({"key": key, "text": d.claim.value.as_ref().and_then(|v| v["text"].as_str())}))
            .take(100)
            .collect();
        Ok(format!(
            r#"You keep Arca's memory for the user. Read the chat turn between the markers and reply with one JSON object only, no prose and no code fence:
{schema}
Rules:
- "me" is the user. Never list the user or the assistant as a person.
{people_rules}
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
            schema = EXTRACTION_SCHEMA,
            people_rules = EXTRACTION_PEOPLE_RULES,
            people = json!(names(EntityKind::Person)),
            projects = json!(names(EntityKind::Project)),
            keys = Value::Array(keys),
            body = clip_turn(body),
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
            target_ref: serde_json::to_string(&g.target)?,
            action,
            mapping_version: 1,
            state: if run_id.is_some() {
                "launching"
            } else {
                "accepted"
            }
            .into(),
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
            Ok(r) if r.request_hash == hash && r.state == "launching" => {
                Ok(Some(GestureOutcome::NeedsRun))
            }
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
        let family = if predicate == ClaimPredicate::Note {
            "remember"
        } else {
            "taste"
        };
        let target = json!([
            self.owner,
            g.collection_id,
            g.target.thread_id,
            g.target.message_id,
            g.target.source_revision,
            g.target.start_byte,
            g.target.end_byte,
            g.action
        ])
        .to_string();
        // Each gesture family owns its evidence event, so forgetting a Remember
        // never revokes a Taste on the same words. A forgotten save stays
        // revoked; saving the same words again writes the next generation.
        let mut generation = 0;
        let (key, event_id) = loop {
            let (key, segment) = match generation {
                0 => (target.clone(), String::new()),
                n => (format!("{target}\u{1f}{n}"), format!("#{n}")),
            };
            let event = self.store.record_event(
                &commit("event", &key),
                NewEvent {
                    channel: EventChannel::T3,
                    source_account: "desktop-chat".into(),
                    source_object: g.target.thread_id.clone(),
                    source_revision: g.target.source_revision.clone(),
                    segment_key: format!("highlight:{family}:{}:{}-{}{segment}", g.target.message_id, g.target.start_byte, g.target.end_byte),
                    thread_key: Some(g.target.thread_id.clone()),
                    occurred_at: now_ms(),
                    trust: EventTrust::Direct,
                    source_ref: json!({"threadId": g.target.thread_id, "messageId": g.target.message_id, "title": quote.chars().take(80).collect::<String>()}),
                    content_hash: self::hash(quote),
                },
            )?;
            if !self.store.event_is_revoked(&event.value.id)? {
                break (key, event.value.id);
            }
            generation += 1;
        };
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
            self::hash(&key)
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
                        json!({"text": quote, "verifiedAuthor": author})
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
        self.store.record_gesture_mark(
            &commit("mark", &key),
            GestureMarkInput {
                gesture_id: gesture_id(&self.owner, &g.command_id),
                user_id: self.owner.clone(),
                collection_id: g.collection_id.clone(),
                action_family: family.into(),
                canonical_target: format!(
                    "{}/{}@{}:{}-{}",
                    g.target.thread_id,
                    g.target.message_id,
                    g.target.source_revision,
                    g.target.start_byte,
                    g.target.end_byte
                ),
                event_id,
            },
        )?;
        Ok(GestureOutcome::Done(receipt))
    }

    fn reserve_execute(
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

    pub(super) fn meeting_title(&self, id: &str) -> Option<String> {
        let raw = std::fs::read(self.meetings.join(id).join("meeting.json")).ok()?;
        let m: Value = serde_json::from_slice(&raw).ok()?;
        m["notes"]["title"].as_str().map(str::to_owned)
    }

    pub(super) fn source(&self, event_id: &str, span: &SourceSpan) -> Value {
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
        // A meeting's event carries only its id; the title is the notes' own, so a to-do can link to the notes page.
        let meeting_id = event.source_ref["meetingId"].as_str();
        let title = meeting_id
            .and_then(|id| self.meeting_title(id))
            .map_or_else(|| event.source_ref["title"].clone(), Value::String);
        json!({"eventId": event.id, "channel": event.channel.as_str(), "occurredAt": event.occurred_at,
               "threadId": event.source_ref["threadId"], "meetingId": meeting_id, "title": title,
               "quote": quote, "before": before, "after": after})
    }

    pub(super) fn promise_json(&self, p: &Promise) -> Value {
        self.promise_json_cached(
            p,
            &mut std::collections::HashMap::new(),
            self.review_ids().as_ref(),
        )
    }

    pub(super) fn review_ids(&self) -> Option<std::collections::HashSet<String>> {
        self.store
            .list_open_reviews(Some("promise_owner"))
            .ok()
            .map(|rows| rows.into_iter().map(|row| row.target_id).collect())
    }

    /// Promises as page rows. Meeting transcripts are read once per call.
    fn promises_json<'a>(&self, ps: impl IntoIterator<Item = &'a Promise>) -> Vec<Value> {
        let mut transcripts = std::collections::HashMap::new();
        let reviews = self.review_ids();
        ps.into_iter()
            .map(|p| self.promise_json_cached(p, &mut transcripts, reviews.as_ref()))
            .collect()
    }

    fn promise_json_cached(
        &self,
        p: &Promise,
        transcripts: &mut std::collections::HashMap<String, Option<Value>>,
        review_ids: Option<&std::collections::HashSet<String>>,
    ) -> Value {
        let mut projects: Vec<Entity> = self
            .store
            .event_entities(&p.source_event_id)
            .unwrap_or_default()
            .into_iter()
            .filter(|e| e.kind == EntityKind::Project)
            .collect();
        // A meeting is linked to every project said anywhere in it, but a
        // promise belongs only to the projects said where it was made. Keep
        // the ones named in the cited transcript span; if that span cannot
        // be read, keep none rather than guess.
        if let SourceSpan::Audio { start_ms, end_ms } = p.source_span
            && !projects.is_empty()
        {
            let said = self.meeting_words(&p.source_event_id, start_ms, end_ms, transcripts);
            projects.retain(|e| said.as_deref().is_some_and(|t| says(t, &e.display_name)));
        }
        let projects: Vec<String> = projects.into_iter().map(|e| e.id).collect();
        // A to-do the owner typed: only these can be discarded or reopened.
        let event = self.store.get_event(&p.source_event_id);
        let todo = event.as_ref().is_ok_and(super::todos::is_todo_event);
        let unclear = event.is_err() || review_ids.is_none_or(|ids| ids.contains(&p.id));
        json!({"id": p.id, "projectIds": projects, "promisorId": p.promisor_id, "beneficiaryId": p.beneficiary_id, "action": p.action,
               "status": p.status.as_str(), "dueAt": p.due_at, "dueLocalDate": p.due_local_date, "dueTimezone": p.due_timezone, "snoozeUntil": p.snooze_until,
               "todo": todo, "unclearWhose": unclear,
               "source": self.source(&p.source_event_id, &p.source_span)})
    }

    /// The words of the one transcript segment cited by `start_ms..=end_ms`
    /// in a local meeting. A meeting promise cites exactly the segment it was
    /// said in; if any other segment overlaps that span, none is chosen. The
    /// saved transcript is parsed once per meeting.
    pub(super) fn meeting_words(
        &self,
        event_id: &str,
        start_ms: i64,
        end_ms: i64,
        transcripts: &mut std::collections::HashMap<String, Option<Value>>,
    ) -> Option<String> {
        let event = self.store.get_event(event_id).ok()?;
        let id = event.source_ref["meetingId"].as_str()?.to_owned();
        let m = transcripts
            .entry(id)
            .or_insert_with_key(|id| {
                let path = self.meetings.join(id).join("meeting.json");
                serde_json::from_slice(&std::fs::read(path).ok()?).ok()
            })
            .as_ref()?;
        // Every segment that shares any time with the span. Exactly one, lying
        // within it, is the cited one; when another channel talks over it the
        // promise cannot be tied to either one's words, so none is chosen.
        let mut heard = m["segments"].as_array()?.iter().filter(|s| {
            s["startMs"].as_i64().is_some_and(|s| s < end_ms)
                && s["endMs"].as_i64().is_some_and(|e| e > start_ms)
        });
        match (heard.next(), heard.next()) {
            (Some(only), None)
                if only["startMs"].as_i64().is_some_and(|s| s >= start_ms)
                    && only["endMs"].as_i64().is_some_and(|e| e <= end_ms) =>
            {
                only["text"].as_str().map(str::to_owned)
            }
            _ => None,
        }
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
               "revision": c.recorded_from,
               "why": c.value.as_ref().and_then(|v| v.get("why")), "decidedBy": c.value.as_ref().and_then(|v| v.get("decidedBy")),
               "evidence": self.claim_source(c)})
    }

    pub fn index_json(&self) -> std::result::Result<Value, BrainError> {
        let index = self.store.memory_index()?;
        let entries: Vec<Value> = index
            .entries
            .iter()
            .filter(|e| e.entity.id != self.owner && e.entity.id != self.arca)
            .filter(|e| !is_placeholder_person(&e.entity))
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
        // Chat asks Arca owes live in the chat checklist and Quests, not among people's promises.
        let promises =
            self.promises_json(index.promises.iter().filter(|p| p.promisor_id != self.arca));
        Ok(json!({"ownerId": self.owner, "entries": entries,
                  "memoryCount": index.claim_count + promises.len() as i64,
                  "promises": promises,

                  "decisions": decisions}))
    }

    pub fn entity_json(&self, id: &str) -> std::result::Result<Value, BrainError> {
        let d = self.store.get_dossier(id)?;
        let history: Vec<_> = self
            .store
            .claims_for_subject(id, None)?
            .iter()
            .filter(|claim| claim.recorded_to.is_some() || claim.valid_to.is_some())
            .filter(|claim| {
                self.store
                    .claim_is_visible(&claim.id, i64::MAX)
                    .unwrap_or(false)
            })
            .map(|claim| self.claim_json(claim))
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
            .filter(|e| e.id != self.owner && !is_placeholder_person(e))
            .map(|e| json!({"id": e.id, "kind": e.kind.as_str(), "name": e.display_name}))
            .collect();
        Ok(
            json!({"entity": {"id": d.entity.id, "kind": d.entity.kind.as_str(), "name": d.entity.display_name},
                  "facts": d.facts.iter().map(|c| self.claim_json(c)).collect::<Vec<_>>(),
                  "history": history,
                  "owedBy": self.promises_json(&d.open_promises_as_promisor),
                  "owedTo": self.promises_json(&d.open_promises_as_beneficiary),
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
               "threadId": e.source_ref["threadId"], "meetingId": meeting_id, "noteId": e.source_ref["noteId"], "title": title,
               "durationMs": duration, "tldr": tldr})
    }

    /// Explicit Remember saves, newest first, in two groups: the person's own
    /// words (`writings`, no AI output) and the quotes they saved from an
    /// assistant reply (`highlights`). Writings keeps its meaning; highlights
    /// never duplicate an owner-authored save.
    pub fn writings_json(&self) -> std::result::Result<Value, BrainError> {
        let notes = self.store.claims_by_predicate(ClaimPredicate::Note)?;
        let group = |author: &str| -> std::result::Result<Vec<Value>, BrainError> {
            Ok(notes
                .iter()
                .filter(|c| {
                    c.value
                        .as_ref()
                        .is_some_and(|v| v["verifiedAuthor"] == author)
                })
                .map(|c| self.claim_json(c))
                .collect())
        };
        Ok(json!({"writings": group("user")?, "highlights": group("assistant")?}))
    }

    /// Forget one saved writing: revoke the claim's dedicated highlight
    /// evidence event, the versioned write the memory engine calls a source
    /// revocation. Reads re-evaluate immediately and stay re-evaluated, so
    /// Memory lists, search, and Biography stop returning the quote while the
    /// original chat and every other claim keep their evidence. Only a claim
    /// the person explicitly saved with Remember qualifies: provenance `user`,
    /// predicate `note`, one `highlight` evidence row, a `highlight:` event.
    /// Taste preferences, chat turns, and extracted claims never do.
    ///
    /// `expected_revision` is the `revision` the reader saw. A different one
    /// is never valid: it answers [`BrainError::VersionConflict`]. The exact
    /// same revision replays: an already-forgotten claim answers success, so
    /// the caller of a partially failed forget can finish its own follow-up
    /// (the Electron mirror cleanup) with one honest retry.
    pub fn forget_writing(
        &self,
        claim_id: &str,
        expected_revision: i64,
    ) -> std::result::Result<Value, BrainError> {
        let claim = self.store.get_claim(claim_id)?;
        if claim.provenance != Provenance::User || claim.predicate != ClaimPredicate::Note {
            return Err(BrainError::Invalid(
                "only a claim saved with Remember can be forgotten".into(),
            ));
        }
        let evidence = self.store.claim_evidence(claim_id)?;
        if evidence.len() != 1
            || evidence[0].event_id != claim.source_event_id
            || evidence[0].extractor_version != "highlight"
        {
            return Err(BrainError::Invalid(
                "only a claim a highlight gesture wrote can be forgotten".into(),
            ));
        }
        let event = self.store.get_event(&claim.source_event_id)?;
        if !event.segment_key.starts_with("highlight:") {
            return Err(BrainError::Invalid(
                "only a highlight evidence event can be revoked".into(),
            ));
        }
        if claim.recorded_to.is_some() || claim.recorded_from != expected_revision {
            return Err(BrainError::VersionConflict {
                expected_seq: expected_revision,
                current_seq: claim.recorded_from,
            });
        }
        // Already forgotten with this exact revision: the retry completes the
        // caller's outstanding follow-up instead of failing it.
        if self.store.event_is_revoked(&event.id)? {
            return Ok(json!({"forgotten": true, "revision": self.store.current_seq()?}));
        }
        // Saves made before each gesture family had its own event may share one
        // with a Taste on the same words; revoking it would take that claim too.
        let seq = self.store.current_seq()?;
        let citing = self.store.activity_links(&[event.id.as_str()])?.claims;
        for other in citing.get(&event.id).into_iter().flatten() {
            if other != claim_id && self.store.claim_is_visible(other, seq)? {
                return Err(BrainError::Invalid(
                    "another saved claim shares this quote's evidence".into(),
                ));
            }
        }
        self.store
            .revoke_event(&commit("forget", claim_id), &event.id)?;
        Ok(json!({"forgotten": true, "revision": self.store.current_seq()?}))
    }

    fn day_file(&self, day: &str, lang: &str) -> PathBuf {
        self.biography.join(format!(
            "{day}.{}.json",
            if lang == "ko" { "ko" } else { "en" }
        ))
    }

    /// Daily entries, newest first, for days before `before`: what happened
    /// (episodes), who you met, promises made and decisions taken that day,
    /// plus the generated summary when it is current for the day's events.
    pub fn days_json(
        &self,
        offset: i64,
        timezone: Option<&str>,
        lang: &str,
        before: Option<&str>,
        limit: i64,
    ) -> std::result::Result<Value, BrainError> {
        let index = self.store.memory_index()?;
        let mut ledger = self.store.list_promises(None)?;
        ledger.retain(|p| p.promisor_id != self.arca);
        let mut days = Vec::new();
        let page = self.store.activity_days(offset, timezone, before, limit)?;
        let event_ids = page
            .iter()
            .flat_map(|(_, events)| events.iter().map(|e| e.id.as_str()))
            .collect::<Vec<_>>();
        let links = self.store.activity_links(&event_ids)?;
        for (day, mut events) in page {
            events.retain(|e| !super::asks::bookkeeping(e));
            if events.is_empty() {
                continue;
            }
            let ids: std::collections::BTreeSet<&str> =
                events.iter().map(|e| e.id.as_str()).collect();
            let mut people = std::collections::BTreeMap::new();
            let mut person = |id: &str| {
                if id == self.owner || people.contains_key(id) {
                    return;
                }
                if let Some(e) = index.entries.iter().find(|e| {
                    e.entity.id == id
                        && e.entity.kind == EntityKind::Person
                        && !is_placeholder_person(&e.entity)
                }) {
                    people.insert(id.to_owned(), e.entity.display_name.clone());
                }
            };
            for e in &events {
                for linked in links.entities.get(&e.id).into_iter().flatten() {
                    person(linked);
                }
            }
            let promises: Vec<Value> = self.promises_json(
                ledger
                    .iter()
                    .filter(|p| ids.contains(p.source_event_id.as_str()))
                    .inspect(|p| {
                        person(&p.promisor_id);
                        person(&p.beneficiary_id);
                    }),
            );
            let decision_ids: std::collections::HashSet<&String> = ids
                .iter()
                .filter_map(|id| links.claims.get(*id))
                .flatten()
                .collect();
            let decisions: Vec<Value> = index
                .decisions
                .iter()
                .filter(|d| decision_ids.contains(&d.claim.id))
                .map(|d| {
                    let mut v = self.claim_json(&d.claim);
                    v["replacedBy"] = json!(d.replaced_by);
                    v
                })
                .collect();
            let episodes: Vec<_> = events.iter().map(|e| self.episode_json(e)).collect();
            let key = day_key(&events, &episodes);
            let summary = std::fs::read(self.day_file(&day, lang))
                .ok()
                .and_then(|b| serde_json::from_slice::<Value>(&b).ok())
                .filter(|v| v["key"] == key)
                .and_then(|v| v["text"].as_str().map(str::to_owned));
            days.push(json!({"day": day, "key": key, "summary": summary,
                "episodes": episodes,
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
        timezone: Option<&str>,
        lang: &str,
    ) -> std::result::Result<Option<(String, String)>, BrainError> {
        let next = next_day(day);
        let Some((_, mut events)) = self
            .store
            .activity_days(offset, timezone, next.as_deref(), 1)?
            .into_iter()
            .find(|(d, _)| d == day)
        else {
            return Ok(None);
        };
        events.retain(|e| !super::asks::bookkeeping(e));
        if events.is_empty() {
            return Ok(None);
        }
        let episodes: Vec<_> = events.iter().map(|e| self.episode_json(e)).collect();
        let key = day_key(&events, &episodes);
        let current = std::fs::read(self.day_file(day, lang))
            .ok()
            .and_then(|b| serde_json::from_slice::<Value>(&b).ok());
        if current.is_some_and(|v| v["key"] == key) {
            return Ok(None);
        }
        let mut material = String::new();
        for (e, ep) in events.iter().zip(&episodes).rev() {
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

    pub fn save_day(&self, day: &str, lang: &str, key: &str, text: &str) -> std::io::Result<()> {
        std::fs::create_dir_all(&self.biography)?;
        let tmp = self.day_file(day, lang).with_extension("tmp");
        std::fs::write(&tmp, json!({"key": key, "text": text}).to_string())?;
        std::fs::rename(tmp, self.day_file(day, lang))
    }

    pub fn search_json(&self, q: &str) -> std::result::Result<Value, BrainError> {
        const KINDS: [ClaimPredicate; 6] = [
            ClaimPredicate::Note,
            ClaimPredicate::Preference,
            ClaimPredicate::Role,
            ClaimPredicate::ContactPreference,
            ClaimPredicate::ContractTerm,
            ClaimPredicate::Affiliation,
        ];
        let indexed = self.store.search_only(q, &KINDS)?.claims;
        let substring = self.store.search_claims_only(q, &KINDS)?;
        let mut claims = indexed;
        let mut seen = claims
            .iter()
            .map(|claim| claim.id.clone())
            .collect::<std::collections::HashSet<_>>();
        claims.extend(
            substring
                .into_iter()
                .filter(|claim| seen.insert(claim.id.clone())),
        );
        let claims: Vec<Value> = claims.iter().map(|c| self.claim_json(c)).collect();
        Ok(json!({"claims": claims}))
    }

    pub fn memory_thread(&self) -> Option<String> {
        std::fs::read_to_string(&self.thread_file)
            .ok()
            .map(|s| s.trim().to_owned())
            .filter(|s| s.len() == 64)
    }
}

/// Include the meeting title and TLDR because notes may change after ingest.
fn day_key(events: &[arca_brain::Event], episodes: &[Value]) -> String {
    let materials: Vec<_> = events
        .iter()
        .zip(episodes)
        .map(|(e, ep)| (&e.id, &e.content_hash, &ep["title"], &ep["tldr"]))
        .collect();
    hash(&json!(materials).to_string())
}
/// The calendar day after `YYYY-MM-DD`, for an exclusive upper bound.
fn next_day(day: &str) -> Option<String> {
    let format = time::macros::format_description!("[year]-[month]-[day]");
    let date = time::Date::parse(day, format).ok()?.next_day()?;
    date.format(format).ok()
}

/// The engine rejects toolless turns over 128 KiB, and a rejected turn is never
/// retried, so a long pasted transcript would vanish from memory. Keep the start
/// and the end, where people usually state facts and conclusions.
const TURN_HEAD: usize = 70_000;
const TURN_TAIL: usize = 30_000;
fn clip_turn(body: &str) -> String {
    let count = body.chars().count();
    if count <= TURN_HEAD + TURN_TAIL {
        return body.to_owned();
    }
    let head: String = body.chars().take(TURN_HEAD).collect();
    let tail: String = body.chars().skip(count - TURN_TAIL).collect();
    format!(
        "{head}\n[… {} characters omitted …]\n{tail}",
        count - TURN_HEAD - TURN_TAIL
    )
}

#[cfg(test)]
mod clip_tests {
    #[test]
    fn long_turns_fit_the_toolless_limit_and_keep_both_ends() {
        let body = format!("START{}END", "가".repeat(200_000));
        let clipped = super::clip_turn(&body);
        assert!(clipped.starts_with("START") && clipped.ends_with("END"));
        assert!(clipped.chars().count() < 100_100);
        assert_eq!(super::clip_turn("short"), "short");
    }
}

/// Korean particles and copula endings that may follow a name with no space
/// ("파일럿에서", "파일럿이에요"). After a Hangul name the rest of the word must
/// be one of these, optionally followed by one of `THEN` ("파일럿에서도").
/// Anything else makes a longer word ("파일럿프로젝트", "파일럿가요"), which is
/// not the name.
// Particles that attach to a noun. Only ones that do not also end common
// longer words are kept: a one-syllable suffix such as 이, 가, 로, 과, 와, 도,
// 만 or 랑 is often part of another noun (고양이, 전문가, 전기로 "furnace",
// 전기과 "department", 기도, 기만), so a name followed by one of those is not
// counted. That misses some real mentions ("파일럿이", "파일럿도") but never
// invents one. 에 and 의 also end nouns (아틀리에, 전문의). The one-syllable
// case markers kept (은 는 을 를) and the
// multi-syllable particles are grammatical endings, not noun syllables.
const PARTICLES: &[&str] = &[
    "입니다",
    "에서",
    "에게",
    "한테",
    "께서",
    "으로",
    "하고",
    "까지",
    "부터",
    "처럼",
    "보다",
    "은",
    "는",
    "을",
    "를",
];
const THEN: &[&str] = &["도", "는", "은", "만", "의"];

/// Whether `c` continues a word. Only whitespace and punctuation end one;
/// anything else (a letter, a digit, a combining mark in any script such as
/// a decomposed "e\u{301}" or the Devanagari vowel sign in "रामा", conjoining
/// jamo, a joiner) belongs to the word, so an unknown character never lets a
/// name match inside a longer word.
fn word_char(c: char) -> bool {
    !(c.is_whitespace()
        || c.is_ascii_punctuation()
        || matches!(c,
            '\u{2010}'..='\u{2027}'
            | '\u{2030}'..='\u{205e}'
            | '\u{3001}'..='\u{3003}'
            | '\u{3008}'..='\u{3011}'
            | '\u{3014}'..='\u{301f}'
            | '\u{ff01}'..='\u{ff0f}'
            | '\u{ff1a}'..='\u{ff20}'
            | '\u{ff3b}'..='\u{ff40}'
            | '\u{ff5b}'..='\u{ff65}'
            | '\u{00a1}'..='\u{00bf}'
            | '\u{0964}'..='\u{0965}'
            | '\u{00d7}'
            | '\u{00f7}'))
}

/// Whether the word `rest` begins (up to the next non-Hangul character, which
/// must not be a letter or digit) is a particle, optionally followed by one
/// of `THEN`.
fn particles_only(rest: &str) -> bool {
    let hangul = |c: char| ('\u{ac00}'..='\u{d7a3}').contains(&c);
    let word = rest.split(|c: char| !hangul(c)).next().unwrap_or("");
    // The word must end after the particle ("파일럿에서2" is not the name).
    if rest[word.len()..].chars().next().is_some_and(word_char) {
        return false;
    }
    PARTICLES.iter().any(|p| {
        word.strip_prefix(p)
            .is_some_and(|r| r.is_empty() || THEN.contains(&r))
    })
}

/// Whether `name` is said in `text` as a word: not inside a longer word
/// ("Pilot" is not in "autopilot" or "pilots"). A Hangul name may be followed
/// by Korean particles, since they attach to the noun ("파일럿에서").
pub(super) fn says(text: &str, name: &str) -> bool {
    said(&text.to_lowercase(), &name.trim().to_lowercase())
}

/// `says` for text and name already lowercased and trimmed.
pub(super) fn said(text: &str, name: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    let hangul = |c: char| ('\u{ac00}'..='\u{d7a3}').contains(&c);
    let last = name.chars().last().unwrap_or(' ');
    // A name of one or two characters ("X", "봄", "전문") counts only as a
    // standalone token: Korean builds longer nouns by adding one syllable to a
    // two-syllable one (전문의, 전문가, 전기로, 고양이), so what follows it is
    // too often part of another word rather than a particle.
    let short = name.chars().count() < 3;
    text.match_indices(name).any(|(at, _)| {
        let before = text[..at].chars().next_back();
        let rest = &text[at + name.len()..];
        before.is_none_or(|c| !word_char(c))
            && rest.chars().next().is_none_or(|c| {
                !word_char(c) || (!short && hangul(last) && hangul(c) && particles_only(rest))
            })
    })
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
    let mut canonical = g.clone();
    canonical.target.author = None;
    hash(&serde_json::to_string(&canonical).unwrap_or_default())
}

/// The JSON object in a model reply, tolerating a code fence or prose around it.
pub(super) fn parse_extraction(reply: &str) -> Option<Extraction> {
    let start = reply.find('{')?;
    let end = reply.rfind('}')?;
    serde_json::from_str(reply.get(start..=end)?).ok()
}

// ---- routes ----

/// Attribute a selection only after locating that exact UTF-8 span in the current,
/// non-streaming revision. The old renderer submitted generated Execute briefs as user turns.
fn verified_author(g: &Gesture, m: &Value) -> Option<&'static str> {
    if m["id"] != g.target.message_id || m["threadId"] != g.target.thread_id {
        return None;
    }
    let body = m["text"].as_str()?;
    let revision = m["updatedAt"]
        .as_str()
        .or_else(|| m["createdAt"].as_str())?;
    let start = usize::try_from(g.target.start_byte).ok()?;
    let end = usize::try_from(g.target.end_byte).ok()?;
    if revision != g.target.source_revision
        || m["streaming"] == true
        || start >= end
        || body.get(start..end)? != g.target.quote
    {
        return None;
    }
    let role = match m["role"].as_str()? {
        "assistant" => "assistant",
        "user" if m["createdBy"] == "user" && matches!(m["creationSource"].as_str(), Some("web" | "mobile"))
            && m["context"]["guest"].is_null()
            && !g.target.message_id.starts_with("arca-execute-")
            && !["Do this:\n\n> ", "이 일을 해줘:\n\n> ", "Please do this. Ask before anything external or hard to undo.\n\n> ", "다음을 실행해 주세요. 외부로 보내거나 되돌리기 어려운 일은 하기 전에 먼저 물어봐 주세요.\n\n> "].iter().any(|prefix| body.starts_with(prefix)) => "user",
        "user" => "assistant",
        _ => return None,
    };
    Some(role)
}

const EXECUTE_PREFIX: &str =
    "Act on this selection. Ask before anything external or hard to undo.\n\n> ";

/// Only the copied quote inherits its verified author. Scaffolding and mixed spans do not.
fn selection_author(memory: &Memory, g: &Gesture, m: &Value) -> Result<Option<&'static str>> {
    let Some(role) = verified_author(g, m) else {
        return Ok(None);
    };
    let Some(receipt_id) = g.target.message_id.strip_prefix("arca-execute-") else {
        return Ok(Some(role));
    };
    if m["role"] != "user" || m["creationSource"] != "server" {
        return Ok(Some("assistant"));
    }
    let receipt = match memory.store.get_gesture_receipt(receipt_id) {
        Ok(r) => r,
        Err(BrainError::NotFound(_)) => return Ok(Some("assistant")),
        Err(e) => return Err(brain_err(e)),
    };
    let original = serde_json::from_str::<GestureTarget>(&receipt.target_ref).ok();
    let copied_user_span = original.is_some_and(|t| {
        let quote = t.quote.trim();
        receipt.action == "execute"
            && receipt.user_id == memory.owner
            && receipt.run_id.as_deref() == Some(g.target.thread_id.as_str())
            && t.author.as_deref() == Some("user")
            && m["text"].as_str().is_some_and(|s| {
                s.strip_prefix(EXECUTE_PREFIX)
                    .is_some_and(|tail| tail.starts_with(quote))
            })
            && g.target.start_byte >= EXECUTE_PREFIX.len() as i64
            && g.target.end_byte <= (EXECUTE_PREFIX.len() + quote.len()) as i64
    });
    Ok(Some(if copied_user_span {
        "user"
    } else {
        "assistant"
    }))
}

/// Read one authoritative message from this profile's pinned V2 projection.
fn source_message(state: &std::path::Path, target: &GestureTarget) -> Result<Option<Value>> {
    use rusqlite::{Connection, OpenFlags, OptionalExtension};
    let path = state.join("engine/userdata/statev2.sqlite");
    if !path.try_exists()? {
        return Ok(None);
    }
    let failed = |_| Failure("could not verify the source message");
    let db = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(failed)?;
    let row: Option<String> = db
        .query_row(
            "SELECT m.payload_json FROM orchestration_v2_projection_messages m
         JOIN orchestration_v2_projection_threads t ON t.thread_id=m.thread_id
         WHERE m.thread_id=?1 AND m.message_id=?2 AND t.deleted_at IS NULL",
            (&target.thread_id, &target.message_id),
            |r| r.get(0),
        )
        .optional()
        .map_err(failed)?;
    row.map(|raw| serde_json::from_str(&raw).map_err(|_| Failure("invalid source message")))
        .transpose()
}

/// The message a passage was marked in, with the text every client shows. A message Arca started is
/// not in the engine.
fn shown_message(s: &Service, target: &GestureTarget) -> Result<Option<Value>> {
    let (thread, id) = (&target.thread_id, &target.message_id);
    if let Some(own) = agent_loop::own_message(s, thread, id) {
        return Ok(Some(own));
    }
    let mut message = source_message(&s.state, target)?;
    if let Some(m) = &mut message
        && let Some(text) = m["text"].as_str()
    {
        let main = agent_loop::is_main(&s.state, thread);
        let role = m["role"].as_str().unwrap_or_default();
        m["text"] = json!(shown_in(main, role, text));
    }
    Ok(message)
}

pub(super) async fn gestures(State(s): State<App>, Json(mut g): Json<Gesture>) -> Response {
    let (service, target) = (s.clone(), g.target.clone());
    let message = tokio::task::spawn_blocking(move || shown_message(&service, &target)).await;
    let message = match message {
        Ok(Ok(row)) => row.unwrap_or(Value::Null),
        Ok(Err(f)) => return f.into_response(),
        Err(_) => return Failure("could not verify the source message").into_response(),
    };
    // Conflict detection hashes the wire fields independently of the client author hint.
    let request = request_hash(&g);
    if let Ok(prior) = s
        .memory
        .store
        .get_gesture_receipt(&gesture_id(&s.memory.owner, &g.command_id))
        && prior.request_hash != request
    {
        return (
            StatusCode::CONFLICT,
            Json(json!({"code":"idempotencyConflict"})),
        )
            .into_response();
    }
    let author = match selection_author(&s.memory, &g, &message) {
        Ok(a) => a,
        Err(e) => return e.into_response(),
    };
    let Some(author) = author else {
        return (StatusCode::BAD_REQUEST, Json(json!({"code":"badRequest","message":"selection does not match the source message"}))).into_response();
    };
    g.target.author = Some(author.into());
    let memory = s.memory.clone();
    let probe = g.clone();
    let outcome = match tokio::task::spawn_blocking(move || memory.gesture(&probe)).await {
        Ok(Ok(o)) => o,
        Ok(Err(e)) => return brain_err(e).into_response(),
        Err(_) => return Failure("memory store failed").into_response(),
    };
    let outcome = match outcome {
        GestureOutcome::NeedsRun => {
            match execute(&s, &g, message["text"].as_str().unwrap_or("")).await {
                Ok(v) => v,
                Err(f) => return f.into_response(),
            }
        }
        other => other,
    };
    match outcome {
        GestureOutcome::Done(v) => Json(v).into_response(),
        GestureOutcome::Conflict => (StatusCode::CONFLICT, Json(json!({"code":"idempotencyConflict","message":"this command id was used for a different gesture"}))).into_response(),
        GestureOutcome::Invalid(m) => (StatusCode::BAD_REQUEST, Json(json!({"code":"badRequest","message":m}))).into_response(),
        GestureOutcome::NeedsRun => Failure("execute did not start").into_response(),
    }
}

fn execute_workspace(thread: &Value) -> Result<(&str, Value)> {
    let project = thread["projectId"]
        .as_str()
        .ok_or(Failure("missing source project"))?;
    let strategy = match thread["worktreePath"].as_str() {
        Some(path) => json!({"type":"existing_worktree", "worktreePath":path}),
        None => json!({"type":"root"}),
    };
    Ok((project, strategy))
}

async fn execute(s: &App, g: &Gesture, context: &str) -> Result<GestureOutcome> {
    let turn = s.admit_turn()?;
    let _one = s.memory.executing.lock().await;
    if let Some(outcome) = s.memory.replay(g, &request_hash(g)).map_err(brain_err)?
        && !matches!(outcome, GestureOutcome::NeedsRun)
    {
        return Ok(outcome);
    }
    let source = s.detail(&g.target.thread_id).await?;
    let (project, strategy) = execute_workspace(&source["thread"])?;
    let rpc = s.rpc().await?;
    let (model, mode) = choose(&rpc, &approval(None)).await?;
    let quote = g.target.quote.trim();
    let id = hash(&gesture_id(&s.memory.owner, &g.command_id));
    // Reserve the body in SQLite. The engine atomically launches the thread and
    // first message under the same durable command id, including on crash/retry.
    let reservation = s.memory.reserve_execute(g, &id).map_err(brain_err)?;
    if matches!(reservation, GestureOutcome::Conflict) {
        return Ok(reservation);
    }
    let brief = format!(
        "{EXECUTE_PREFIX}{quote}\n\nSource message ({}):\n{context}",
        g.target.author.as_deref().unwrap_or("unknown")
    );
    let mid = format!(
        "arca-execute-{}",
        gesture_id(&s.memory.owner, &g.command_id)
    );
    rpc.unary("orchestration.launchThread", &json!({
        "commandId":format!("execute-{id}"), "threadId":id, "projectId":project,
        "title":quote.chars().take(60).collect::<String>(), "runtimeMode":mode,
        "modelSelection":model, "interactionMode":"default", "workspaceStrategy":strategy,
        "creationSource":"server", "initialMessage":{"messageId":mid, "text":brief, "attachments":[]}
    })).await?;
    s.memory
        .store
        .finish_execute(&gesture_id(&s.memory.owner, &g.command_id))
        .map_err(brain_err)?;
    let app = s.clone();
    tokio::spawn(async move {
        let _turn = turn;
        // Replay this new thread from its first event so a fast reply or approval
        // that arrived before the launch acknowledgement is still handled.
        if let Ok(mut stream) = rpc
            .subscribe_thread(arca_t3::ThreadId::new(&id), Some(0), true)
            .await
            && let Ok(last) =
                turns::follow(&rpc, &mut stream, &id, &mid, None, true, true, false).await
        {
            after_turn(
                app,
                id,
                mid,
                brief,
                last["markdown"].as_str().unwrap_or("").into(),
            );
        }
    });
    let _rows = super::list(State(s.clone())).await;
    Ok(reservation)
}

/// Gesture runs and memory extraction never act without asking.
fn approval(title: Option<String>) -> Selection {
    Selection {
        title,
        subscription_only: true,
        access: Some("approval-required".into()),
        ..Default::default()
    }
}

/// Record a finished turn and queue its extraction. Never fails the chat.
pub(super) fn after_turn(s: App, thread: String, message: String, user: String, assistant: String) {
    if s.memory.memory_thread().as_deref() == Some(thread.as_str()) {
        return;
    }
    let activity = s.idle.track();
    tokio::spawn(async move {
        let _activity = activity;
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

async fn extract(s: &App, event: &str, body: &str) -> Result<()> {
    let _one = s.memory.extracting.lock().await;
    let memory = s.memory.clone();
    let text = body.to_owned();
    let prompt = tokio::task::spawn_blocking(move || memory.prompt(&text))
        .await
        .map_err(|_| Failure("memory store failed"))?
        .map_err(brain_err)?;
    let reply = turns::toolless(s, &prompt).await?;
    let Some(x) = parse_extraction(&reply) else {
        return Err(Failure("extraction reply was not JSON"));
    };
    let memory = s.memory.clone();
    let (event, body) = (event.to_owned(), body.to_owned());
    let owners = super::people_identity::owner_names(s);
    tokio::task::spawn_blocking(move || memory.apply_with_owners(&event, &body, x, &owners))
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
    timezone: Option<String>,
    #[serde(default)]
    lang: String,
}
pub(super) async fn days(
    State(s): State<App>,
    axum::extract::Query(q): axum::extract::Query<DaysQuery>,
) -> Response {
    let m = s.memory.clone();
    read(move || {
        m.days_json(
            q.offset,
            q.timezone.as_deref(),
            &q.lang,
            q.before.as_deref(),
            7,
        )
    })
    .await
}
pub(super) async fn writings(State(s): State<App>) -> Response {
    let m = s.memory.clone();
    read(move || m.writings_json()).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct ForgetWriting {
    claim_id: String,
    expected_revision: i64,
}
/// Forget one saved writing. The renderer re-reads the writings list after a
/// success; a conflict (already forgotten elsewhere, or a stale revision)
/// and every other failure keep the row and surface here as a failed write.
pub(super) async fn forget_writing(
    State(s): State<App>,
    Json(body): Json<ForgetWriting>,
) -> Response {
    let claim = body.claim_id.trim().to_owned();
    if claim.is_empty() || claim.len() > 256 {
        return Failure("invalid claim id").into_response();
    }
    let m = s.memory.clone();
    match tokio::task::spawn_blocking(move || m.forget_writing(&claim, body.expected_revision))
        .await
    {
        Ok(Ok(v)) => Json(v).into_response(),
        Ok(Err(e @ BrainError::VersionConflict { .. })) => (
            StatusCode::CONFLICT,
            Json(json!({"code":"versionConflict","message": e.to_string()})),
        )
            .into_response(),
        Ok(Err(BrainError::NotFound(_))) => (
            StatusCode::NOT_FOUND,
            Json(json!({"code":"notFound","message":"no such saved quote"})),
        )
            .into_response(),
        Ok(Err(e)) => brain_err(e).into_response(),
        Err(_) => Failure("memory store failed").into_response(),
    }
}

#[derive(Deserialize)]
pub(super) struct SummaryRequest {
    timezone: Option<String>,
    #[serde(default)]
    offset: i64,
    #[serde(default)]
    lang: String,
}
pub(super) fn active_chat(path: &std::path::Path, hidden: Option<&str>) -> Result<bool> {
    if !path.try_exists()? {
        return Ok(false);
    }
    let failed = |_| Failure("could not check active chat runs");
    let db =
        rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
            .map_err(failed)?;
    db.query_row(
        "SELECT EXISTS(SELECT 1 FROM orchestration_v2_projection_runs r
        JOIN orchestration_v2_projection_threads t ON t.thread_id=r.thread_id
        WHERE t.deleted_at IS NULL AND r.thread_id IS NOT ?1
        AND r.status IN ('preparing','queued','starting','running','waiting'))",
        [hidden],
        |r| r.get(0),
    )
    .map_err(failed)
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
    let path = s.state.join("engine/userdata/statev2.sqlite");
    let hidden = s.memory.memory_thread();
    let busy = tokio::task::spawn_blocking(move || active_chat(&path, hidden.as_deref())).await;
    match busy {
        Ok(Ok(true)) => {
            return Json(json!({"day": day,"generated": false,"deferred":true})).into_response();
        }
        Ok(Ok(false)) => {}
        _ => return Failure("could not check active chat runs").into_response(),
    }
    let lang = r.lang.clone();
    let m = s.memory.clone();
    let d = day.clone();
    let prompt = match tokio::task::spawn_blocking(move || {
        m.day_prompt(&d, r.offset, r.timezone.as_deref(), &r.lang)
    })
    .await
    {
        Ok(Ok(p)) => p,
        Ok(Err(e)) => return brain_err(e).into_response(),
        Err(_) => return Failure("memory store failed").into_response(),
    };
    let Some((key, prompt)) = prompt else {
        return Json(json!({"day": day, "generated": false})).into_response();
    };
    let result: Result<String> = async {
        let text = turns::toolless(&s, &prompt).await?;
        s.memory.save_day(&day, &lang, &key, &text)?;
        Ok(text)
    }
    .await;
    match result {
        Ok(text) => Json(json!({"day": day, "generated": true, "summary": text})).into_response(),
        Err(f) => f.into_response(),
    }
}

pub(super) async fn sequence(State(s): State<App>) -> Response {
    let m = s.memory.clone();
    read(move || Ok(json!(m.store.current_seq()?))).await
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
    fn memory_at(path: &std::path::Path) -> Memory {
        Memory::open(path, PathBuf::from("/nonexistent")).unwrap()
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
    fn extraction_keeps_organization_promises_in_the_ledger() {
        let m = memory();
        let user = "I'll send Replit the receipt. Replit owes me a refund.";
        let (event, body) = m.ingest_turn("t1", "m1", user, "Noted.", 1_000).unwrap();
        let x = parse_extraction(
            r#"{"promises":[
                {"from":"me","to":"Replit","toKind":"org","action":"Send the receipt"},
                {"from":"Replit","fromKind":"org","to":"me","action":"Send the refund"}
            ]}"#,
        )
        .unwrap();
        m.apply(&event, &body, x).unwrap();

        let index = m.index_json().unwrap();
        let entries = index["entries"].as_array().unwrap();
        assert_eq!(entries.len(), 1);
        let replit = &entries[0];
        assert_eq!(replit["name"], "Replit");
        assert_eq!(replit["kind"], "org");
        let promises = index["promises"].as_array().unwrap();
        assert_eq!(promises.len(), 2);
        assert!(promises.iter().any(|p| p["action"] == "Send the receipt"
            && p["promisorId"] == index["ownerId"]
            && p["beneficiaryId"] == replit["id"]));
        assert!(promises.iter().any(|p| p["action"] == "Send the refund"
            && p["promisorId"] == replit["id"]
            && p["beneficiaryId"] == index["ownerId"]));
    }

    #[test]
    fn extraction_skips_placeholder_people_and_their_promises() {
        let m = memory();
        let (event, body) = m
            .ingest_turn("t1", "m1", "A transcript", "Noted.", 1_000)
            .unwrap();
        let x = parse_extraction(
            r#"{"people":[{"name":"화자 1"},{"name":"개발 담당"},{"name":"FRIEND"}],
                "projects":[{"name":"Pilot","people":["Speaker 2","상대방(이름 미상)"]}],
                "promises":[
                    {"from":"me","to":"개발 담당","action":"Send a brief"},
                    {"from":"화자 1","to":"me","action":"Send a quote"},
                    {"from":"Named Person","to":"","action":"No counterparty"}
                ]}"#,
        )
        .unwrap();
        m.apply(&event, &body, x).unwrap();

        let index = m.store.memory_index().unwrap();
        assert!(
            index
                .entries
                .iter()
                .all(|e| e.entity.kind != EntityKind::Person || e.entity.id == m.owner)
        );
        assert!(index.promises.is_empty());

        let legacy = m
            .store
            .create_entity(
                &commit("test", "legacy placeholder"),
                EntityKind::Person,
                "화자(이름 미상)",
            )
            .unwrap()
            .value;
        let index = m.index_json().unwrap();
        assert_eq!(index["entries"].as_array().unwrap().len(), 1);
        assert_eq!(index["entries"][0]["name"], "Pilot");
        assert_eq!(
            m.store.get_entity(&legacy.id).unwrap().display_name,
            "화자(이름 미상)"
        );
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
        let korean = highlight("remember", "cmd-ko", "민성은 저녁 회의를 선호한다");
        done(m.gesture(&korean).unwrap());
        assert_eq!(
            m.search_json("저녁 회의에서").unwrap()["claims"][0]["value"],
            "민성은 저녁 회의를 선호한다"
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
        let receipt = done(m.reserve_execute(&exec, "thread-9").unwrap());
        assert_eq!(receipt["runId"], "thread-9");
        assert!(matches!(
            m.gesture(&exec).unwrap(),
            GestureOutcome::NeedsRun
        ));
        m.store
            .finish_execute(&gesture_id(&m.owner, "cmd-x"))
            .unwrap();
        assert_eq!(done(m.gesture(&exec).unwrap())["status"], "deduplicated");
        assert!(matches!(
            m.gesture(&highlight("shout", "cmd-y", "x")).unwrap(),
            GestureOutcome::Invalid(_)
        ));
    }

    #[test]
    fn execute_preserves_existing_workspace_and_verified_quote_authorship() {
        let m = memory();
        let (project, strategy) =
            execute_workspace(&json!({"projectId":"p","worktreePath":"/work/feature"}))
                .map(|(p, s)| (p.to_owned(), s))
                .unwrap();
        assert_eq!(project, "p");
        assert_eq!(
            strategy,
            json!({"type":"existing_worktree","worktreePath":"/work/feature"})
        );
        let mut source = highlight("execute", "cmd", "한글");
        source.target.author = Some("user".into());
        let receipt = done(m.reserve_execute(&source, "run").unwrap());
        let mut g = highlight("remember", "save", "한글");
        g.target.thread_id = "run".into();
        g.target.message_id = format!("arca-execute-{}", receipt["gestureId"].as_str().unwrap());
        g.target.start_byte = EXECUTE_PREFIX.len() as i64;
        g.target.end_byte += g.target.start_byte;
        let msg = json!({"id":g.target.message_id,"threadId":"run","text":format!("{EXECUTE_PREFIX}한글"),"role":"user","createdBy":"user","creationSource":"server","updatedAt":"r1"});
        assert_eq!(selection_author(&m, &g, &msg).unwrap(), Some("user"));
        g.target.start_byte += 1;
        assert_eq!(selection_author(&m, &g, &msg).unwrap(), None);
        g.target.start_byte = 0;
        g.target.quote = msg["text"].as_str().unwrap().into();
        assert_eq!(selection_author(&m, &g, &msg).unwrap(), Some("assistant"));
    }

    #[test]
    fn forget_removes_one_saved_quote_and_keeps_the_chat_and_the_other() {
        let m = memory();
        let (turn, body) = m
            .ingest_turn("t1", "m0", "I met Hana Kim", "ok", 1_000)
            .unwrap();
        m.apply(
            &turn,
            &body,
            parse_extraction(r#"{"people":[{"name":"Hana Kim"}]}"#).unwrap(),
        )
        .unwrap();
        let mut first = highlight("remember", "cmd-1", "Hana Kim prefers evening calls");
        first.target.message_id = "m1".into();
        first.target.author = Some("user".into());
        let saved = done(m.gesture(&first).unwrap());
        let claim = saved["memoryRef"].as_str().unwrap().to_owned();
        let mut second = highlight("remember", "cmd-2", "Hana Kim sends morning updates");
        second.target.message_id = "m2".into();
        second.target.author = Some("user".into());
        let other = done(m.gesture(&second).unwrap())["memoryRef"]
            .as_str()
            .unwrap()
            .to_owned();
        let revision = m.writings_json().unwrap()["writings"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["id"] == claim)
            .unwrap()["revision"]
            .as_i64()
            .unwrap();
        // A stale revision refuses the write and the row stays.
        let stale = m.forget_writing(&claim, revision - 1).unwrap_err();
        assert!(matches!(stale, BrainError::VersionConflict { .. }));
        assert_eq!(
            m.writings_json().unwrap()["writings"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        m.forget_writing(&claim, revision).unwrap();
        let writings = m.writings_json().unwrap();
        let rows = writings["writings"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], other);
        // Memory search and the person page drop the forgotten quote only.
        assert!(
            m.search_json("evening").unwrap()["claims"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            m.search_json("morning updates").unwrap()["claims"][0]["value"],
            "Hana Kim sends morning updates"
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
        assert!(
            !page["facts"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["id"] == claim)
        );
        assert!(
            page["facts"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["id"] == other)
        );
        // The source chat keeps its own events: the turn event survives, unrevoked.
        assert!(!m.store.event_is_revoked(&turn).unwrap());
        // The exact same revision replays so a partially failed forget can finish its
        // follow-up; a different revision is never valid.
        let replay = m.forget_writing(&claim, revision).unwrap();
        assert_eq!(replay["forgotten"], true);
        assert!(replay["revision"].is_i64());
        assert!(matches!(
            m.forget_writing(&claim, revision - 1).unwrap_err(),
            BrainError::VersionConflict { .. }
        ));
        assert!(matches!(
            m.forget_writing("claim-missing", revision).unwrap_err(),
            BrainError::NotFound(_)
        ));
    }

    #[test]
    fn forget_takes_only_remember_claims_and_refuses_the_rest() {
        let m = memory();
        let user = "We decided to launch on Monday. I'll send the estimate.";
        let (event, body) = m.ingest_turn("t1", "m1", user, "Noted.", 1_000).unwrap();
        m.apply(
            &event,
            &body,
            parse_extraction(
                r#"{"decisions":[{"key":"launch-day","text":"We decided to launch on Monday.","decidedBy":"me","quote":"We decided to launch on Monday."}]}"#,
            )
            .unwrap(),
        )
        .unwrap();
        let decision = m.index_json().unwrap()["decisions"][0]["id"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(matches!(
            m.forget_writing(&decision, m.store.current_seq().unwrap())
                .unwrap_err(),
            BrainError::Invalid(_)
        ));
        assert!(!m.store.event_is_revoked(&event).unwrap());
        // A Taste preference is never forgettable: only explicit Remember is.
        let taste = done(
            m.gesture(&highlight("taste", "cmd-t", "short answers"))
                .unwrap(),
        );
        let taste_claim = taste["memoryRef"].as_str().unwrap().to_owned();
        let revision = m.store.get_claim(&taste_claim).unwrap().recorded_from;
        assert!(matches!(
            m.forget_writing(&taste_claim, revision).unwrap_err(),
            BrainError::Invalid(_)
        ));
        let preference = m.entity_json(&m.owner).unwrap()["facts"]
            .as_array()
            .unwrap()
            .iter()
            .find(|f| f["predicate"] == "preference")
            .unwrap()["id"]
            .as_str()
            .unwrap()
            .to_owned();
        assert!(matches!(
            m.forget_writing(&preference, revision).unwrap_err(),
            BrainError::Invalid(_)
        ));
    }

    #[test]
    fn remember_after_forget_saves_the_same_words_again() {
        let m = memory();
        let mut first = highlight("remember", "cmd-1", "Hana Kim prefers evening calls");
        first.target.author = Some("user".into());
        let claim = done(m.gesture(&first).unwrap())["memoryRef"]
            .as_str()
            .unwrap()
            .to_owned();
        let revision = m.store.get_claim(&claim).unwrap().recorded_from;
        m.forget_writing(&claim, revision).unwrap();
        let mut again = highlight("remember", "cmd-2", "Hana Kim prefers evening calls");
        again.target.author = Some("user".into());
        let receipt = done(m.gesture(&again).unwrap());
        assert_eq!(receipt["status"], "accepted");
        let fresh = receipt["memoryRef"].as_str().unwrap().to_owned();
        assert_ne!(fresh, claim, "the forgotten claim stays forgotten");
        let writings = m.writings_json().unwrap();
        let rows = writings["writings"].as_array().unwrap();
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0]["id"], fresh);
        // One more Remember on the same words keeps the one saved claim.
        let mut third = highlight("remember", "cmd-3", "Hana Kim prefers evening calls");
        third.target.author = Some("user".into());
        assert_eq!(
            done(m.gesture(&third).unwrap())["memoryRef"],
            fresh.as_str()
        );
        // The replayed first command still answers its own, forgotten save.
        assert_eq!(done(m.gesture(&first).unwrap())["status"], "deduplicated");
    }

    #[test]
    fn forgetting_a_remember_keeps_a_taste_on_the_same_words() {
        let m = memory();
        let mut keep = highlight("remember", "cmd-r", "short answers please");
        keep.target.author = Some("user".into());
        let note = done(m.gesture(&keep).unwrap())["memoryRef"]
            .as_str()
            .unwrap()
            .to_owned();
        let mut taste = highlight("taste", "cmd-t", "short answers please");
        taste.target.author = Some("user".into());
        let pref = done(m.gesture(&taste).unwrap())["memoryRef"]
            .as_str()
            .unwrap()
            .to_owned();
        let visible = |id: &str| {
            m.entity_json(&m.owner).unwrap()["facts"]
                .as_array()
                .unwrap()
                .iter()
                .any(|f| f["id"] == id)
        };
        let revision = m.store.get_claim(&note).unwrap().recorded_from;
        m.forget_writing(&note, revision).unwrap();
        assert!(!visible(&note));
        assert!(visible(&pref));
    }

    #[test]
    fn forget_refuses_an_evidence_event_another_claim_still_cites() {
        let m = memory();
        let mut keep = highlight("remember", "cmd-r", "short answers please");
        keep.target.author = Some("user".into());
        let note = done(m.gesture(&keep).unwrap())["memoryRef"]
            .as_str()
            .unwrap()
            .to_owned();
        let event = m.store.get_claim(&note).unwrap().source_event_id;
        // An older save wrote a Taste preference on the same evidence event.
        let pref = m
            .store
            .add_claim(
                &commit("claim", "legacy-taste"),
                &m.owner,
                NewClaim {
                    slot_key: "legacy-taste".into(),
                    predicate: ClaimPredicate::Preference,
                    object_entity_id: None,
                    value: Some(text_value("short answers please")),
                    valid_from: None,
                    confidence: 1.0,
                    provenance: Provenance::User,
                    source_event_id: event.clone(),
                    evidence: vec![ClaimEvidenceInput {
                        event_id: event.clone(),
                        span: SourceSpan::Record,
                        polarity: EvidencePolarity::Supports,
                        extractor_version: "highlight".into(),
                    }],
                },
            )
            .unwrap()
            .value
            .id;
        let revision = m.store.get_claim(&note).unwrap().recorded_from;
        assert!(matches!(
            m.forget_writing(&note, revision).unwrap_err(),
            BrainError::Invalid(_)
        ));
        assert!(!m.store.event_is_revoked(&event).unwrap());
        let seq = m.store.current_seq().unwrap();
        assert!(m.store.claim_is_visible(&pref, seq).unwrap());
    }

    #[test]
    fn forget_is_scoped_to_one_owner() {
        let dir = std::env::temp_dir().join(format!("arca-forget-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let a = memory_at(&dir.join("a.sqlite"));
        let b = memory_at(&dir.join("b.sqlite"));
        let receipt = done(
            a.gesture(&highlight(
                "remember",
                "cmd-1",
                "Hana Kim prefers evening calls",
            ))
            .unwrap(),
        );
        let claim = receipt["memoryRef"].as_str().unwrap().to_owned();
        let revision = a.store.get_claim(&claim).unwrap().recorded_from;
        a.forget_writing(&claim, revision).unwrap();
        // The second owner never saw the claim and cannot forget it.
        assert!(
            b.writings_json().unwrap()["writings"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert!(matches!(
            b.forget_writing(&claim, revision).unwrap_err(),
            BrainError::NotFound(_)
        ));
        std::fs::remove_dir_all(&dir).ok();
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
    fn an_assistant_quote_is_saved_findable_and_forgettable() {
        let m = memory();
        let mut mine = highlight("remember", "w-1", "My own plan for the launch");
        mine.target.author = Some("user".into());
        done(m.gesture(&mine).unwrap());
        let mut theirs = highlight("remember", "w-2", "Arca suggested this wording");
        theirs.target.author = Some("assistant".into());
        let saved = done(m.gesture(&theirs).unwrap());
        let claim = saved["memoryRef"].as_str().unwrap().to_owned();
        // Findable: the saved highlight group holds it, Writings does not, and search finds it.
        let writings = m.writings_json().unwrap();
        let rows = writings["writings"].as_array().unwrap();
        assert_eq!(rows.len(), 1, "owner-authored saves stay in Writings only");
        assert_eq!(rows[0]["value"], "My own plan for the launch");
        let highlights = writings["highlights"].as_array().unwrap();
        assert_eq!(highlights.len(), 1);
        assert_eq!(highlights[0]["id"], claim);
        assert_eq!(highlights[0]["value"], "Arca suggested this wording");
        assert_eq!(
            m.search_json("suggested").unwrap()["claims"][0]["value"],
            "Arca suggested this wording"
        );
        // Forgettable: the same bounded forget applies, and Writings keeps its row.
        let revision = m.store.get_claim(&claim).unwrap().recorded_from;
        m.forget_writing(&claim, revision).unwrap();
        let writings = m.writings_json().unwrap();
        assert_eq!(writings["highlights"].as_array().unwrap().len(), 0);
        assert_eq!(writings["writings"].as_array().unwrap().len(), 1);
        assert!(
            m.search_json("suggested").unwrap()["claims"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn biography_uses_historical_day_bounds_including_dst() {
        let m = memory();
        for (mid, at) in [
            ("winter", "2026-01-02T04:30:00Z"),
            ("summer", "2026-07-02T04:30:00Z"),
        ] {
            let stamp =
                time::OffsetDateTime::parse(at, &time::format_description::well_known::Rfc3339)
                    .unwrap();
            m.ingest_turn("t", mid, mid, "ok", stamp.unix_timestamp() * 1000)
                .unwrap();
        }
        let page = m
            .store
            .activity_days(0, Some("America/New_York"), None, 7)
            .unwrap();
        assert_eq!(
            page.iter().map(|d| d.0.as_str()).collect::<Vec<_>>(),
            ["2026-07-02", "2026-01-01"]
        );
        let older = m
            .store
            .activity_days(0, Some("America/New_York"), Some("2026-07-02"), 7)
            .unwrap();
        assert_eq!(older.len(), 1);
        assert_eq!(older[0].0, "2026-01-01");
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
        let days = m.days_json(540, Some("Asia/Seoul"), "en", None, 7).unwrap();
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
        let (key, prompt) = m
            .day_prompt("2026-11-30", 540, Some("Asia/Seoul"), "en")
            .unwrap()
            .unwrap();
        assert!(prompt.contains("Met Hana Kim"));
        assert!(
            !prompt.contains("Quiet morning"),
            "only that day's material"
        );
        m.save_day(
            "2026-11-30",
            "en",
            &key,
            "I met Hana and promised the estimate.",
        )
        .unwrap();
        assert!(
            m.day_prompt("2026-11-30", 540, Some("Asia/Seoul"), "en")
                .unwrap()
                .is_none(),
            "a current entry is not regenerated"
        );
        assert!(
            m.day_prompt("2026-11-30", 540, Some("Asia/Seoul"), "ko")
                .unwrap()
                .is_some()
        );
        let again = m
            .days_json(540, Some("Asia/Seoul"), "en", Some("2026-12-01"), 7)
            .unwrap();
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
