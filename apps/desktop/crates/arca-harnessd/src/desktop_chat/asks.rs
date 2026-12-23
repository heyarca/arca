//! Promise keeper: every ask in a chat message is tracked outside the model. After a send is
//! accepted, a background toolless call splits the message into asks; each becomes a promise on
//! the Brain ledger that Arca owes the user. When a run completes, one judge call checks the open
//! asks against the reply and the work, records kept ones with their evidence, and sends the
//! still-open ones back to the agent once, quoting the user's own words. See
//! `docs/promise-keeper.md`.
use super::brain::{Memory, brain_err, commit, hash, local_timezone, now_ms, span_of};
use super::*;
use arca_brain::{
    BrainError, Citation, DueSpec, EventChannel, EventTrust, NewEvent, NewPromise, NewSearchDoc,
    Promise, PromiseState, PromiseStatus, SourceSpan,
};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet};

const MAX_ASKS: usize = 8;
pub(super) const MAX_TEXT: usize = 300;
const ASK_SEGMENT: &str = "ask";
const OVERDUE_CHECK: Duration = Duration::from_secs(60);
/// The evidence when the user closes an ask.
const BY_USER: &str = "Marked done by you";
const RETRY_WAITS: [Duration; 2] = [Duration::from_secs(5), Duration::from_secs(15)];

/// What the daemon keeps beside each ledger promise: where it came from and what the judge or the
/// user said about it. The ledger holds the state; this holds the words.
#[derive(Serialize, Deserialize, Default, Clone, Debug)]
#[serde(default, rename_all = "camelCase")]
struct Note {
    thread: String,
    message: String,
    /// Capture time and position in the message, for the checklist order.
    at: i64,
    index: usize,
    done_when: String,
    /// The user's own words for this ask.
    quote: String,
    /// The user's edit of the ask text; the ledger keeps the original.
    text: Option<String>,
    evidence: Option<String>,
    /// Why the agent put it off (deferred); the ask stays open.
    reason: Option<String>,
    /// What the judge found missing the last time.
    missing: Option<String>,
    dropped: bool,
    alerted: bool,
}

#[derive(Serialize, Deserialize, Default, Debug)]
#[serde(default, rename_all = "camelCase")]
struct Book {
    asks: BTreeMap<String, Note>,
    /// User messages that already got their one automatic follow-up.
    followed: BTreeSet<String>,
    follow_up_off: bool,
}

pub(super) struct Notebook {
    path: PathBuf,
    book: std::sync::Mutex<Book>,
    /// One judge at a time, so two runs ending together never follow up twice.
    judging: Mutex<()>,
}

impl Notebook {
    pub(super) fn open(path: PathBuf) -> Self {
        let book = std::fs::read(&path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default();
        Self {
            path,
            book: std::sync::Mutex::new(book),
            judging: Mutex::new(()),
        }
    }
    fn edit<T>(&self, f: impl FnOnce(&mut Book) -> T) -> T {
        let mut book = self.book.lock().unwrap();
        let out = f(&mut book);
        if !self.path.as_os_str().is_empty() {
            let tmp = self.path.with_extension("tmp");
            let saved = serde_json::to_vec(&*book)
                .map_err(std::io::Error::other)
                .and_then(|bytes| std::fs::write(&tmp, bytes))
                .and_then(|()| std::fs::rename(&tmp, &self.path));
            if saved.is_err() {
                eprintln!("Arca asks: notebook not saved");
            }
        }
        out
    }
    fn read<T>(&self, f: impl FnOnce(&Book) -> T) -> T {
        f(&self.book.lock().unwrap())
    }
    pub(super) fn follow_up_enabled(&self) -> bool {
        self.read(|b| !b.follow_up_off)
    }
    pub(super) fn set_follow_up(&self, on: bool) {
        self.edit(|b| b.follow_up_off = !on);
    }
}

/// Events the keeper writes for its own bookkeeping; they are not things that happened to you.
pub(super) fn bookkeeping(e: &arca_brain::Event) -> bool {
    e.segment_key == ASK_SEGMENT || e.segment_key.starts_with("ask-")
}

// ---- extraction ----

#[derive(Deserialize, Default, Debug, Clone)]
#[serde(default, rename_all = "camelCase")]
pub(super) struct Ask {
    action: String,
    done_when: String,
    due: Option<String>,
    quote: String,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Asks {
    asks: Vec<Ask>,
}

fn object<T: serde::de::DeserializeOwned>(reply: &str) -> Option<T> {
    let start = reply.find('{')?;
    let end = reply.rfind('}')?;
    serde_json::from_str(reply.get(start..=end)?).ok()
}
fn clip(text: &str, max: usize) -> String {
    text.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(max)
        .collect()
}

/// The asks in a model reply: empty when it is not the expected JSON, at most eight.
pub(super) fn parse_asks(reply: &str) -> Vec<Ask> {
    object::<Asks>(reply)
        .map(|a| a.asks)
        .unwrap_or_default()
        .into_iter()
        .filter(|a| !clip(&a.action, MAX_TEXT).is_empty())
        .take(MAX_ASKS)
        .collect()
}

fn extraction_prompt(text: &str, today: &str) -> String {
    format!(
        r#"You keep track of what the user asks an AI agent to do. Read the user's chat message between the markers and reply with one JSON object only, no prose and no code fence:
{{"asks":[{{"action":"","doneWhen":"","due":null,"quote":""}}]}}
Rules:
- One entry per separate thing the user wants done, in the user's order. A message with four requests gives four entries.
- "action": one short imperative line in the message's language.
- "doneWhen": one short line saying what shows it is done.
- "due": YYYY-MM-DD when the user names a day for it, else null. Today is {today}.
- "quote": the user's words that ask for it, copied exactly from the message.
- Greetings, thanks, chit-chat and questions one reply answers give {{"asks":[]}}.
- At most 8 entries.
<<<MESSAGE
{text}
MESSAGE>>>"#,
        text = text.chars().take(60_000).collect::<String>(),
    )
}

fn local_date(due: Option<&str>) -> Option<DueSpec> {
    let d = due?.trim();
    (d.len() == 10).then_some(())?;
    d.parse::<jiff::civil::Date>().ok()?;
    Some(DueSpec::LocalDate {
        date: d.into(),
        timezone: local_timezone(),
    })
}

impl Memory {
    /// Store one message's asks on the ledger. Keys come from thread + message + position, so a
    /// replayed capture returns the same promises.
    pub(super) fn record_asks(
        &self,
        thread: &str,
        message: &str,
        text: &str,
        asks: Vec<Ask>,
    ) -> std::result::Result<Vec<String>, BrainError> {
        if asks.is_empty() {
            return Ok(Vec::new());
        }
        let key = format!("ask\u{1f}{thread}\u{1f}{message}");
        let at = now_ms();
        let event = self
            .store
            .record_event(
                &commit("event", &key),
                NewEvent {
                    channel: EventChannel::T3,
                    source_account: "desktop-chat".into(),
                    source_object: thread.into(),
                    source_revision: message.into(),
                    segment_key: ASK_SEGMENT.into(),
                    thread_key: Some(thread.into()),
                    occurred_at: at,
                    trust: EventTrust::Direct,
                    source_ref: json!({"threadId": thread, "messageId": message,
                        "title": text.lines().next().unwrap_or("").chars().take(80).collect::<String>()}),
                    content_hash: hash(text),
                },
            )?
            .value
            .id;
        self.store.add_search_doc(
            &commit("doc", &key),
            NewSearchDoc {
                event_id: event.clone(),
                span_key: "body".into(),
                normalized_text: text.into(),
            },
        )?;
        let mut ids = Vec::new();
        for (index, ask) in asks.into_iter().take(MAX_ASKS).enumerate() {
            let key = hash(&format!("{thread}\u{1f}{message}\u{1f}{index}"));
            let span = span_of(text, ask.quote.trim());
            let quote = match &span {
                SourceSpan::Text {
                    start_byte,
                    end_byte,
                } => text[*start_byte as usize..*end_byte as usize].to_owned(),
                // The model's quote is not in the message: send back the whole message, never a paraphrase.
                _ => text.chars().take(600).collect(),
            };
            let promise = self.store.add_promise(
                &commit("ask", &key),
                NewPromise {
                    commitment_key: key,
                    promisor_id: self.arca.clone(),
                    beneficiary_id: self.owner.clone(),
                    action: clip(&ask.action, MAX_TEXT),
                    source_event_id: event.clone(),
                    source_span: span,
                    due: local_date(ask.due.as_deref()),
                },
                None,
            )?;
            let id = promise.value.id;
            self.asks.edit(|b| {
                b.asks.entry(id.clone()).or_insert_with(|| Note {
                    thread: thread.into(),
                    message: message.into(),
                    at,
                    index,
                    done_when: clip(&ask.done_when, MAX_TEXT),
                    quote,
                    ..Default::default()
                });
            });
            ids.push(id);
        }
        Ok(ids)
    }

