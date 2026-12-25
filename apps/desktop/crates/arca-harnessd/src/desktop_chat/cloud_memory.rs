//! The opted-in Mac owns the ledger. Only accepted projections survive in the
//! checkpoint. A lost reply is reconciled before computing another difference.
use super::agent_loop::{promises::Signals, recordings};
use super::brain::{self, Memory};
use super::briefing::{BriefingApp, records, schedule};
use super::todos::{Refusal, StateAction};
use super::{App, Error};
use arca_brain::{
    AliasKind, BrainError, ClaimPredicate, EntityKind, Event, EventChannel, EvidencePolarity,
    SourceSpan,
};
use axum::{
    Json, Router,
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::get,
};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet, HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::sync::Mutex;

const BASE: &str = "https://arca-the-zone-bio.vercel.app/api/memory";
/// The owner in every uploaded record.
const ME: &str = "me";
const MIB: usize = 1024 * 1024;
type Records = BTreeMap<String, Value>;
type Result<T> = std::result::Result<T, Issue>;

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Issue {
    Offline,
    SignedOut,
    OtherMac,
    Full,
    Off,
}

impl From<BrainError> for Issue {
    fn from(_: BrainError) -> Self {
        Self::Offline
    }
}
impl From<std::io::Error> for Issue {
    fn from(_: std::io::Error) -> Self {
        Self::Offline
    }
}
impl IntoResponse for Issue {
    fn into_response(self) -> Response {
        let code = match self {
            Self::SignedOut => StatusCode::UNAUTHORIZED,
            Self::Offline => StatusCode::SERVICE_UNAVAILABLE,
            Self::Full => StatusCode::PAYLOAD_TOO_LARGE,
            _ => StatusCode::CONFLICT,
        };
        (code, Json(json!({"reason":self}))).into_response()
    }
}

fn meeting(event: &Event) -> Option<String> {
    event.source_ref["meetingId"]
        .as_str()
        .or_else(|| {
            matches!(
                event.channel,
                EventChannel::Recording | EventChannel::Meeting
            )
            .then_some(event.source_object.as_str())
        })
        .map(str::to_lowercase)
}

fn instant(value: &Value) -> Option<i64> {
    value
        .as_i64()
        .or_else(|| schedule::parse_iso(value.as_str()?))
        .filter(|v| (-62135596800000..=253402300799999).contains(v))
}

fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id.bytes().enumerate().all(|(i, b)| {
            b.is_ascii_alphanumeric() || b"-_".contains(&b) || i > 0 && b".:".contains(&b)
        })
}

/// A field as the server takes it. Mail addresses, links and file paths become "…", so a promise that
/// names one still reaches the phone. The server's limits count UTF-16 units.
fn text(raw: &str, limit: usize) -> Option<String> {
    static PRIVATE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(concat!(
            r"[A-Za-z0-9._%+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)+",
            r"|[A-Za-z][A-Za-z0-9+.-]*://\S+",
            r"|[A-Za-z]:\\\S+",
        ))
        .unwrap()
    });
    static PATH: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r#"(^|[\s("'`\[])(?:~|\.\.?)?/[^\s/]+/\S+"#).unwrap()
    });
    let clean = PRIVATE.replace_all(raw.trim(), "…");
    let clean = PATH.replace_all(&clean, "${1}…").replace('\0', "");
    if clean.chars().all(|c| c == '…' || c.is_whitespace()) {
        return None;
    }
    let mut units = 0;
    Some(
        clean
            .chars()
            .take_while(|ch| {
                units += ch.len_utf16();
                units <= limit
            })
            .collect(),
    )
}

