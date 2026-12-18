//! Local Brain evidence for briefings: genuinely open deadlines, the cached
//! yesterday diary, and interest-matched claims, read through the owner-bound
//! Brain store only. Every excerpt is the verbatim record text; publication
//! revalidation reads the same fields fresh (the fingerprint) so a promise that
//! completed or changed while the model ran cannot be published as-is.

use super::BriefingSettings;
use super::evidence::{BriefingSource, SourceChannel};
use super::schedule;
use arca_brain::{Promise, PromiseStatus, SourceSpan};
use serde_json::Value;

/// How far ahead a promise's due instant counts as a deadline candidate.
const DEADLINE_WINDOW_MS: i64 = 24 * 3_600_000;
const EXCERPT_CHARS: usize = 240;
const DIARY_CHARS: usize = 1_500;
const MAX_INTEREST_KEYWORDS: usize = 20;
const MAX_CLAIMS_PER_KEYWORD: usize = 3;

pub(super) struct DeadlineCandidate {
    pub(super) promise_id: String,
    pub(super) due_revision: String,
    pub(super) due_instant_ms: i64,
    pub(super) source: BriefingSource,
}

/// Due snapshot of one promise; any change to it invalidates prepared work.
fn due_revision(p: &Promise) -> String {
    schedule::due_revision_string(
        p.due_at,
        p.due_local_date.as_deref(),
        p.due_timezone.as_deref(),
    )
}

/// The instant a promise falls due, in epoch ms, or None when undated.
pub(in crate::desktop_chat) fn due_instant(p: &Promise) -> Option<i64> {
    if let Some(at) = p.due_at {
        return Some(at);
    }
    let date = p.due_local_date.as_deref()?;
    let tz = schedule::zone(p.due_timezone.as_deref().unwrap_or("UTC")).ok()?;
    schedule::local_date_end(date, &tz)
        .ok()
        .map(|z| z.timestamp().as_millisecond())
}

/// Open promises, or snoozed ones whose snooze already passed, with a due
/// instant inside the deadline window. Done, broken and undated promises are
/// never candidates; the real status fields decide, not a derived flag.
pub(super) fn deadline_candidates(
    memory: &super::brain::Memory,
    now_ms: i64,
) -> Result<Vec<DeadlineCandidate>, super::Failure> {
    let failed = |_| super::Failure("could not read the local brain");
    let promises = memory.store.list_promises(None).map_err(failed)?;
    let mut candidates = Vec::new();
    for p in promises {
        let open = matches!(p.status, PromiseStatus::Open)
            || (matches!(p.status, PromiseStatus::Snoozed)
                && p.snooze_until.is_some_and(|until| until <= now_ms));
        if !open {
            continue;
        }
        let Some(instant) = due_instant(&p) else {
            continue;
        };
        if instant < now_ms || instant > now_ms + DEADLINE_WINDOW_MS {
            continue;
        }
        candidates.push(DeadlineCandidate {
            promise_id: p.id.clone(),
            due_revision: due_revision(&p),
            due_instant_ms: instant,
            source: promise_source(memory, &p, now_ms)?,
        });
    }
    candidates.sort_by_key(|c| c.due_instant_ms);
    Ok(candidates)
}

/// Current status+due snapshot for the cited promise ids, fresh from the store.
/// Order matches the input so the runner can compare positionally.
pub(super) fn fingerprint(
    memory: &super::brain::Memory,
    promise_ids: &[String],
) -> Result<Vec<(String, String, String)>, super::Failure> {
    let failed = |_| super::Failure("could not read the local brain");
    let promises = memory.store.list_promises(None).map_err(failed)?;
    Ok(promise_ids
        .iter()
        .map(|id| {
            promises
                .iter()
                .find(|p| &p.id == id)
                .map(|p| (id.clone(), p.status.as_str().to_owned(), due_revision(p)))
                .unwrap_or_else(|| (id.clone(), "deleted".into(), "none".into()))
        })
        .collect())
}