    fn arca_promises(&self) -> std::result::Result<Vec<Promise>, BrainError> {
        Ok(self
            .store
            .list_promises(Some(&self.arca))?
            .into_iter()
            .filter(|p| p.promisor_id == self.arca)
            .collect())
    }

    fn ask_json(&self, p: &Promise, n: &Note, now: i64) -> Value {
        let state = match p.status {
            PromiseStatus::Done => "kept",
            PromiseStatus::Broken => "dropped",
            _ if n.reason.is_some() => "deferred",
            _ => "open",
        };
        let open = matches!(p.status, PromiseStatus::Open | PromiseStatus::Snoozed);
        json!({"id": p.id, "threadId": n.thread, "messageId": n.message,
               "action": n.text.as_deref().unwrap_or(p.action.as_str()), "doneWhen": n.done_when, "quote": n.quote,
               "state": state, "evidence": n.evidence, "reason": n.reason, "missing": n.missing,
               "dueLocalDate": p.due_local_date, "createdAt": n.at,
               "overdue": open && super::briefing::due_instant(p).is_some_and(|due| due < now)})
    }

    /// The thread's checklist, in the order the user asked. Dropped asks leave it.
    pub(super) fn thread_asks(&self, thread: &str) -> std::result::Result<Value, BrainError> {
        let promises = self.arca_promises()?;
        let now = now_ms();
        Ok(self.asks.read(|b| {
            let mut rows: Vec<_> = promises
                .iter()
                .filter_map(|p| Some((p, b.asks.get(&p.id)?)))
                .filter(|(p, n)| {
                    n.thread == thread && !n.dropped && p.status != PromiseStatus::Broken
                })
                .collect();
            rows.sort_by_key(|(_, n)| (n.at, n.message.clone(), n.index));
            json!(
                rows.iter()
                    .map(|(p, n)| self.ask_json(p, n, now))
                    .collect::<Vec<_>>()
            )
        }))
    }

    /// Arca's open asks in every thread: a due date first (soonest first), then the newest.
    pub(super) fn open_asks(&self) -> std::result::Result<Value, BrainError> {
        let promises = self.arca_promises()?;
        let now = now_ms();
        Ok(self.asks.read(|b| {
            let mut rows: Vec<_> = promises
                .iter()
                .filter(|p| matches!(p.status, PromiseStatus::Open | PromiseStatus::Snoozed))
                .filter_map(|p| Some((p, b.asks.get(&p.id).filter(|n| !n.dropped)?)))
                .collect();
            rows.sort_by_key(|(p, n)| {
                let due = super::briefing::due_instant(p);
                (
                    due.is_none(),
                    due.unwrap_or(0),
                    std::cmp::Reverse(n.at),
                    n.index,
                )
            });
            json!(
                rows.iter()
                    .map(|(p, n)| self.ask_json(p, n, now))
                    .collect::<Vec<_>>()
            )
        }))
    }

    /// Arca's record for Insights: asks kept, and asks still open past their due date.
    pub(super) fn ask_score(&self, now: i64) -> std::result::Result<(usize, usize), BrainError> {
        let promises = self.arca_promises()?;
        let kept = promises
            .iter()
            .filter(|p| p.status == PromiseStatus::Done)
            .count();
        let missed = self.asks.read(|b| {
            promises
                .iter()
                .filter(|p| matches!(p.status, PromiseStatus::Open | PromiseStatus::Snoozed))
                .filter(|p| b.asks.get(&p.id).is_some_and(|n| !n.dropped))
                .filter(|p| super::briefing::due_instant(p).is_some_and(|due| due < now))
                .count()
        });
        Ok((kept, missed))
    }