fn quote(
    m: &Memory,
    p: &arca_brain::Promise,
    transcripts: &mut HashMap<String, Option<Value>>,
) -> Option<String> {
    let line = match p.source_span {
        SourceSpan::Audio { start_ms, end_ms } => {
            m.meeting_words(&p.source_event_id, start_ms, end_ms, transcripts)?
        }
        SourceSpan::Text {
            start_byte,
            end_byte,
        } => {
            let body = m.store.event_text(&p.source_event_id).ok()??;
            body.get(start_byte as usize..end_byte as usize)?.to_owned()
        }
        _ => return None,
    };
    line.lines().next().map(str::to_owned)
}

/// The records the server should hold, and the ones that rest on a recording that could not be read
/// just now. Those are left as they are there: not reading a recording is not deleting it.
pub(super) fn project(state: &Path, b: &BriefingApp) -> Result<(Records, BTreeSet<String>)> {
    let m = &b.memory;
    let db = &m.store;
    let now = b.clock().now_ms();
    let settings = b.settings().ok_or(Issue::Offline)?.1;
    let names = records::owner_names(state, m, &settings);
    let rows = recordings::all(state);
    let unread = recordings::unread(state, &rows)?;
    let mut kept: BTreeSet<String> = unread.iter().map(|id| format!("encounter:{id}")).collect();
    let lost = |e: &Event| meeting(e).is_some_and(|id| unread.contains(&id));
    let public: HashMap<_, _> = rows
        .iter()
        .filter(|r| !r.device_only)
        .map(|r| (r.id.as_str(), r))
        .collect();
    let allowed = |e: &Event| meeting(e).is_none_or(|id| public.contains_key(id.as_str()));
    let supports =
        |id: &str| -> Result<bool> { Ok(!db.event_is_revoked(id)? && allowed(&db.get_event(id)?)) };
    let mut records = Records::new();
    let skipped = std::cell::Cell::new(0);
    let mut put = |kind: &str, id: &str, body: Value, wake: Option<i64>| {
        if !valid_id(id) {
            skipped.set(skipped.get() + 1);
            return;
        }
        let mut record = json!({"kind":kind,"id":id,"body":body});
        if let Some(at) = wake {
            record["wakeAt"] = json!(at);
        }
        records.insert(format!("{kind}:{id}"), record);
    };
    let seq = db.current_seq()?;
    let signals = Signals::read(m, &names, &rows);
    let mut known = HashSet::new();
    for r in &rows {
        let Some(ids) = signals.attended.get(&r.id) else {
            continue;
        };
        if r.device_only {
            continue;
        }
        known.extend(ids.iter().cloned());
        if r.outcome().is_none() {
            continue;
        }
        let mut people: Vec<_> = ids.iter().filter(|id| valid_id(id)).collect();
        people.sort();
        people.truncate(100);
        if people.is_empty() || instant(&json!(r.created_at)).is_none() {
            skipped.set(skipped.get() + 1);
            continue;
        }
        let via = if r.from_phone {
            "phone"
        } else if r.imported {
            "import"
        } else {
            "recording"
        };
        let mut body = json!({"at":r.created_at,"via":via,"people":people});
        if let Some(title) = r.title.as_ref().and_then(|t| text(t, 240)) {
            body["title"] = json!(title);
        }
        put("encounter", &r.id, body, None);
    }
    let reviews = m.review_ids().ok_or(Issue::Offline)?;
    let promises = db.list_promises(None)?;
    let open = records::visible_commitments(m, &names, i64::MAX, &promises, &reviews, |_| None)
        .map_err(|_| Issue::Offline)?;
    // The phone cannot tell which page is the person's own: names repeat, and "Me" can be anybody's word.
    let mine: HashSet<_> = open
        .iter()
        .filter(|c| c.mine == Some(true))
        .map(|c| c.id.clone())
        .collect();
    let owed: HashSet<_> = open
        .iter()
        .filter(|c| c.mine == Some(false) && c.counterpart.is_some())
        .map(|c| c.id.clone())
        .collect();
    let snoozes = promises
        .iter()
        .filter_map(|p| Some((p.id.clone(), p.snooze_until?)))
        .collect();
    let wakes = signals.wakes(
        &open,
        &*b.store.lock().map_err(|_| Issue::Offline)?,
        &settings,
        now,
        &snoozes,
    );
    let mut transcripts = HashMap::new();
    for p in promises {
        if p.promisor_id == m.arca || reviews.contains(&p.id) {
            continue;
        }
        if !supports(&p.source_event_id)? {
            if lost(&db.get_event(&p.source_event_id)?) {
                kept.insert(format!("promise:{}", p.id));
            }
            continue;
        }
        let Some(action) = text(&p.action, 500) else {
            skipped.set(skipped.get() + 1);
            continue;
        };
        if !valid_id(&p.promisor_id) || !valid_id(&p.beneficiary_id) {
            skipped.set(skipped.get() + 1);
            continue;
        }
        let who = |id: &str, own: bool| {
            if own || id == m.owner {
                ME.into()
            } else {
                id.to_owned()
            }
        };
        let from = who(&p.promisor_id, mine.contains(&p.id));
        let to = who(&p.beneficiary_id, owed.contains(&p.id));
        let mut body = json!({"action":action,"promisor":from,"status":p.status.as_str()});
        if p.beneficiary_id != m.arca && to != from {
            body["beneficiary"] = json!(to);
        }
        if let Some(at) = p.due_at {
            if instant(&json!(at)).is_none() {
                skipped.set(skipped.get() + 1);
                continue;
            }
            body["due"] = json!({"at":at});
        } else if let Some(day) = &p.due_local_date {
            let Some(zone) = text(p.due_timezone.as_deref().unwrap_or("UTC"), 80) else {
                skipped.set(skipped.get() + 1);
                continue;
            };
            if day.len() != 10 || day.parse::<jiff::civil::Date>().is_err() {
                skipped.set(skipped.get() + 1);
                continue;
            }
            body["due"] = json!({"day":day,"timezone":zone});
        }
        let event = db.get_event(&p.source_event_id)?;
        if let Some(r) = meeting(&event).and_then(|id| public.get(id.as_str()))
            && let Some(title) = r.title.as_ref().and_then(|t| text(t, 240))
            && let Some(at) = instant(&json!(r.created_at))
        {
            body["source"] = json!({"title":title,"at":at});
        }
        if (meeting(&event).is_some() || event.channel == EventChannel::T3)
            && let Some(line) = quote(m, &p, &mut transcripts).and_then(|s| text(&s, 200))
        {
            body["quote"] = json!(line);
        }
        put("promise", &p.id, body, wakes.get(&p.id).copied());
    }
    for entry in db.memory_index()?.entries {
        let e = entry.entity;
        let mut person = json!({});
        for c in db.claims_as_of(&e.id, now, seq)? {
            let mut visible = false;
            for proof in db.claim_evidence(&c.id)? {
                if proof.polarity == EvidencePolarity::Supports && supports(&proof.event_id)? {
                    visible = true;
                    break;
                }
                if lost(&db.get_event(&proof.event_id)?) {
                    kept.insert(format!("claim:{}", c.id));
                }
            }
            if !visible {
                continue;
            }
            // claim_text can fall back to serializing an arbitrary JSON object.
            // Only a named object, a string or an explicit text field is a cloud claim.
            if c.object_entity_id.is_none()
                && !c
                    .value
                    .as_ref()
                    .is_some_and(|v| v.is_string() || v["text"].is_string())
            {
                skipped.set(skipped.get() + 1);
                continue;
            }
            let Some(value) = text(&records::claim_text(m, &c), 500) else {
                skipped.set(skipped.get() + 1);
                continue;
            };
            if !valid_id(&e.id) {
                skipped.set(skipped.get() + 1);
                continue;
            }
            let subject = if e.id == m.owner { ME } else { &e.id };
            let mut body = json!({"subject":subject,"text":value});
            if let Some(at) = instant(&json!(c.valid_from)) {
                body["validFrom"] = json!(at);
            }
            put("claim", &c.id, body, None);
            match c.predicate {
                ClaimPredicate::WorksAt => person["org"] = json!(text(&value, 160)),
                ClaimPredicate::Role => person["role"] = json!(text(&value, 160)),
                _ => {}
            }
        }
        if e.kind != EntityKind::Person || brain::is_placeholder_person(&e) {
            continue;
        }
        let episodes = db.entity_episodes(&e.id, -1)?;
        let mut seen = e.id == m.owner || known.contains(&e.id) || episodes.iter().any(allowed);
        let mut waits = episodes.iter().any(lost);
        let mut sourced = !episodes.is_empty();
        let mut aliases = BTreeSet::new();
        for a in db.list_aliases(&e.id)? {
            if a.valid_to.is_some() {
                continue;
            }
            sourced = true;
            if !supports(&a.source_event_id)? {
                waits |= lost(&db.get_event(&a.source_event_id)?);
                continue;
            }
            seen = true;
            if a.kind == AliasKind::Name
                && let Some(name) = text(&a.lookup_key, 254)
            {
                aliases.insert(name);
            }
        }
        // A page alone does not say where its name came from. It can be all that is left of a
        // recording that stays on this Mac.
        if !seen {
            // Only a recording that cannot be read right now may still know them.
            if waits || !sourced && !unread.is_empty() {
                kept.insert(format!("person:{}", e.id));
            }
            continue;
        }
        let Some(name) = text(&e.display_name, 160) else {
            skipped.set(skipped.get() + 1);
            continue;
        };
        person["name"] = json!(name);
        person["aliases"] = json!(aliases.into_iter().take(32).collect::<Vec<_>>());
        put(
            "person",
            if e.id == m.owner { ME } else { &e.id },
            person,
            None,
        );
    }
    let skipped = skipped.get();
    if skipped > 0 {
        eprintln!("Arca memory: omitted {skipped} invalid records");
    }
    Ok((records, kept))
}