/// The verbatim quote behind a promise, from its cited event span. Mirrors the
/// projection's source() extraction; the store, not the model, owns these facts.
fn promise_source(
    memory: &super::brain::Memory,
    p: &Promise,
    now_ms: i64,
) -> Result<BriefingSource, super::Failure> {
    let failed = |_| super::Failure("could not read the local brain");
    let event = memory.store.get_event(&p.source_event_id).map_err(failed)?;
    let body = memory
        .store
        .event_text(&p.source_event_id)
        .map_err(failed)?
        .unwrap_or_default();
    let quote = match &p.source_span {
        SourceSpan::Text {
            start_byte,
            end_byte,
        } => body
            .get(*start_byte as usize..*end_byte as usize)
            .unwrap_or_default()
            .to_owned(),
        _ => head(&body, 160),
    };
    let quote = quote.trim().to_owned();
    if quote.is_empty() {
        return Err(super::Failure("promise evidence is unreadable"));
    }
    let title = event
        .source_ref
        .get("title")
        .and_then(Value::as_str)
        .filter(|t| !t.trim().is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| "Commitment".into());
    Ok(BriefingSource {
        id: format!("promise:{}", p.id),
        kind: SourceChannel::Promise,
        title: clip(&title, 80),
        excerpt: clip(&quote, EXCERPT_CHARS),
        url: None,
        fetched_at: schedule::iso(now_ms),
        record_id: Some(p.id.clone()),
    })
}

/// The cached yesterday summary, when the day diary was already generated. A
/// briefing never triggers diary generation itself.
fn diary_source(
    memory: &super::brain::Memory,
    settings: &BriefingSettings,
    today: &str,
    now_ms: i64,
) -> Result<Option<BriefingSource>, super::Failure> {
    let days = memory
        .days_json(
            0,
            Some(&settings.timezone),
            settings.language.as_str(),
            Some(today),
            2,
        )
        .map_err(|_| super::Failure("could not read the local brain"))?;
    let Some(day) = days
        .get("days")
        .and_then(Value::as_array)
        .and_then(|d| d.first())
    else {
        return Ok(None);
    };
    let summary = day
        .get("summary")
        .and_then(Value::as_str)
        .filter(|s| !s.trim().is_empty())
        .map(str::to_owned);
    let Some(summary) = summary else {
        return Ok(None);
    };
    Ok(Some(BriefingSource {
        id: "memory:yesterday".into(),
        kind: SourceChannel::Memory,
        title: "Yesterday".into(),
        excerpt: clip(&summary, DIARY_CHARS),
        url: None,
        fetched_at: schedule::iso(now_ms),
        record_id: day.get("day").and_then(Value::as_str).map(str::to_owned),
    }))
}

/// Claims matching the saved interest keywords (note and preference predicates
/// only), newest first, deduplicated across keywords.
fn interest_sources(
    memory: &super::brain::Memory,
    settings: &BriefingSettings,
    now_ms: i64,
) -> Result<Vec<BriefingSource>, super::Failure> {
    let keywords = interest_keywords(&settings.interests);
    let mut sources = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for keyword in keywords {
        let claims = memory
            .store
            .search_claims(&keyword)
            .map_err(|_| super::Failure("could not read the local brain"))?;
        let mut taken = 0;
        for claim in claims {
            if !matches!(
                claim.predicate,
                arca_brain::ClaimPredicate::Note | arca_brain::ClaimPredicate::Preference
            ) || !seen.insert(claim.id.clone())
                || taken >= MAX_CLAIMS_PER_KEYWORD
            {
                continue;
            }
            let text = claim_text(memory, &claim);
            if text.trim().is_empty() {
                continue;
            }
            taken += 1;
            sources.push(BriefingSource {
                id: format!("memory:claim:{}", claim.id),
                kind: SourceChannel::Memory,
                title: clip(&keyword, 80),
                excerpt: clip(&text, EXCERPT_CHARS),
                url: None,
                fetched_at: schedule::iso(now_ms),
                record_id: Some(claim.id.clone()),
            });
        }
    }
    Ok(sources)
}

fn claim_text(memory: &super::brain::Memory, claim: &arca_brain::Claim) -> String {
    match (&claim.object_entity_id, &claim.value) {
        (Some(id), _) => memory
            .store
            .get_entity(id)
            .map(|e| e.display_name)
            .unwrap_or_default(),
        (None, Some(Value::String(s))) => s.clone(),
        (None, Some(v)) => v
            .get("text")
            .and_then(Value::as_str)
            .map(str::to_owned)
            .unwrap_or_else(|| v.to_string()),
        (None, None) => String::new(),
    }
}