    /// Open asks past due that have not alerted yet, marked as alerted: (thread, ask id).
    pub(super) fn due_alerts(
        &self,
        now: i64,
    ) -> std::result::Result<Vec<(String, String)>, BrainError> {
        let promises = self.arca_promises()?;
        Ok(self.asks.edit(|b| {
            let mut out = Vec::new();
            for p in promises.iter().filter(|p| p.status == PromiseStatus::Open) {
                if let Some(n) = b.asks.get_mut(&p.id)
                    && !n.dropped
                    && !n.alerted
                    && super::briefing::due_instant(p).is_some_and(|due| due < now)
                {
                    n.alerted = true;
                    out.push((n.thread.clone(), p.id.clone()));
                }
            }
            out
        }))
    }

    /// A verdict citation: one bookkeeping event carrying the evidence text.
    fn verdict_event(
        &self,
        id: &str,
        kind: &str,
        text: &str,
    ) -> std::result::Result<String, BrainError> {
        let key = format!("ask-{kind}\u{1f}{id}");
        let event = self.store.record_event(
            &commit("event", &key),
            NewEvent {
                channel: EventChannel::T3,
                source_account: "desktop-chat".into(),
                source_object: id.into(),
                source_revision: hash(text),
                segment_key: format!("ask-{kind}"),
                thread_key: None,
                occurred_at: now_ms(),
                trust: EventTrust::Derived,
                source_ref: json!({"askId": id}),
                content_hash: hash(text),
            },
        )?;
        self.store.add_search_doc(
            &commit("doc", &key),
            NewSearchDoc {
                event_id: event.value.id.clone(),
                span_key: "body".into(),
                normalized_text: text.into(),
            },
        )?;
        Ok(event.value.id)
    }

    fn close(&self, p: &Promise, kind: &str, text: &str) -> std::result::Result<(), BrainError> {
        let event = self.verdict_event(&p.id, kind, text)?;
        let evidence = Citation {
            event_id: event,
            span: SourceSpan::Record,
        };
        let next = if kind == "dropped" {
            PromiseState::Broken { evidence }
        } else {
            PromiseState::Done { evidence }
        };
        self.store
            .set_promise_state(&commit(&format!("ask-{kind}"), &p.id), &p.id, p.seq, next)?;
        Ok(())
    }

    /// The user's own action on one ask of this thread.
    pub(super) fn act_on_ask(
        &self,
        thread: &str,
        id: &str,
        action: &AskAction,
    ) -> std::result::Result<(), AskRefusal> {
        if self
            .asks
            .read(|b| b.asks.get(id).is_none_or(|n| n.thread != thread))
        {
            return Err(AskRefusal::NotFound);
        }
        let p = self
            .arca_promises()?
            .into_iter()
            .find(|p| p.id == id)
            .ok_or(AskRefusal::NotFound)?;
        if matches!(p.status, PromiseStatus::Done | PromiseStatus::Broken) {
            return Err(AskRefusal::Closed);
        }
        match action {
            AskAction::Done => {
                self.close(&p, "kept", BY_USER)?;
                self.asks.edit(|b| {
                    if let Some(n) = b.asks.get_mut(id) {
                        n.evidence = Some(BY_USER.into());
                        n.reason = None;
                    }
                });
            }
            AskAction::Drop => {
                self.close(&p, "dropped", "Dropped by you")?;
                self.asks.edit(|b| {
                    if let Some(n) = b.asks.get_mut(id) {
                        n.dropped = true;
                    }
                });
            }
            AskAction::Edit(text) => self.asks.edit(|b| {
                if let Some(n) = b.asks.get_mut(id) {
                    n.text = Some(text.clone());
                }
            }),
        }
        Ok(())
    }
}

// ---- judge ----

#[derive(Deserialize, Default, Debug)]
#[serde(default)]
struct Verdict {
    ask: usize,
    state: String,
    evidence: Option<String>,
    reason: Option<String>,
    missing: Option<String>,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Verdicts {
    verdicts: Vec<Verdict>,
}

/// One ask the judge looks at.
#[derive(Clone, Debug)]
pub(super) struct Open {
    id: String,
    message: String,
    action: String,
    done_when: String,
    quote: String,
}

/// What the run did, as the work log has it: files it changed and commands it ran.
pub(super) fn work_summary(projection: &Value, run: &str) -> String {
    let mut files = BTreeSet::new();
    let mut commands = Vec::new();
    for i in projection["turnItems"].as_array().into_iter().flatten() {
        if i["runId"] != run {
            continue;
        }
        match i["type"].as_str() {
            Some("file_change") => {
                if let Some(name) = i["fileName"].as_str() {
                    files.insert(name.to_owned());
                }
            }
            Some("command_execution") => {
                let exit = i["exitCode"]
                    .as_i64()
                    .map_or_else(|| "no exit code".to_owned(), |c| format!("exit {c}"));
                commands.push(format!(
                    "- `{}` ({exit})",
                    clip(i["input"].as_str().unwrap_or(""), 300)
                ));
            }
            _ => {}
        }
    }
    for c in projection["changes"].as_array().into_iter().flatten() {
        if let Some(path) = c["path"].as_str() {
            files.insert(path.to_owned());
        }
    }
    let files = if files.is_empty() {
        "none".to_owned()
    } else {
        files.into_iter().take(80).collect::<Vec<_>>().join(", ")
    };
    let commands = if commands.is_empty() {
        "none".to_owned()
    } else {
        commands
            .into_iter()
            .rev()
            .take(40)
            .rev()
            .collect::<Vec<_>>()
            .join("\n")
    };
    format!("Changed files: {files}\nCommands:\n{commands}")
}

fn judge_prompt(asks: &[Open], reply: &str, work: &str) -> String {
    let list: String = asks
        .iter()
        .enumerate()
        .map(|(i, a)| {
            format!(
                "{}. {}\n   Done when: {}\n   The user's words: \"{}\"\n",
                i + 1,
                a.action,
                a.done_when,
                a.quote
            )
        })
        .collect();
    let reply: String = reply.chars().take(40_000).collect();
    format!(
        r#"You check whether an AI agent finished what the user asked. Read the asks, the agent's final reply and the work it did, then reply with one JSON object only, no prose and no code fence:
{{"verdicts":[{{"ask":1,"state":"kept","evidence":""}},{{"ask":2,"state":"deferred","reason":""}},{{"ask":3,"state":"open","missing":""}}]}}
Rules:
- One verdict per ask, by its number.
- "kept": the reply or the work shows it is done. "evidence" names what shows it: a file, a test result, a command, a link. A promise to do it later is not kept.
- "deferred": the agent says it cannot or will not do it now and gives a reason. Copy the reason.
- "open": anything else, including asks the reply never mentions. "missing" says what is not done.
<<<ASKS
{list}ASKS>>>
<<<REPLY
{reply}
REPLY>>>
<<<WORK
{work}
WORK>>>"#
    )
}

/// Per ask, in order: Some(kept evidence), deferred reason, or open (with what is missing).
#[derive(Debug, PartialEq)]
pub(super) enum Judged {
    Kept(String),
    Deferred(String),
    Open(Option<String>),
}

/// The judge's verdicts lined up with the asks; `None` when the reply is not the expected JSON.
/// An ask without a verdict, or "kept" without evidence, stays open.
pub(super) fn parse_verdicts(reply: &str, count: usize) -> Option<Vec<Judged>> {
    let v = object::<Verdicts>(reply)?;
    Some(
        (1..=count)
            .map(|n| {
                let Some(v) = v.verdicts.iter().find(|v| v.ask == n) else {
                    return Judged::Open(None);
                };
                let text = |t: &Option<String>| {
                    t.as_deref()
                        .map(|t| clip(t, MAX_TEXT))
                        .filter(|t| !t.is_empty())
                };
                match (v.state.as_str(), text(&v.evidence), text(&v.reason)) {
                    ("kept", Some(e), _) => Judged::Kept(e),
                    ("deferred", _, Some(r)) => Judged::Deferred(r),
                    _ => Judged::Open(text(&v.missing)),
                }
            })
            .collect(),
    )
}

impl Memory {
    /// The open asks of this thread from messages up to and including `upto` (message order).
    pub(super) fn judgeable(
        &self,
        thread: &str,
        upto: &[String],
    ) -> std::result::Result<Vec<Open>, BrainError> {
        let promises = self.arca_promises()?;
        Ok(self.asks.read(|b| {
            let mut rows: Vec<_> = promises
                .iter()
                .filter(|p| matches!(p.status, PromiseStatus::Open | PromiseStatus::Snoozed))
                .filter_map(|p| Some((p, b.asks.get(&p.id)?)))
                .filter(|(_, n)| n.thread == thread && !n.dropped && upto.contains(&n.message))
                .collect();
            rows.sort_by_key(|(_, n)| (n.at, n.index));
            rows.into_iter()
                .map(|(p, n)| Open {
                    id: p.id.clone(),
                    message: n.message.clone(),
                    action: n.text.clone().unwrap_or_else(|| p.action.clone()),
                    done_when: n.done_when.clone(),
                    quote: n.quote.clone(),
                })
                .collect()
        }))
    }