#[derive(Serialize, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct CopyState {
    account: String,
    epoch: Option<String>,
    revision: i64,
    hashes: BTreeMap<String, String>,
    acked: BTreeSet<String>,
    /// The person turned the copy off, and the server has not confirmed yet: `copy` or `delete`.
    #[serde(default)]
    erase: Option<String>,
    // Set before sending. An interrupted upload may have reached the server,
    // even if the local edit was reversed before the next attempt.
    uncertain: bool,
    last_sync: Option<i64>,
    reason: Option<Issue>,
    waiting: usize,
}

fn save(path: &Path, value: &impl Serialize) -> Result<()> {
    let mut f = tempfile::NamedTempFile::new_in(path.parent().ok_or(Issue::Offline)?)?;
    serde_json::to_writer(&mut f, value).map_err(|_| Issue::Offline)?;
    f.as_file().sync_all()?;
    f.persist(path).map_err(|_| Issue::Offline)?;
    Ok(())
}

struct Cloud {
    profile: PathBuf,
    account: String,
    briefing: BriefingApp,
    token: Box<dyn Fn() -> Option<String> + Send + Sync>,
    base: String,
    http: reqwest::Client,
    // Serialize only writers of this checkpoint, never Memory or the chat.
    writer: Mutex<()>,
    wake: tokio::sync::Notify,
}