pub(super) fn interest_keywords(interests: &str) -> Vec<String> {
    let mut keywords: Vec<String> = interests
        .split([',', '\n', ';'])
        .flat_map(|part| part.split_whitespace())
        .map(str::trim)
        .filter(|k| !k.is_empty() && k.chars().count() <= 40)
        .map(str::to_owned)
        .collect();
    keywords.dedup();
    keywords.truncate(MAX_INTEREST_KEYWORDS);
    keywords
}

/// Local evidence for one briefing: deadline promises, the cached diary and
/// interest claims, merged with whatever external evidence the caller adds.
pub(super) fn briefing_sources(
    memory: &super::brain::Memory,
    settings: &BriefingSettings,
    now_ms: i64,
    deadlines_only: bool,
) -> Result<(Vec<BriefingSource>, Vec<DeadlineCandidate>), super::Failure> {
    let tz = schedule::zone(&settings.timezone)
        .map_err(|_| super::Failure("invalid briefing timezone"))?;
    let today = schedule::local_date_string(
        &schedule::local_now(now_ms, &tz).map_err(|_| super::Failure("invalid clock reading"))?,
    );
    let candidates = deadline_candidates(memory, now_ms)?;
    let mut sources: Vec<BriefingSource> = candidates.iter().map(|c| c.source.clone()).collect();
    if !deadlines_only {
        if let Some(diary) = diary_source(memory, settings, &today, now_ms)? {
            sources.push(diary);
        }
        sources.extend(interest_sources(memory, settings, now_ms)?);
    }
    Ok((sources, candidates))
}

fn head(text: &str, chars: usize) -> String {
    text.chars().take(chars).collect()
}