    /// Record the verdicts; returns the asks still open (deferred ones are not).
    pub(super) fn apply_verdicts(
        &self,
        asks: &[Open],
        verdicts: Vec<Judged>,
    ) -> std::result::Result<Vec<Open>, BrainError> {
        let promises = self.arca_promises()?;
        let mut open = Vec::new();
        for (ask, verdict) in asks.iter().zip(verdicts) {
            let Some(p) = promises.iter().find(|p| p.id == ask.id) else {
                continue;
            };
            match verdict {
                Judged::Kept(evidence) => {
                    match self.close(p, "kept", &evidence) {
                        // The user closed it meanwhile: their action stands.
                        Err(
                            BrainError::VersionConflict { .. } | BrainError::InvalidTransition(_),
                        ) => continue,
                        other => other?,
                    }
                    self.asks.edit(|b| {
                        if let Some(n) = b.asks.get_mut(&ask.id) {
                            n.evidence = Some(evidence);
                            n.reason = None;
                            n.missing = None;
                        }
                    });
                }
                Judged::Deferred(reason) => self.asks.edit(|b| {
                    if let Some(n) = b.asks.get_mut(&ask.id) {
                        n.reason = Some(reason);
                        n.missing = None;
                    }
                }),
                Judged::Open(missing) => {
                    self.asks.edit(|b| {
                        if let Some(n) = b.asks.get_mut(&ask.id) {
                            n.reason = None;
                            n.missing = missing;
                        }
                    });
                    open.push(ask.clone());
                }
            }
        }
        Ok(open)
    }