impl Cloud {
    fn file(&self) -> PathBuf {
        self.profile.join("cloud-memory.json")
    }
    fn load(&self) -> CopyState {
        let empty = || CopyState {
            account: self.account.clone(),
            ..Default::default()
        };
        match std::fs::read(self.file())
            .ok()
            .and_then(|v| serde_json::from_slice::<CopyState>(&v).ok())
        {
            Some(s) if s.account == self.account => s,
            _ => empty(),
        }
    }
    fn enabled(&self) -> bool {
        // Independent opt-in receipt keeps a lost checkpoint distinguishable from
        // a new profile. No request on startup before explicit consent.
        std::fs::read(self.profile.join("cloud-memory-enabled"))
            .ok()
            .and_then(|v| serde_json::from_slice::<String>(&v).ok())
            .as_ref()
            == Some(&self.account)
    }
    fn active(&self, on: bool) -> Result<()> {
        save(
            &self.profile.join("cloud-memory-enabled"),
            &if on { self.account.as_str() } else { "" },
        )
    }
    fn credential(&self) -> Result<String> {
        if self.account == "local" {
            return Err(Issue::SignedOut);
        }
        (self.token)().ok_or(Issue::SignedOut)
    }
    async fn request(
        &self,
        method: Method,
        path: &str,
        input: Option<Value>,
        limit: usize,
    ) -> Result<Vec<u8>> {
        let token = self.credential()?;
        let mut req = self
            .http
            .request(method, format!("{}{path}", self.base))
            .header("x-arca-device", &token)
            .header("x-arca-expected-owner", &self.account);
        if let Some(data) = input {
            req = req.json(&data);
        }
        let mut response = req.send().await.map_err(|_| Issue::Offline)?;
        let status = response.status().as_u16();
        let mut bytes = vec![];
        while let Some(chunk) = response.chunk().await.map_err(|_| Issue::Offline)? {
            if bytes.len() + chunk.len() > limit {
                return Err(Issue::Offline);
            }
            bytes.extend_from_slice(&chunk);
        }
        if self.credential()? != token {
            return Err(Issue::SignedOut);
        }
        if status == 200 {
            return Ok(bytes);
        }
        let error = serde_json::from_slice::<Value>(&bytes).unwrap_or_default();
        Err(match (status, error["error"].as_str()) {
            (401 | 403, _) => Issue::SignedOut,
            (409, Some("off" | "epoch")) => Issue::Off,
            (409, Some("otherMac")) => Issue::OtherMac,
            (413, Some("full")) => Issue::Full,
            _ => Issue::Offline,
        })
    }
    async fn json(&self, method: Method, path: &str, body: Option<Value>) -> Result<Value> {
        let bytes = self.request(method, path, body, 16 * MIB).await?;
        serde_json::from_slice(&bytes).map_err(|_| Issue::Offline)
    }