fn clip(text: &str, chars: usize) -> String {
    let mut out = head(text, chars);
    if out.chars().count() < text.chars().count() {
        out.push('…');
    }
    out.trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use arca_brain::{
        BrainStore, Commit, DueSpec, EventChannel, EventTrust, NewEvent, NewPromise, SourceSpan,
    };
    use tempfile::tempdir;

    fn hash(text: &str) -> String {
        use sha2_11::{Digest, Sha256};
        Sha256::digest(text.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect()
    }

    /// The promisor and beneficiary entities the promise ledger requires.
    fn seed_people(store: &BrainStore) -> (String, String) {
        let me = store
            .create_entity(
                &Commit::new("briefing-tests", "seed-me", hash("seed-me")),
                arca_brain::EntityKind::Person,
                "Me",
            )
            .unwrap()
            .value
            .id;
        let them = store
            .create_entity(
                &Commit::new("briefing-tests", "seed-them", hash("seed-them")),
                arca_brain::EntityKind::Person,
                "Them",
            )
            .unwrap()
            .value
            .id;
        (me, them)
    }

    /// One chat event carrying `text`, then promises extracted from it.
    fn seed(
        store: &BrainStore,
        text: &str,
        promises: &[(String, Option<DueSpec>, String)],
    ) -> String {
        let (me, them) = seed_people(store);
        let commit = Commit::new("briefing-tests", "cmd-1", hash(text));
        let event = store
            .record_event(
                &commit,
                NewEvent {
                    channel: EventChannel::T3,
                    source_account: "local".into(),
                    source_object: "thread".into(),
                    source_revision: "1".into(),
                    segment_key: "body".into(),
                    thread_key: Some("thread".into()),
                    occurred_at: 1_796_112_000_000,
                    trust: EventTrust::Direct,
                    source_ref: serde_json::json!({"title": "Planning chat", "threadId": "thread"}),
                    content_hash: hash(text),
                },
            )
            .unwrap()
            .value;
        store
            .add_search_doc(
                &Commit::new("briefing-tests", "cmd-1-text", hash(&format!("{text}-doc"))),
                arca_brain::NewSearchDoc {
                    event_id: event.id.clone(),
                    span_key: "body".into(),
                    normalized_text: text.into(),
                },
            )
            .unwrap();
        for (command, due, action) in promises {
            let commit = Commit::new(
                "briefing-tests",
                command,
                hash(&format!("{command}{action}")),
            );
            let start = text.find(action).map(|i| i as i64).unwrap_or(0);
            store
                .add_promise(
                    &commit,
                    NewPromise {
                        commitment_key: format!("key-{command}"),
                        promisor_id: me.clone(),
                        beneficiary_id: them.clone(),
                        action: action.clone(),
                        source_event_id: event.id.clone(),
                        source_span: SourceSpan::Text {
                            start_byte: start,
                            end_byte: start + action.len() as i64,
                        },
                        due: due.clone(),
                    },
                    None,
                )
                .unwrap();
        }
        event.id
    }

    fn raw_promise(
        store: &BrainStore,
        event: &str,
        key: &str,
        due: Option<DueSpec>,
    ) -> arca_brain::Promise {
        let (me, them) = seed_people(store);
        let text = format!("Remember to {ACTION}.");
        let commit = Commit::new("briefing-tests", key, hash(key));
        let start = text.find(ACTION).unwrap() as i64;
        store
            .add_promise(
                &commit,
                NewPromise {
                    commitment_key: format!("commitment-{key}"),
                    promisor_id: me,
                    beneficiary_id: them,
                    action: ACTION.into(),
                    source_event_id: event.to_string(),
                    source_span: SourceSpan::Text {
                        start_byte: start,
                        end_byte: start + ACTION.len() as i64,
                    },
                    due,
                },
                None,
            )
            .unwrap()
            .value
    }

    fn memory() -> (tempfile::TempDir, crate::desktop_chat::brain::Memory) {
        let dir = tempdir().unwrap();
        let store = BrainStore::open(&dir.path().join("brain.sqlite3")).unwrap();
        let memory =
            crate::desktop_chat::brain::Memory::with_store(store, dir.path().join("memory-thread"))
                .expect("memory");
        (dir, memory)
    }

    fn now() -> i64 {
        // 2026-12-01 08:00Z.
        1_796_112_000_000
    }

    const ACTION: &str = "send the report tomorrow";

    #[test]
    fn open_promises_inside_the_window_are_candidates_with_verbatim_quotes() {
        let (_dir, memory) = memory();
        let text = format!("Please remember to {ACTION} before Friday.");
        seed(
            &memory.store,
            &text,
            &[(
                "c1".into(),
                Some(DueSpec::At(now() + 3_600_000)),
                ACTION.into(),
            )],
        );
        let candidates = deadline_candidates(&memory, now()).unwrap();
        assert_eq!(candidates.len(), 1);
        assert!(candidates[0].due_revision.starts_with("at:"));
        assert_eq!(candidates[0].source.excerpt, ACTION);
        assert_eq!(
            candidates[0].source.record_id.as_deref(),
            Some(candidates[0].promise_id.as_str())
        );
        assert_eq!(candidates[0].source.url, None);
        assert_eq!(
            candidates[0].source.id,
            format!("promise:{}", candidates[0].promise_id)
        );
    }

    #[test]
    fn done_undated_and_out_of_window_promises_are_never_candidates() {
        let (_dir, memory) = memory();
        let text = format!("Remember to {ACTION}.");
        let event = seed(&memory.store, &text, &[]);
        let done = raw_promise(
            &memory.store,
            &event,
            "p-done",
            Some(DueSpec::At(now() + 3_600_000)),
        );
        memory
            .store
            .set_promise_state(
                &Commit::new("briefing-tests", "p-done-close", hash("p-done-close")),
                &done.id,
                done.seq,
                arca_brain::PromiseState::Done {
                    evidence: arca_brain::Citation {
                        event_id: event.clone(),
                        span: SourceSpan::Record,
                    },
                },
            )
            .unwrap();
        raw_promise(&memory.store, &event, "p-undated", None);
        raw_promise(
            &memory.store,
            &event,
            "p-far",
            Some(DueSpec::At(now() + 25 * 3_600_000)),
        );
        raw_promise(
            &memory.store,
            &event,
            "p-past",
            Some(DueSpec::At(now() - 3_600_000)),
        );
        assert!(deadline_candidates(&memory, now()).unwrap().is_empty());
    }

    #[test]
    fn expired_snoozes_are_candidates_active_ones_are_not() {
        let (_dir, memory) = memory();
        let text = format!("Remember to {ACTION}.");
        let event = seed(&memory.store, &text, &[]);
        let expired = raw_promise(
            &memory.store,
            &event,
            "s1",
            Some(DueSpec::At(now() + 3_600_000)),
        );
        memory
            .store
            .set_promise_state(
                &Commit::new("briefing-tests", "s1-snooze", hash("s1-snooze")),
                &expired.id,
                expired.seq,
                arca_brain::PromiseState::Snoozed { until: now() - 1 },
            )
            .unwrap();
        let active = raw_promise(
            &memory.store,
            &event,
            "s2",
            Some(DueSpec::At(now() + 3_600_000)),
        );
        memory
            .store
            .set_promise_state(
                &Commit::new("briefing-tests", "s2-snooze", hash("s2-snooze")),
                &active.id,
                active.seq,
                arca_brain::PromiseState::Snoozed {
                    until: now() + 3_600_000,
                },
            )
            .unwrap();
        let candidates = deadline_candidates(&memory, now()).unwrap();
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].promise_id, expired.id);
    }

    #[test]
    fn a_discarded_todo_never_becomes_a_deadline_candidate() {
        let (_dir, memory) = memory();
        let text = format!("Remember to {ACTION}.");
        let event = seed(&memory.store, &text, &[]);
        let promise = raw_promise(
            &memory.store,
            &event,
            "d1",
            Some(DueSpec::At(now() + 3_600_000)),
        );
        memory
            .store
            .discard_promise(
                &Commit::new("briefing-tests", "d1-discard", hash("d1-discard")),
                &promise.id,
                promise.seq,
            )
            .unwrap();
        assert!(deadline_candidates(&memory, now()).unwrap().is_empty());
    }

    #[test]
    fn local_date_promises_are_due_at_the_end_of_their_own_day() {
        let (_dir, memory) = memory();
        let text = format!("Remember to {ACTION}.");
        seed(
            &memory.store,
            &text,
            &[(
                "c1".into(),
                Some(DueSpec::LocalDate {
                    date: "2026-12-01".into(),
                    timezone: "Asia/Seoul".into(),
                }),
                ACTION.into(),
            )],
        );
        // 08:00Z is 17:00 in Seoul on the due date: same local day, still ahead.
        let candidates = deadline_candidates(&memory, now()).unwrap();
        assert_eq!(candidates.len(), 1);
        assert_eq!(candidates[0].due_revision, "date:2026-12-01:Asia/Seoul");
        // The due instant is that day's end in the promise's zone.
        assert!(candidates[0].due_instant_ms > now());
    }

    #[test]
    fn fingerprint_tracks_status_and_due_changes() {
        let (_dir, memory) = memory();
        let text = format!("Remember to {ACTION}.");
        let event = seed(&memory.store, &text, &[]);
        let promise = raw_promise(
            &memory.store,
            &event,
            "f1",
            Some(DueSpec::At(now() + 3_600_000)),
        );
        let id = promise.id.clone();
        let ids = vec![id.clone(), "missing".into()];
        let before = fingerprint(&memory, &ids).unwrap();
        assert_eq!(before[0].1, "open");
        assert_eq!(before[1].1, "deleted");
        memory
            .store
            .set_promise_due(
                &Commit::new("briefing-tests", "f2", hash("f2")),
                &id,
                promise.seq,
                Some(DueSpec::At(now() + 2 * 3_600_000)),
            )
            .unwrap();
        let after = fingerprint(&memory, &ids).unwrap();
        assert_ne!(before[0].2, after[0].2);
    }

    #[test]
    fn diary_and_interests_only_add_when_present() {
        let (_dir, memory) = memory();
        let text = format!("Remember to {ACTION}.");
        seed(&memory.store, &text, &[]);
        let settings = BriefingSettings {
            interests: "rust, tokio".into(),
            ..Default::default()
        };
        let tz = schedule::zone("UTC").unwrap();
        let today = schedule::local_date_string(&schedule::local_now(now(), &tz).unwrap());
        let (sources, candidates) = briefing_sources(&memory, &settings, now(), false).unwrap();
        assert!(candidates.is_empty());
        // No diary file, no matching claims: only the (empty) candidate set.
        assert!(sources.is_empty());
        assert_eq!(
            interest_keywords("rust, tokio  김민준\nmachine learning"),
            vec![
                "rust".to_string(),
                "tokio".to_string(),
                "김민준".to_string(),
                "machine".to_string(),
                "learning".to_string()
            ]
        );
        let _ = today;
    }

    #[test]
    fn quotes_beyond_the_excerpt_are_clipped_with_an_ellipsis() {
        let long = "x".repeat(500);
        assert_eq!(
            clip(&long, EXCERPT_CHARS).chars().count(),
            EXCERPT_CHARS + 1
        );
        assert!(clip(&long, EXCERPT_CHARS).ends_with('…'));
        assert_eq!(clip(&long, EXCERPT_CHARS), head(&long, EXCERPT_CHARS) + "…");
    }
}