    /// The open asks whose messages have not had their one follow-up, now marked as followed up.
    /// Marked before the send, so a crash can only lose a follow-up, never repeat one.
    pub(super) fn claim_follow_up(&self, open: Vec<Open>) -> Vec<Open> {
        if !self.asks.follow_up_enabled() {
            return Vec::new();
        }
        self.asks.edit(|b| {
            let due: Vec<Open> = open
                .into_iter()
                .filter(|a| !b.followed.contains(&a.message))
                .collect();
            for a in &due {
                b.followed.insert(a.message.clone());
            }
            due
        })
    }
}

/// The follow-up Arca sends: the open asks in the user's own words, then what to report.
pub(super) fn follow_up_text(open: &[Open]) -> String {
    let korean = open.iter().any(|a| {
        a.quote
            .chars()
            .any(|c| ('\u{AC00}'..='\u{D7A3}').contains(&c))
    });
    let quotes: String = open
        .iter()
        .map(|a| {
            a.quote
                .trim()
                .lines()
                .map(|l| format!("> {l}"))
                .collect::<Vec<_>>()
                .join("\n")
                + "\n\n"
        })
        .collect();
    if korean {
        format!(
            "아직 안 끝난 요청이 있어요:\n\n{quotes}끝냈으면 근거(테스트 결과·파일·링크)를 붙이고, 못 하면 이유를 적어 주세요."
        )
    } else {
        format!(
            "Some requests are not finished yet:\n\n{quotes}If you finished one, add the evidence (test result, file, link). If you can't, say why."
        )
    }
}

/// A message id for the follow-up derived from the messages it covers, so a retried dispatch
/// is the same message to the engine.
fn follow_up_id(open: &[Open]) -> String {
    let h = hash(
        &open
            .iter()
            .map(|a| a.id.as_str())
            .collect::<Vec<_>>()
            .join(","),
    );
    format!(
        "{}-{}-{}-{}-{}",
        &h[..8],
        &h[8..12],
        &h[12..16],
        &h[16..20],
        &h[20..32]
    )
}

/// Nothing may answer for the user: no follow-up while a run waits on them or another runs.
fn may_follow_up(projection: &Value) -> bool {
    super::questions::pending(projection).next().is_none()
        && super::approvals::pending(projection).is_empty()
        && !projection["runs"]
            .as_array()
            .into_iter()
            .flatten()
            .any(super::turns::in_progress)
}

/// The user messages up to and including the one that started `run`, in thread order.
fn messages_upto(projection: &Value, run: &str) -> Vec<String> {
    let Some(start) = projection["runs"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|r| r["id"] == run)
        .and_then(|r| r["userMessageId"].as_str())
    else {
        return Vec::new();
    };
    let mut ids = Vec::new();
    for m in projection["messages"].as_array().into_iter().flatten() {
        if m["role"] == "user"
            && let Some(id) = m["id"].as_str()
        {
            ids.push(id.to_owned());
            if id == start {
                return ids;
            }
        }
    }
    Vec::new()
}

// ---- async glue ----

/// Split the message into asks in the background. Never blocks or fails the send.
pub(super) fn capture(
    s: &App,
    thread: &str,
    message: &str,
    text: &str,
) -> tokio::task::JoinHandle<()> {
    let (s, thread, message, text) = (
        s.clone(),
        thread.to_owned(),
        message.to_owned(),
        text.to_owned(),
    );
    let activity = s.idle.track();
    tokio::spawn(async move {
        let _activity = activity;
        if text.trim().is_empty() {
            return;
        }
        let today = jiff::Zoned::now().date().to_string();
        let prompt = extraction_prompt(&text, &today);
        // A cold engine is still probing its providers when the first message lands; wait for them.
        let mut reply = turns::toolless(&s, &prompt).await;
        for wait in RETRY_WAITS {
            if reply.is_ok() {
                break;
            }
            tokio::time::sleep(wait).await;
            reply = turns::toolless(&s, &prompt).await;
        }
        let reply = match reply {
            Ok(r) => r,
            Err(e) => return eprintln!("Arca asks: extraction skipped ({})", e.0),
        };
        let asks = parse_asks(&reply);
        let memory = s.memory.clone();
        let t = thread.clone();
        match tokio::task::spawn_blocking(move || memory.record_asks(&t, &message, &text, asks))
            .await
        {
            Ok(Ok(ids)) => {
                eprintln!("Arca asks: {} recorded", ids.len());
                if let Some(first) = ids.first() {
                    turns::desktop_event("refresh", &thread, &json!(first));
                }
            }
            _ => eprintln!("Arca asks: not recorded"),
        }
    })
}

/// The turn-end check. Judges the thread's open asks against the finished run and, once per
/// user message, sends the still-open ones back. Phone runs never get here.
pub(super) async fn after_run(
    s: App,
    thread: String,
    capture: tokio::task::JoinHandle<()>,
    reply: Value,
) {
    let _ = capture.await;
    let _activity = s.idle.track();
    let mut reply = reply;
    // At most two rounds: the run that ended, then the follow-up's own run (no further follow-up).
    for _ in 0..2 {
        let sent = {
            let _one = s.memory.asks.judging.lock().await;
            check(&s, &thread, &reply).await
        };
        let followed = match sent {
            Ok(Some((_turn, rpc, mut stream, mid))) => {
                turns::follow(&rpc, &mut stream, &thread, &mid, None, true, true, false).await
            }
            Ok(None) => return,
            Err(e) => Err(e),
        };
        match followed {
            Ok(next) if !next.is_null() => reply = next,
            Ok(_) => return,
            Err(e) => return eprintln!("Arca asks: check skipped ({})", e.0),
        }
    }
}

/// Judges the open asks of these messages against a reply and the work behind it, records the
/// verdicts, and returns the asks that are still open. `run` names the refresh this causes.
async fn judge(
    s: &App,
    thread: &str,
    messages: Vec<String>,
    reply: &str,
    work: &str,
    avoid: Option<&str>,
    run: &str,
) -> Result<Vec<Open>> {
    let memory = s.memory.clone();
    let t = thread.to_owned();
    let asks = tokio::task::spawn_blocking(move || memory.judgeable(&t, &messages))
        .await
        .map_err(|_| Failure("memory store failed"))?
        .map_err(brain_err)?;
    if asks.is_empty() {
        return Ok(vec![]);
    }
    let prompt = judge_prompt(&asks, reply, work);
    let answer = turns::toolless_avoiding(s, &prompt, avoid).await?;
    let Some(verdicts) = parse_verdicts(&answer, asks.len()) else {
        return Err(Failure("judge reply was not JSON"));
    };
    eprintln!("Arca asks: judged {:?}", verdicts);
    let memory = s.memory.clone();
    let open = tokio::task::spawn_blocking(move || memory.apply_verdicts(&asks, verdicts))
        .await
        .map_err(|_| Failure("memory store failed"))?
        .map_err(brain_err)?;
    turns::desktop_event("refresh", thread, &json!(run));
    Ok(open)
}

/// Work the main chat handed off ended: its report is what the asks of that message are judged by.
pub(super) async fn after_task(s: App, main: String, message: String, task: captain::Task) {
    let _activity = s.idle.track();
    let _one = s.memory.asks.judging.lock().await;
    let reply = task.summary.unwrap_or_default();
    let work = task.work.unwrap_or_default();
    let avoid = task.provider.as_deref();
    if let Err(e) = judge(&s, &main, vec![message], &reply, &work, avoid, "task").await {
        eprintln!("Arca asks: check skipped ({})", e.0);
    }
}

type Sent = (idle::Turn, T3Client, arca_t3::ThreadStream, String);

/// One check; returns the follow-up it sent, still running.
async fn check(s: &App, thread: &str, reply: &Value) -> Result<Option<Sent>> {
    let Some(run) = reply["runId"].as_str() else {
        return Ok(None);
    };
    let p = s.detail(thread).await?;
    let mut upto = messages_upto(&p, run);
    // The main chat hands work off: what a task is still doing is judged when that task ends, and
    // Arca comes back with the result by itself, so nothing is sent after the person here.
    let main = agent_loop::is_main(&s.state, thread);
    if main {
        upto.retain(|message| !agent_loop::working_on(&s.state, message));
    }
    let (mut said, mut work) = (
        reply["markdown"].as_str().unwrap_or("").to_owned(),
        work_summary(&p, run),
    );
    // Work can end before its asks have been read from the message. Then `after_task` found none.
    if main {
        for task in agent_loop::ended_work(&s.state, &upto) {
            said = format!("{said}\n\n{}", task.summary.unwrap_or_default());
            work = format!("{work}\n{}", task.work.unwrap_or_default());
        }
    }
    let avoid = p["thread"]["modelSelection"]["instanceId"].as_str();
    let open = judge(s, thread, upto, &said, &work, avoid, run).await?;
    // Read again: the user may have answered or sent something while the judge ran.
    if main || open.is_empty() || !may_follow_up(&s.detail(thread).await?) {
        return Ok(None);
    }
    let due = s.memory.claim_follow_up(open);
    if due.is_empty() {
        return Ok(None);
    }
    let turn = s.admit_turn()?;
    let (rpc, stream, mid) =
        turns::start_from_arca(s, thread, follow_up_text(&due), follow_up_id(&due)).await?;
    eprintln!("Arca asks: follow-up sent for {} asks", due.len());
    Ok(Some((turn, rpc, stream, mid)))
}

/// Fires the chat alert once for an open ask whose due date passed.
pub(super) fn watch_due(s: App) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let mut tick = tokio::time::interval(OVERDUE_CHECK);
        loop {
            tick.tick().await;
            let memory = s.memory.clone();
            if let Ok(Ok(due)) =
                tokio::task::spawn_blocking(move || memory.due_alerts(now_ms())).await
            {
                for (thread, id) in due {
                    turns::desktop_event("overdue", &thread, &json!(id));
                }
            }
        }
    })
}