    async fn recover(&self, s: &mut CopyState) -> Result<()> {
        let status = self.json(Method::GET, "", None).await?;
        if status["on"] == false {
            return Err(Issue::Off);
        }
        if status["writer"] != "this" {
            return Err(Issue::OtherMac);
        }
        let epoch = status["epoch"].as_str().ok_or(Issue::Offline)?;
        if s.epoch.as_deref().is_some_and(|old| old != epoch) {
            return Err(Issue::Off);
        }
        let mut hashes = BTreeMap::new();
        let mut after = 0;
        loop {
            let page = self
                .json(
                    Method::GET,
                    &format!("/records?epoch={epoch}&after={after}&limit=200"),
                    None,
                )
                .await?;
            for record in page["records"].as_array().ok_or(Issue::Offline)? {
                let mut row = record.clone();
                let kind = row["kind"].as_str().ok_or(Issue::Offline)?;
                let id = row["id"].as_str().ok_or(Issue::Offline)?;
                let key = format!("{kind}:{id}");
                s.revision = s
                    .revision
                    .max(row["revision"].as_i64().ok_or(Issue::Offline)?);
                if row["deleted"] == true {
                    hashes.remove(&key);
                    continue;
                }
                row.as_object_mut()
                    .ok_or(Issue::Offline)?
                    .remove("revision");
                if row["wakeAt"].is_string() {
                    row["wakeAt"] = json!(instant(&row["wakeAt"]).ok_or(Issue::Offline)?);
                }
                hashes.insert(key, brain::hash(&row.to_string()));
            }
            if page["more"] == false {
                break;
            }
            after = page["change"]
                .as_u64()
                .filter(|next| *next > after)
                .ok_or(Issue::Offline)?;
        }
        s.epoch = Some(epoch.to_owned());
        s.hashes = hashes;
        s.uncertain = false;
        save(&self.file(), s)
    }

    /// The ledger applies an answer id once. One it could not save now stays on the server.
    fn answers(&self, s: &mut CopyState, answers: &[Value]) -> Result<()> {
        for a in answers {
            let id = a["id"]
                .as_str()
                .filter(|id| valid_id(id))
                .ok_or(Issue::Offline)?;
            let action = match a["action"].as_str() {
                Some("done") => Some(StateAction::Done),
                Some("drop") => Some(StateAction::Discard),
                Some("snooze") => instant(&a["until"])
                    .filter(|t| *t > 0)
                    .map(StateAction::Snooze),
                _ => None,
            };
            if let (Some(action), Some(promise)) = (action, a["promiseId"].as_str()) {
                let command = format!("phone:{}:{id}", self.account);
                if let Err(Refusal::Store(_) | Refusal::Changed) = self
                    .briefing
                    .memory
                    .answer_promise(&command, promise, &action)
                {
                    continue;
                }
            }
            s.acked.insert(id.to_owned());
        }
        Ok(())
    }

    async fn sync(&self, s: &mut CopyState) -> Result<()> {
        self.credential()?;
        if s.uncertain || s.epoch.is_none() {
            self.recover(s).await?
        }
        let profile = self.profile.clone();
        let b = self.briefing.clone();
        let (rows, kept) = tokio::task::spawn_blocking(move || project(&profile, &b))
            .await
            .map_err(|_| Issue::Offline)??;
        let mut diff = vec![];
        let gone = |key: &&String| !rows.contains_key(*key) && !kept.contains(*key);
        for key in s.hashes.keys().filter(gone) {
            let (kind, id) = key.split_once(':').ok_or(Issue::Offline)?;
            diff.push((
                key.clone(),
                None,
                json!({"kind":kind,"id":id,"deleted":true}),
            ));
        }
        for (key, row) in rows {
            let hash = brain::hash(&row.to_string());
            if s.hashes.get(&key) != Some(&hash) {
                diff.push((key, Some(hash), row));
            }
        }
        let mut changes = diff.into_iter().peekable();
        loop {
            let mut records = vec![];
            let mut accepted = vec![];
            // 200 maximum-length escaped IDs plus framing and revisions.
            let mut size = 32 * 1024;
            while let Some((_, _, row)) = changes.peek() {
                let len = row.to_string().len() + 48;
                if records.len() == 200 || size + len > MIB {
                    break;
                }
                size += len;
                let (key, hash, mut row) = changes.next().unwrap();
                s.revision = brain::now_ms().max(s.revision + 1);
                row["revision"] = json!(s.revision);
                records.push(row);
                accepted.push((key, hash));
            }
            let acked: Vec<_> = s.acked.iter().take(200).cloned().collect();
            s.waiting = accepted.len() + changes.len() + s.acked.len();
            s.uncertain = !records.is_empty();
            save(&self.file(), s)?;
            let response = self
                .json(
                    Method::POST,
                    "/sync",
                    Some(json!({"epoch":s.epoch,"records":records,"acked":acked})),
                )
                .await?;
            if response["stored"] != records.len() || response["stale"] != 0 {
                return Err(Issue::Offline);
            }
            for (key, hash) in accepted {
                match hash {
                    Some(h) => {
                        s.hashes.insert(key, h);
                    }
                    None => {
                        s.hashes.remove(&key);
                    }
                }
            }
            s.uncertain = false;
            for id in acked {
                s.acked.remove(&id);
            }
            self.answers(s, response["answers"].as_array().ok_or(Issue::Offline)?)?;
            s.waiting = changes.len() + s.acked.len();
            s.reason = None;
            s.last_sync = Some(brain::now_ms());
            save(&self.file(), s)?;
            if changes.len() == 0 {
                break;
            }
        }
        Ok(())
    }