// ---- routes ----

#[derive(Debug, PartialEq)]
pub(super) enum AskAction {
    Done,
    Drop,
    Edit(String),
}
pub(super) enum AskRefusal {
    Bad(&'static str),
    NotFound,
    Closed,
    Store(BrainError),
}
impl From<BrainError> for AskRefusal {
    fn from(e: BrainError) -> Self {
        Self::Store(e)
    }
}

/// The body of `POST /v3/chat/threads/{id}/asks/{askId}`, checked: an edit carries 1–300 characters.
pub(super) fn ask_action(body: &Value) -> std::result::Result<AskAction, AskRefusal> {
    match body["action"].as_str() {
        Some("done") => Ok(AskAction::Done),
        Some("drop") => Ok(AskAction::Drop),
        Some("edit") => {
            let text = body["text"].as_str().map(str::trim).unwrap_or_default();
            if text.is_empty() || text.chars().count() > MAX_TEXT {
                return Err(AskRefusal::Bad("an edit needs 1 to 300 characters"));
            }
            Ok(AskAction::Edit(clip(text, MAX_TEXT)))
        }
        _ => Err(AskRefusal::Bad("unknown action")),
    }
}

pub(super) async fn act(
    State(s): State<App>,
    Path((id, ask)): Path<(String, String)>,
    Json(body): Json<Value>,
) -> Response {
    let bad = |m: &'static str| {
        (
            StatusCode::BAD_REQUEST,
            Json(json!({"code":"badRequest","message":m})),
        )
            .into_response()
    };
    if briefing::is_reserved(&id) || !valid_thread_id(&id) || s.require_visible(&id).is_err() {
        return bad("unknown chat thread");
    }
    if uuid::Uuid::try_parse(&ask).is_err() {
        return bad("unknown ask");
    }
    let action = match ask_action(&body) {
        Ok(a) => a,
        Err(AskRefusal::Bad(m)) => return bad(m),
        Err(_) => return bad("invalid ask action"),
    };
    let memory = s.memory.clone();
    let thread = id.clone();
    let done = tokio::task::spawn_blocking(move || {
        memory.act_on_ask(&thread, &ask, &action)?;
        Ok::<_, AskRefusal>(memory.thread_asks(&thread)?)
    })
    .await;
    match done {
        Ok(Ok(asks)) => Json(json!({"asks": asks})).into_response(),
        Ok(Err(AskRefusal::NotFound)) => (
            StatusCode::NOT_FOUND,
            Json(json!({"code":"notFound","message":"no such ask"})),
        )
            .into_response(),
        Ok(Err(AskRefusal::Closed)) => (
            StatusCode::CONFLICT,
            Json(json!({"code":"conflict","message":"this ask is already closed"})),
        )
            .into_response(),
        Ok(Err(AskRefusal::Bad(m))) => bad(m),
        Ok(Err(AskRefusal::Store(e))) => brain_err(e).into_response(),
        Err(_) => Failure("memory store failed").into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use arca_brain::BrainStore;

    fn memory() -> Memory {
        Memory::with_store(
            BrainStore::open_in_memory().unwrap(),
            PathBuf::from("/nonexistent/memory-thread"),
        )
        .unwrap()
    }
    fn asks(json: &str) -> Vec<Ask> {
        parse_asks(json)
    }
    const TEXT: &str = "1) create a.txt 2) create b.txt";

    #[test]
    fn extraction_reads_good_json_ignores_junk_and_caps_at_eight() {
        let got = asks(
            r#"```json
{"asks":[{"action":"Create a.txt","doneWhen":"a.txt exists","due":null,"quote":"create a.txt"},
         {"action":"Create b.txt","doneWhen":"b.txt exists","due":"2026-12-05","quote":"create b.txt"}]}
```"#,
        );
        assert_eq!(got.len(), 2);
        assert_eq!(got[1].due.as_deref(), Some("2026-12-05"));
        assert!(asks("I could not find any asks.").is_empty());
        assert!(asks(r#"{"asks":"nope"}"#).is_empty());
        assert!(
            asks(r#"{"asks":[{"action":"  ","quote":"x"}]}"#).is_empty(),
            "an empty action is not an ask"
        );
        let many: Vec<Value> = (0..12)
            .map(|i| json!({"action": format!("Do {i}"), "quote": "x"}))
            .collect();
        let capped = asks(&json!({"asks": many}).to_string());
        assert_eq!(capped.len(), 8);
        assert_eq!(capped[7].action, "Do 7");
    }

    #[test]
    fn a_replayed_capture_never_duplicates_and_keeps_the_users_words() {
        let m = memory();
        let x = || {
            asks(
                r#"{"asks":[{"action":"Create a.txt","doneWhen":"a.txt exists","quote":"create a.txt"},
                                     {"action":"Create b.txt","doneWhen":"b.txt exists","quote":"invented words"}]}"#,
            )
        };
        let first = m.record_asks("t1", "m1", TEXT, x()).unwrap();
        let again = m.record_asks("t1", "m1", TEXT, x()).unwrap();
        assert_eq!(first, again);
        let rows = m.thread_asks("t1").unwrap();
        let rows = rows.as_array().unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0]["quote"], "create a.txt");
        assert_eq!(
            rows[1]["quote"], TEXT,
            "a quote not in the message falls back to the message"
        );
        assert_eq!(rows[0]["state"], "open");
        assert!(m.thread_asks("t2").unwrap().as_array().unwrap().is_empty());
        // Asks stay out of people's promises and out of the Biography.
        let index = m.index_json().unwrap();
        assert!(index["promises"].as_array().unwrap().is_empty());
        assert!(index["entries"].as_array().unwrap().is_empty());
        assert_eq!(m.open_asks().unwrap().as_array().unwrap().len(), 2);
        assert!(
            m.days_json(0, Some("UTC"), "en", None, 7).unwrap()["days"]
                .as_array()
                .unwrap()
                .is_empty()
        );
        assert!(
            m.record_asks("t1", "m2", "thanks!", Vec::new())
                .unwrap()
                .is_empty()
        );
    }

    #[test]
    fn judge_verdicts_line_up_with_asks_and_need_evidence() {
        let reply = r#"{"verdicts":[{"ask":2,"state":"deferred","reason":"needs a key"},{"ask":1,"state":"kept","evidence":"a.txt created"},
            {"ask":3,"state":"kept","evidence":""},{"ask":4,"state":"open","missing":"b.txt is missing"}]}"#;
        assert_eq!(
            parse_verdicts(reply, 5).unwrap(),
            vec![
                Judged::Kept("a.txt created".into()),
                Judged::Deferred("needs a key".into()),
                Judged::Open(None),
                Judged::Open(Some("b.txt is missing".into())),
                Judged::Open(None),
            ]
        );
        assert!(parse_verdicts("no idea", 2).is_none());
    }

    #[test]
    fn verdicts_close_kept_asks_and_only_one_follow_up_per_message() {
        let m = memory();
        m.record_asks("t1", "m1", TEXT, asks(r#"{"asks":[{"action":"Create a.txt","quote":"create a.txt"},{"action":"Create b.txt","quote":"create b.txt"},{"action":"Make c","quote":"1)"}]}"#)).unwrap();
        let open = m.judgeable("t1", &["m1".into()]).unwrap();
        assert_eq!(open.len(), 3);
        assert!(
            m.judgeable("t1", &["other".into()]).unwrap().is_empty(),
            "later messages wait for their own run"
        );
        let left = m
            .apply_verdicts(
                &open,
                vec![
                    Judged::Kept("a.txt exists".into()),
                    Judged::Open(Some("no b.txt".into())),
                    Judged::Deferred("blocked".into()),
                ],
            )
            .unwrap();
        assert_eq!(left.len(), 1);
        let rows = m.thread_asks("t1").unwrap();
        assert_eq!(rows[0]["state"], "kept");
        assert_eq!(rows[0]["evidence"], "a.txt exists");
        assert_eq!(rows[1]["state"], "open");
        assert_eq!(rows[1]["missing"], "no b.txt");
        assert_eq!(rows[2]["state"], "deferred");
        assert_eq!(rows[2]["reason"], "blocked");
        let due = m.claim_follow_up(left.clone());
        assert_eq!(due.len(), 1);
        let text = follow_up_text(&due);
        assert!(text.contains("> create b.txt"));
        assert!(text.starts_with("Some requests are not finished yet:"));
        assert!(
            m.claim_follow_up(left).is_empty(),
            "a second follow-up for the same message never goes out"
        );
        let korean = Open {
            id: "x".into(),
            message: "m".into(),
            action: "a".into(),
            done_when: String::new(),
            quote: "a.txt 만들어 줘".into(),
        };
        assert!(
            follow_up_text(&[korean])
                .starts_with("아직 안 끝난 요청이 있어요:\n\n> a.txt 만들어 줘\n\n끝냈으면")
        );
        assert_eq!(m.ask_score(now_ms()).unwrap(), (1, 0));
    }

    #[test]
    fn the_follow_up_setting_turns_follow_ups_off() {
        let m = memory();
        m.record_asks(
            "t1",
            "m1",
            TEXT,
            asks(r#"{"asks":[{"action":"Create a.txt","quote":"create a.txt"}]}"#),
        )
        .unwrap();
        m.asks.set_follow_up(false);
        let open = m.judgeable("t1", &["m1".into()]).unwrap();
        assert!(m.claim_follow_up(open.clone()).is_empty());
        m.asks.set_follow_up(true);
        assert_eq!(m.claim_follow_up(open).len(), 1);
    }

    #[test]
    fn no_follow_up_while_a_question_or_approval_waits_or_another_run_works() {
        let live = json!({"type":"live"});
        let idle = json!({"runs":[{"id":"r","status":"completed","userMessageId":"m1"}],"messages":[],"turnItems":[],"runtimeRequests":[]});
        assert!(may_follow_up(&idle));
        let approval = json!({"runs":[],"turnItems":[],"runtimeRequests":[{"id":"a","kind":"command","status":"pending","responseCapability":live}]});
        assert!(!may_follow_up(&approval));
        let question = json!({"runs":[],"turnItems":[{"type":"user_input_request","requestId":"q","questions":[{"id":"1"}]}],
            "runtimeRequests":[{"id":"q","kind":"user_input","status":"pending","responseCapability":live}]});
        assert!(!may_follow_up(&question));
        let busy =
            json!({"runs":[{"id":"r2","status":"running"}],"turnItems":[],"runtimeRequests":[]});
        assert!(!may_follow_up(&busy));
    }

    #[test]
    fn the_run_sees_only_messages_sent_up_to_its_own() {
        let p = json!({"runs":[{"id":"r1","userMessageId":"m2"}],"messages":[
            {"id":"m1","role":"user"},{"id":"x","role":"assistant"},{"id":"m2","role":"user"},{"id":"m3","role":"user"}]});
        assert_eq!(messages_upto(&p, "r1"), ["m1", "m2"]);
        assert!(messages_upto(&p, "gone").is_empty());
        let work = work_summary(
            &json!({"turnItems":[
            {"runId":"r1","type":"file_change","fileName":"a.txt"},
            {"runId":"r1","type":"command_execution","input":"cargo test","exitCode":0},
            {"runId":"r0","type":"file_change","fileName":"old.txt"}]}),
            "r1",
        );
        assert_eq!(
            work,
            "Changed files: a.txt\nCommands:\n- `cargo test` (exit 0)"
        );
    }

    #[test]
    fn user_actions_are_checked_and_drop_leaves_the_checklist() {
        assert_eq!(
            ask_action(&json!({"action":"done"})).ok(),
            Some(AskAction::Done)
        );
        assert_eq!(
            ask_action(&json!({"action":"edit","text":"  Create a.txt  "})).ok(),
            Some(AskAction::Edit("Create a.txt".into()))
        );
        for bad in [
            json!({"action":"edit","text":" "}),
            json!({"action":"edit","text":"x".repeat(301)}),
            json!({"action":"delete"}),
            json!({}),
        ] {
            assert!(matches!(ask_action(&bad), Err(AskRefusal::Bad(_))), "{bad}");
        }
        let m = memory();
        let ids = m.record_asks("t1", "m1", TEXT, asks(r#"{"asks":[{"action":"Create a.txt","quote":"create a.txt"},{"action":"Create b.txt","quote":"create b.txt"}]}"#)).unwrap();
        assert!(
            matches!(
                m.act_on_ask("t2", &ids[0], &AskAction::Done),
                Err(AskRefusal::NotFound)
            ),
            "an ask belongs to its thread"
        );
        m.act_on_ask(
            "t1",
            &ids[0],
            &AskAction::Edit("Create a.txt with a title".into()),
        )
        .ok()
        .unwrap();
        m.act_on_ask("t1", &ids[0], &AskAction::Done).ok().unwrap();
        assert!(matches!(
            m.act_on_ask("t1", &ids[0], &AskAction::Drop),
            Err(AskRefusal::Closed)
        ));
        m.act_on_ask("t1", &ids[1], &AskAction::Drop).ok().unwrap();
        let rows = m.thread_asks("t1").unwrap();
        assert_eq!(rows.as_array().unwrap().len(), 1);
        assert_eq!(rows[0]["action"], "Create a.txt with a title");
        assert_eq!(rows[0]["state"], "kept");
        assert!(m.open_asks().unwrap().as_array().unwrap().is_empty());
        assert_eq!(
            m.ask_score(now_ms()).unwrap(),
            (1, 0),
            "a drop is the user's call, not a miss"
        );
    }

    #[test]
    fn an_overdue_ask_alerts_once_and_counts_as_missed() {
        let m = memory();
        let ids = m.record_asks("t1", "m1", TEXT, asks(r#"{"asks":[{"action":"Create a.txt","quote":"create a.txt","due":"2020-01-01"},{"action":"Later","quote":"x","due":"2999-01-01"}]}"#)).unwrap();
        let now = now_ms();
        assert_eq!(
            m.due_alerts(now).unwrap(),
            vec![("t1".to_owned(), ids[0].clone())]
        );
        assert!(m.due_alerts(now).unwrap().is_empty());
        assert_eq!(m.ask_score(now).unwrap(), (0, 1));
        let open = m.open_asks().unwrap();
        assert_eq!(open[0]["id"], ids[0], "the earliest due comes first");
        assert_eq!(open[0]["overdue"], true);
        assert_eq!(open[1]["overdue"], false);
    }

    /// A failed or interrupted run ends `follow` with an error, and only a completed reply reaches
    /// the ask check (`turns::send`), so such a run never gets a follow-up; its asks stay open.
    #[tokio::test]
    async fn a_failed_run_never_reaches_the_ask_check() {
        use futures_util::{SinkExt, StreamExt};
        use tokio_tungstenite::tungstenite::Message;
        for ending in ["failed", "interrupted"] {
            let listener = tokio::net::TcpListener::bind(("127.0.0.1", 0))
                .await
                .unwrap();
            let url = format!("ws://{}", listener.local_addr().unwrap());
            let engine = tokio::spawn(async move {
                let (socket, _) = listener.accept().await.unwrap();
                let mut ws = tokio_tungstenite::accept_async(socket).await.unwrap();
                let request: Value =
                    serde_json::from_slice(&ws.next().await.unwrap().unwrap().into_data()).unwrap();
                let event = |i: usize, kind: &str, payload: Value| {
                    json!({"kind":"event","sequence":i,"event":{"id":format!("e{i}"),
                    "threadId":"chat","occurredAt":"2026-12-04T12:00:00Z","type":kind,"payload":payload}})
                };
                let values = vec![
                    event(
                        1,
                        "run.created",
                        json!({"id":"r","status":"running","userMessageId":"m"}),
                    ),
                    event(
                        2,
                        "message.updated",
                        json!({"runId":"r","role":"assistant","text":"half done"}),
                    ),
                    event(
                        3,
                        "run.updated",
                        json!({"id":"r","status":ending,"userMessageId":"m"}),
                    ),
                ];
                ws.send(Message::Text(
                    json!({"_tag":"Chunk","requestId":request["id"],"values":values})
                        .to_string()
                        .into(),
                ))
                .await
                .unwrap();
                let _ = ws.next().await;
            });
            let rpc = T3Client::connect(
                url.parse().unwrap(),
                arca_t3::T3Auth::Bearer("fixture".into()),
            )
            .await
            .unwrap();
            let mut stream = rpc
                .subscribe_thread(arca_t3::ThreadId::new("chat"), None, true)
                .await
                .unwrap();
            let ended =
                turns::follow(&rpc, &mut stream, "chat", "m", None, false, false, false).await;
            assert!(
                ended.is_err(),
                "{ending} must not look like a finished reply"
            );
            drop(stream);
            engine.abort();
        }
    }

    #[test]
    fn the_notebook_survives_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("asks.json");
        let book = Notebook::open(path.clone());
        book.set_follow_up(false);
        book.edit(|b| b.followed.insert("m1".into()));
        let again = Notebook::open(path);
        assert!(!again.follow_up_enabled());
        assert!(again.read(|b| b.followed.contains("m1")));
    }
}