    fn stopped(&self, s: &mut CopyState, issue: Issue) -> Result<()> {
        s.reason = Some(issue);
        if matches!(issue, Issue::Off | Issue::Full | Issue::OtherMac) {
            self.active(false)?;
            s.epoch = None;
            s.waiting = 0;
        }
        save(&self.file(), s)
    }

    /// Finishes turning the copy off. It is kept in the file until the server has done it, so being
    /// offline cannot leave a copy behind that the person believes is gone.
    async fn erase(&self, s: &mut CopyState) -> Result<()> {
        let Some(confirm) = s.erase.clone() else {
            return Ok(());
        };
        self.active(false)?;
        // What was tapped on the phone before is still the person's word.
        let last = json!({"epoch":s.epoch,"records":[],"acked":[]});
        if s.epoch.is_some()
            && let Ok(reply) = self.json(Method::POST, "/sync", Some(last)).await
            && let Some(answers) = reply["answers"].as_array()
        {
            let _ = self.answers(s, answers);
        }
        let input = json!({"confirm":confirm});
        if let Err(issue) = self.json(Method::DELETE, "", Some(input)).await {
            s.reason = Some(issue);
            save(&self.file(), s)?;
            return Err(issue);
        }
        *s = CopyState {
            account: self.account.clone(),
            ..Default::default()
        };
        save(&self.file(), s)
    }

    /// Something is left to do without the person.
    fn working(&self) -> bool {
        self.enabled() || self.load().erase.is_some()
    }

    async fn tick(&self) -> Result<()> {
        let _guard = self.writer.lock().await;
        let mut s = self.load();
        if s.erase.is_some() {
            return self.erase(&mut s).await;
        }
        if !self.enabled() {
            return Ok(());
        }
        if let Err(issue) = self.sync(&mut s).await {
            self.stopped(&mut s, issue)?;
            return Err(issue);
        }
        Ok(())
    }
}

type Client = Arc<Cloud>;
async fn status(State(c): State<Client>) -> Json<Value> {
    let s = c.load();
    let on = c.enabled();
    let reason = c.credential().err().or(s.reason);
    Json(
        json!({"on":on,"reason":reason,"lastSync":s.last_sync,"records":s.hashes.len(),"waiting":s.waiting,"erasing":s.erase.is_some()}),
    )
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Enable {
    #[serde(default)]
    takeover: bool,
}
async fn enable(State(c): State<Client>, Json(change): Json<Enable>) -> Result<Json<Value>> {
    let _guard = c.writer.lock().await;
    let mut s = c.load();
    c.erase(&mut s).await?;
    let reply = match c
        .json(Method::PUT, "", Some(json!({"takeover":change.takeover})))
        .await
    {
        Ok(v) => v,
        Err(e) => {
            c.stopped(&mut s, e)?;
            return Err(e);
        }
    };
    let epoch = reply["epoch"].as_str().ok_or(Issue::Offline)?;
    if s.epoch.as_deref() != Some(epoch) {
        s = CopyState {
            account: c.account.clone(),
            epoch: Some(epoch.to_owned()),
            uncertain: true,
            ..Default::default()
        };
    }
    s.reason = None;
    save(&c.file(), &s)?;
    c.active(true)?;
    c.wake.notify_one();
    Ok(Json(json!({"on":true})))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Delete {
    everything: bool,
}
async fn disable(State(c): State<Client>, Json(change): Json<Delete>) -> Result<Json<Value>> {
    let _guard = c.writer.lock().await;
    let mut s = c.load();
    let everything = change.everything || s.erase.as_deref() == Some("delete");
    s.erase = Some(if everything { "delete" } else { "copy" }.into());
    save(&c.file(), &s)?;
    let reason = c.erase(&mut s).await.err();
    if reason.is_some() {
        c.wake.notify_one();
    }
    Ok(Json(
        json!({"on":false,"erasing":reason.is_some(),"reason":reason}),
    ))
}

async fn download(c: Client, path: &str, kind: &str) -> Result<Response> {
    let data = c.request(Method::GET, path, None, 32 * MIB).await?;
    Ok((
        [("content-type", kind), ("cache-control", "no-store")],
        data,
    )
        .into_response())
}
async fn export(State(c): State<Client>, Query(q): Query<HashMap<String, String>>) -> Response {
    let (path, kind) = match q.get("format").map(String::as_str) {
        Some("md") => ("/export?format=md", "text/markdown; charset=utf-8"),
        None | Some("json") => ("/export?format=json", "application/json"),
        _ => return StatusCode::BAD_REQUEST.into_response(),
    };
    download(c, path, kind).await.into_response()
}
async fn reads(State(c): State<Client>) -> Result<Response> {
    download(c, "/reads", "application/json").await
}

#[derive(Default)]
struct Rhythm {
    first: Option<u64>,
    changed: u64,
    next: u64,
    retry: u64,
}
impl Rhythm {
    fn change(&mut self, now: u64) {
        self.first.get_or_insert(now);
        self.changed = now;
    }
    fn due(&self, now: u64) -> bool {
        now >= self.next
            || self.retry == 0
                && self
                    .first
                    .is_some_and(|first| now >= first + 300 || now >= self.changed + 30)
    }
    fn finish(&mut self, now: u64, result: Result<()>) {
        self.first = None;
        self.retry = match result {
            Err(Issue::Offline) => (2 * self.retry).clamp(60, 3600),
            // The server may refuse a sign-in this Mac still has.
            Err(Issue::SignedOut) => (2 * self.retry).clamp(5, 300),
            _ => 0,
        };
        self.next = now + if self.retry == 0 { 600 } else { self.retry };
    }
}

async fn worker(c: Client) {
    let start = std::time::Instant::now();
    let mut rhythm = Rhythm::default();
    let mut seq = None;
    loop {
        if c.working() {
            let now = start.elapsed().as_secs();
            if let Ok(current) = c.briefing.memory.store.current_seq()
                && seq.replace(current) != Some(current)
            {
                rhythm.change(now);
            }
            if rhythm.due(now) {
                let result = c.tick().await;
                let finished = start.elapsed().as_secs();
                rhythm.finish(finished, result);
                if result.is_ok() && !c.load().acked.is_empty() {
                    rhythm.change(finished);
                }
            }
        }
        tokio::select! {
            _=c.wake.notified()=>rhythm=Rhythm::default(),
            _=c.briefing.cloud_changed.notified()=>rhythm.change(start.elapsed().as_secs()),
            _=tokio::time::sleep(Duration::from_secs(5))=>{}
        }
    }
}

pub(super) fn router(app: &App) -> std::result::Result<Router, Error> {
    let cloud = Arc::new(Cloud {
        profile: app.state.clone(),
        account: app.owner.clone(),
        briefing: app.briefing.clone(),
        token: Box::new(arca_relay_link::device_credential),
        base: BASE.into(),
        http: reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .map_err(|_| Error::Config("cannot initialize memory client".into()))?,
        writer: Mutex::new(()),
        wake: Default::default(),
    });
    tokio::spawn(worker(cloud.clone()));
    Ok(Router::new()
        .route("/v3/memory/cloud", get(status).put(enable).delete(disable))
        .route("/v3/memory/cloud/export", get(export))
        .route("/v3/memory/cloud/reads", get(reads))
        .with_state(cloud))
}

#[cfg(test)]
#[path = "cloud_memory_tests.rs"]
mod tests;
