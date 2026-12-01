//! The briefing job runner: one background loop, injected clock/model/sources, durable
//! attempt accounting, and the collect -> generate -> validate -> publish chain. Model
//! calls are reserved durably before they happen (crash-safe, at most two per prepared
//! revision), deferrals preserve the budget, and publication happens only through the
//! store's single transaction that re-checks settings, quiet hours and record
//! fingerprints.

use super::evidence::{EvidenceError, WeatherLocation};
use super::records;
use super::schedule::{self, CATCH_UP_HOURS};
use super::store;
use super::store::{
    JobInsert, JobRow, MAX_COLLECT_ATTEMPTS, MAX_MODEL_CALLS, PublishAbort, PublishApproval,
    PublishOutcome, RunKind, RunStatus, Store,
};
use serde_json::json;
use std::sync::Mutex;
use uuid::Uuid;

/// Fixed namespace for deterministic briefing job and message ids, derived per
/// owner so two profiles never share ids.
const NAMESPACE: Uuid = Uuid::from_u128(0x61726361_62726965_66696e67_00000001);

fn derived_id(owner: &str, purpose: &str, key: &str) -> String {
    Uuid::new_v5(
        &NAMESPACE,
        format!("{purpose}\u{1}{owner}\u{1}{key}").as_bytes(),
    )
    .to_string()
}

pub(crate) fn message_id(owner: &str, slot_key: &str) -> String {
    derived_id(owner, "message", slot_key)
}

pub(crate) fn manual_job_id(owner: &str, command_id: &str) -> String {
    job_id(owner, &format!("manual:{command_id}"))
}

/// Content fingerprint of one source: what was said (id + excerpt), never when
/// it was fetched, so unchanged recommendations stay suppressed across days and
/// changed content re-arms automatically.
fn content_fingerprint(source: &super::evidence::BriefingSource) -> String {
    use sha2_11::{Digest, Sha256};
    let material = format!("{:?}\u{1}{}\u{1}{}", source.kind, source.id, source.excerpt);
    Sha256::digest(material.as_bytes())
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

pub(crate) fn job_id(owner: &str, slot_key: &str) -> String {
    derived_id(owner, "job", slot_key)
}

/// One subscription-only toolless model call. Errors carry stable reason ids,
/// never raw provider output.
#[async_trait::async_trait]
pub(crate) trait Model: Send + Sync {
    async fn generate(&self, prompt: String) -> Result<String, String>;
}

/// The approved public-source boundary: weather plus feed/page collection and the
/// location lookup, all injected so tests never touch the network.
#[async_trait::async_trait]
pub(crate) trait SourceFetch: Send + Sync {
    async fn collect(
        &self,
        sources: &[super::evidence::ApprovedSource],
        weather: Option<&WeatherLocation>,
        now_ms: i64,
    ) -> super::evidence::ExternalEvidence;
    async fn geocode(&self, query: &str) -> Result<Vec<WeatherLocation>, String>;
}

/// The id-only stdout event the Electron parent turns into a localized,
/// content-free notification or a view refresh. `notify` gates only the OS
/// alert and badge; the event itself is always emitted after a durable commit
/// so an open Briefings view stays current.
pub(crate) trait Notifier: Send + Sync {
    fn briefing_ready(&self, message_id: &str, notify: bool);
    /// A history clear: refresh-only, never an alert.
    fn history_cleared(&self, event_id: &str);
}

/// Stable id for the refresh event of one history clear.
pub(crate) fn clear_event_id(owner: &str, revision: i64, now_ms: i64) -> String {
    derived_id(owner, "clear", &format!("{revision}\u{1}{now_ms}"))
}

pub(crate) struct EngineModel(Mutex<Option<super::App>>);

impl EngineModel {
    pub(super) fn new(app: super::App) -> Self {
        Self(Mutex::new(Some(app)))
    }
    pub(super) fn detached() -> Self {
        Self(Mutex::new(None))
    }
}

#[async_trait::async_trait]
impl Model for EngineModel {
    async fn generate(&self, prompt: String) -> Result<String, String> {
        let app = self.0.lock().expect("briefing model app").clone();
        let Some(app) = app else {
            return Err("provider-unavailable".into());
        };
        match super::super::turns::toolless(&app, &prompt).await {
            Ok(text) => Ok(text),
            Err(e) => Err(model_reason(e.0)),
        }
    }
}

/// Stable reason ids for the known toolless failures; anything else stays generic.
fn model_reason(message: &str) -> String {
    match message {
        "restarting to update" => "update-reserved",
        "this engine cannot run memory jobs with all tools disabled" => "toolless-unsupported",
        "empty subscription reply" => "empty-reply",
        "Select a signed-in subscription provider for this turn"
        | "no matching ready provider and model" => "no-provider",
        _ => "provider-unavailable",
    }
    .to_owned()
}

pub(crate) struct EngineSources;

#[async_trait::async_trait]
impl SourceFetch for EngineSources {
    async fn collect(
        &self,
        sources: &[super::evidence::ApprovedSource],
        weather: Option<&WeatherLocation>,
        now_ms: i64,
    ) -> super::evidence::ExternalEvidence {
        super::evidence::collect_external(sources, weather, now_ms).await
    }
    async fn geocode(&self, query: &str) -> Result<Vec<WeatherLocation>, String> {
        super::evidence::geocode(query)
            .await
            .map_err(|e| e.to_string())
    }
}

pub(crate) struct StdoutNotifier;

impl Notifier for StdoutNotifier {
    fn briefing_ready(&self, message_id: &str, notify: bool) {
        println!(
            "chat-event {}",
            json!({"kind":"briefing","thread":super::RESERVED_THREAD,"id":message_id,"notify":notify})
        );
    }
    fn history_cleared(&self, event_id: &str) {
        println!(
            "chat-event {}",
            json!({"kind":"briefing","thread":super::RESERVED_THREAD,"id":event_id,"notify":false})
        );
    }
}

/// The scheduler's one pass: settle crashed work, create today's slots, then run
/// every ready job. Failures are logged and never panic the loop.
pub(crate) async fn run_once(b: &super::BriefingApp) {
    let now = b.clock().now_ms();
    let recovered = b
        .store
        .lock()
        .ok()
        .and_then(|mut s| s.recover_inflight(now).ok())
        .is_some();
    if !recovered {
        eprintln!("Arca briefings: store unavailable");
        return;
    }
    let Some((revision, settings)) = settings_of(b, now) else {
        return;
    };
    if settings.enabled && settings.consent_to_model_processing {
        ensure_slots(b, now, revision, &settings);
    }
    let jobs = b
        .store
        .lock()
        .ok()
        .and_then(|s| s.ready_jobs(now).ok())
        .unwrap_or_default();
    for job in jobs {
        run_job(b, job).await;
    }
}

pub(crate) fn settings_of(
    b: &super::BriefingApp,
    now: i64,
) -> Option<(i64, super::BriefingSettings)> {
    b.store
        .lock()
        .ok()?
        .read_settings(now)
        .map_err(|e| eprintln!("Arca briefings: {}", e.0))
        .ok()
}

/// Create today's morning and deadline slots when the clock is inside their
/// eligibility window. Slots only exist inside [due, due + catch-up): past days
/// leave no backlog, and a slot suppressed by a settings change restarts once
/// under the new revision while its window is still open.
fn ensure_slots(
    b: &super::BriefingApp,
    now: i64,
    revision: i64,
    settings: &super::BriefingSettings,
) {
    let Ok(tz) = schedule::zone(&settings.timezone) else {
        return;
    };
    let Ok(local) = schedule::local_now(now, &tz) else {
        return;
    };
    let date = schedule::local_date_string(&local);
    let (Ok(morning_time), Ok(quiet_start), Ok(quiet_end)) = (
        schedule::parse_hh_mm(&settings.morning_time),
        schedule::parse_hh_mm(&settings.quiet_start),
        schedule::parse_hh_mm(&settings.quiet_end),
    ) else {
        return;
    };
    let due = schedule::at_local(local.date(), morning_time, &tz)
        .ok()
        .and_then(|due| schedule::push_out_of_quiet(due, quiet_start, quiet_end).ok())
        .map(|z| z.timestamp().as_millisecond());
    let Some(due) = due else { return };
    let window_open = now >= due && now < due + CATCH_UP_HOURS * 3_600_000;
    let Ok(mut store) = b.store.lock() else {
        return;
    };
    if window_open {
        reactivate_or_create(
            &mut store,
            JobInsert {
                id: &job_id(&b.owner, &format!("morning-{date}")),
                slot: Some(&format!("morning-{date}")),
                command_id: None,
                kind: RunKind::Morning,
                settings_revision: revision,
                scheduled_for: due,
                now,
            },
        );
    }
    if !settings.deadline_nudges {
        return;
    }
    let nudge_slot = format!("nudge-{date}");
    if store.job_by_slot(&nudge_slot).ok().flatten().is_some() {
        return;
    }
    let candidates = records::deadline_candidates(&b.memory, now).unwrap_or_default();
    let fresh = candidates
        .into_iter()
        .filter(|c| {
            !store
                .dedup_seen(&c.promise_id, &c.due_revision)
                .unwrap_or(true)
        })
        .count();
    if fresh == 0 {
        return;
    }
    let _ = store.insert_job(JobInsert {
        id: &job_id(&b.owner, &nudge_slot),
        slot: Some(&nudge_slot),
        command_id: None,
        kind: RunKind::Deadline,
        settings_revision: revision,
        scheduled_for: now,
        now,
    });
}

/// Re-create a slot job suppressed by an earlier settings revision under the
/// current revision. Delivered, failed and other suppressed slots never come back.
fn reactivate_or_create(store: &mut Store, job: JobInsert<'_>) {
    let slot = job.slot.unwrap_or_default();
    let restartable = store
        .job_by_slot(slot)
        .ok()
        .flatten()
        .map(|row| {
            row.status == RunStatus::Suppressed
                && row.reason.as_deref() == Some("settings-changed")
                && row.settings_revision != job.settings_revision
        })
        .unwrap_or(false);
    match store.job_by_slot(slot).ok().flatten() {
        None => {
            let _ = store.insert_job(job);
        }
        Some(row) if restartable => {
            let _ = store.restart_suppressed(
                &row.id,
                job.settings_revision,
                job.scheduled_for,
                job.now,
            );
        }
        Some(_) => {}
    }
}

/// Execute one queued job: cheap deferrals first, then collect, generate with the
/// durable two-call budget, validate, and publish atomically.
async fn run_job(b: &super::BriefingApp, mut job: JobRow) {
    let now = b.clock().now_ms();
    let Some((revision, settings)) = settings_of(b, now) else {
        return;
    };
    let mark = |status: RunStatus, reason: Option<&str>| -> bool {
        b.store
            .lock()
            .ok()
            .and_then(|mut s| {
                s.mark_status(&job.id, status, reason, b.clock().now_ms())
                    .ok()
            })
            .is_some()
    };
    // Work prepared under a superseded revision is invalid. A queued manual
    // request has not prepared anything yet, so it adopts the current revision;
    // scheduled slots suppress and are re-created from the current settings.
    if revision != job.settings_revision {
        if job.kind == RunKind::Manual {
            let adopted = b
                .store
                .lock()
                .ok()
                .and_then(|mut s| s.adopt_revision(&job.id, revision, now).ok())
                .is_some();
            if !adopted {
                return;
            }
            job.settings_revision = revision;
        } else {
            mark(RunStatus::Suppressed, Some("settings-changed"));
            return;
        }
    }
    if !settings.enabled || !settings.consent_to_model_processing {
        mark(RunStatus::Suppressed, Some("disabled"));
        return;
    }
    if store::quiet_now(&settings, now).unwrap_or(false) {
        mark(RunStatus::Queued, Some("quiet-hours"));
        return;
    }
    // Update admission: hold the read guard across the whole chain so an engine
    // update cannot start mid-generation. Refused admission defers without cost.
    let admission = match b.app() {
        Some(app) => match app.admit_turn() {
            Ok(guard) => Some(guard),
            Err(_) => {
                mark(RunStatus::Queued, Some("update-reserved"));
                return;
            }
        },
        None => None,
    };
    if active_chat(b).await {
        mark(RunStatus::Queued, Some("busy"));
        return;
    }
    // The admission guard is held for the whole chain below.
    let _admission = admission;
    // A deadline slot re-checks its ledger at pickup: the morning brief that
    // delivered earlier in this same pass already covered these candidates.
    if job.kind == RunKind::Deadline {
        let covered = {
            let candidates = match records::deadline_candidates(&b.memory, now) {
                Ok(c) => c,
                Err(_) => return,
            };
            let Ok(store) = b.store.lock() else {
                return;
            };
            candidates.into_iter().all(|c| {
                store
                    .dedup_seen(&c.promise_id, &c.due_revision)
                    .unwrap_or(true)
            })
        };
        if covered {
            mark(RunStatus::Suppressed, Some("no-eligible"));
            return;
        }
    }
    // Collection, with its own bounded budget.
    let collect_index = b
        .store
        .lock()
        .ok()
        .and_then(|mut s| s.bump_collect(&job.id, now).ok());
    let Some(collect_index) = collect_index else {
        return;
    };
    if collect_index > MAX_COLLECT_ATTEMPTS {
        mark(RunStatus::Suppressed, Some("collection-exhausted"));
        return;
    }
    mark(RunStatus::Collecting, None);
    let collected =
        records::briefing_sources(&b.memory, &settings, now, job.kind == RunKind::Deadline);
    let Ok((mut sources, candidates)) = collected else {
        collect_failed(b, &job, "brain-unreadable");
        return;
    };
    // The actionable-record snapshot taken now is what publication compares
    // against inside its transaction.
    let candidate_ids: Vec<String> = candidates.iter().map(|c| c.promise_id.clone()).collect();
    let expected = records::fingerprint(&b.memory, &candidate_ids).unwrap_or_default();
    let external = b
        .sources()
        .collect(&settings.sources, settings.weather.as_ref(), now)
        .await;
    let failures = external.failures.clone();
    sources.extend(external.sources);
    // Automatic slots skip recommendations they already delivered unchanged.
    // Weather stays (its date relevance is the point), promises keep their own
    // due-revision ledger, and explicit manual runs may repeat on purpose.
    let mut dropped_as_delivered = 0usize;
    if job.kind != RunKind::Manual {
        let candidates: Vec<String> = sources
            .iter()
            .filter(|s| {
                matches!(
                    s.kind,
                    super::evidence::SourceChannel::Web | super::evidence::SourceChannel::Memory
                )
            })
            .map(content_fingerprint)
            .collect();
        let seen = b
            .store
            .lock()
            .ok()
            .and_then(|s| s.content_seen(&candidates).ok())
            .unwrap_or_default();
        if !seen.is_empty() {
            sources.retain(|s| {
                let repeat = matches!(
                    s.kind,
                    super::evidence::SourceChannel::Web | super::evidence::SourceChannel::Memory
                ) && seen.contains(&content_fingerprint(s));
                if repeat {
                    dropped_as_delivered += 1;
                }
                !repeat
            });
        }
    }
    if sources.is_empty() {
        if !failures.is_empty() {
            collect_failed(b, &job, &failures[0]);
        } else if dropped_as_delivered > 0 {
            // Everything fresh was already delivered; no filler, no replay.
            mark(RunStatus::Suppressed, Some("already-delivered"));
        } else {
            // Nothing local is due, no diary, no interests, no approved sources:
            // genuinely nothing to say, and retries cannot change that.
            let reason = if job.kind == RunKind::Deadline {
                "no-eligible"
            } else {
                "no-content"
            };
            mark(RunStatus::Suppressed, Some(reason));
        }
        return;
    }
    // Generation under the durable budget; one validation retry at most.
    let prompt = super::evidence::composition_prompt(
        settings.language.as_str(),
        &settings.display_name,
        &settings.interests,
        now,
        &settings.timezone,
        &sources,
    );
    let mut rendered: Option<String> = None;
    let mut reject: Option<String> = None;
    for _ in 0..MAX_MODEL_CALLS {
        let reserved = b
            .store
            .lock()
            .ok()
            .and_then(|mut s| s.reserve_model_call(&job.id, b.clock().now_ms()).ok());
        match reserved {
            Some(true) => {}
            Some(false) => {
                mark(RunStatus::Failed, Some("budget-exhausted"));
                return;
            }
            None => return,
        }
        let raw = match b.model().generate(prompt.clone()).await {
            Ok(raw) => raw,
            Err(reason) => {
                // The attempt was consumed. Stop on a settings revision change;
                // otherwise retry once more while the budget still allows it.
                if revision_changed(b, job.settings_revision) {
                    mark(RunStatus::Suppressed, Some("settings-changed"));
                } else if attempts_of(b, &job.id) >= MAX_MODEL_CALLS {
                    mark(RunStatus::Failed, Some(&reason));
                } else {
                    mark(RunStatus::Queued, Some(&reason));
                }
                return;
            }
        };
        // Validation reads the evidence pack as of its assembly, not a clock
        // that may have moved while the model ran.
        match super::evidence::validate_and_render(&raw, settings.language.as_str(), &sources, now)
        {
            Ok(markdown) => {
                rendered = Some(markdown);
                break;
            }
            Err(EvidenceError::NoContent) => {
                mark(RunStatus::Suppressed, Some("no-content"));
                return;
            }
            Err(EvidenceError::Reject { reason }) => {
                reject = Some(reason);
            }
        }
    }
    let Some(markdown) = rendered else {
        let reason = reject.unwrap_or_else(|| "no-content".into());
        mark(RunStatus::Suppressed, Some(&reason));
        return;
    };
    publish(b, job, &markdown, sources, expected).await;
}

/// A source failure or unreadable Brain stays retryable within the collection
/// budget, then suppresses visibly; neither ever invents content.
fn collect_failed(b: &super::BriefingApp, job: &JobRow, reason: &str) {
    let now = b.clock().now_ms();
    let Ok(mut store) = b.store.lock() else {
        return;
    };
    let attempts = store
        .job(&job.id)
        .ok()
        .flatten()
        .map(|j| j.collect_attempts)
        .unwrap_or(MAX_COLLECT_ATTEMPTS);
    let status = if attempts >= MAX_COLLECT_ATTEMPTS {
        RunStatus::Suppressed
    } else {
        RunStatus::Queued
    };
    let _ = store.mark_status(&job.id, status, Some(reason), now);
}

fn revision_changed(b: &super::BriefingApp, pinned: i64) -> bool {
    settings_of(b, b.clock().now_ms())
        .map(|(revision, _)| revision != pinned)
        .unwrap_or(true)
}

fn attempts_of(b: &super::BriefingApp, job_id: &str) -> i64 {
    b.store
        .lock()
        .ok()
        .and_then(|s| s.job(job_id).ok().flatten().map(|j| j.attempts))
        .unwrap_or(MAX_MODEL_CALLS)
}

/// True when any ordinary chat turn is active; briefings defer instead of
/// competing with the user's work (the day-diary deferral pattern).
async fn active_chat(b: &super::BriefingApp) -> bool {
    let Some(app) = b.app() else {
        return false;
    };
    let path = app.state.join("engine/userdata/statev2.sqlite");
    let hidden = b.memory.memory_thread();
    tokio::task::spawn_blocking(move || {
        super::brain::active_chat(&path, hidden.as_deref()).unwrap_or(false)
    })
    .await
    .unwrap_or(false)
}

/// Publish through the store's transaction, then decide the notification from a
/// fresh settings read. The fingerprint gate runs inside the transaction: a
/// promise that completed or changed while the model ran aborts the delivery and
/// the job recollects fresh evidence on its next turn.
async fn publish(
    b: &super::BriefingApp,
    job: JobRow,
    markdown: &str,
    sources: Vec<super::evidence::BriefingSource>,
    expected: Vec<(String, String, String)>,
) {
    let slot_key = job.slot.clone().unwrap_or_else(|| {
        format!(
            "manual:{}",
            job.command_id.clone().unwrap_or_else(|| job.id.clone())
        )
    });
    let message_id = message_id(&b.owner, &slot_key);
    let meta = json!({"id": message_id, "kind": job.kind.as_str(), "sources": sources});
    let meta_json = meta.to_string();
    let memory = b.memory.clone();
    let gate = move |settings: &super::BriefingSettings| -> Result<PublishApproval, PublishAbort> {
        let _ = settings;
        let ids: Vec<String> = expected.iter().map(|(id, _, _)| id.clone()).collect();
        let fresh = records::fingerprint(&memory, &ids).map_err(|_| PublishAbort::Stale)?;
        for (index, row) in fresh.iter().enumerate() {
            if row.1 != expected[index].1 || row.2 != expected[index].2 {
                return Err(PublishAbort::Stale);
            }
        }
        // Promise+due dedup covers morning coverage as well as nudges, so the
        // later nudge slot never repeats what the morning already delivered;
        // a changed due (urgency) re-arms the promise automatically.
        let dedup = expected
            .iter()
            .map(|(id, _, rev)| (id.clone(), rev.clone()))
            .collect();
        // The renderer quotes each selected source's exact excerpt, so a source
        // whose excerpt appears verbatim in the markdown was delivered.
        let content = sources
            .iter()
            .filter(|s| {
                matches!(
                    s.kind,
                    super::evidence::SourceChannel::Web | super::evidence::SourceChannel::Memory
                ) && markdown.contains(s.excerpt.trim())
            })
            .map(content_fingerprint)
            .collect();
        Ok(PublishApproval { dedup, content })
    };
    let outcome = b.store.lock().ok().and_then(|mut s| {
        s.publish(
            &job,
            &message_id,
            markdown,
            &meta_json,
            b.clock().now_ms(),
            &gate,
        )
        .map_err(|e| eprintln!("Arca briefings: {}", e.0))
        .ok()
    });
    let Some(outcome) = outcome else { return };
    match outcome {
        PublishOutcome::Delivered => notify(b, &message_id),
        PublishOutcome::SettingsChanged => {
            mark_job(b, &job, RunStatus::Suppressed, "settings-changed")
        }
        PublishOutcome::Disabled => mark_job(b, &job, RunStatus::Suppressed, "disabled"),
        // Generated across a quiet boundary: discard rather than deliver late.
        PublishOutcome::Quiet => mark_job(b, &job, RunStatus::Suppressed, "quiet-hours"),
        PublishOutcome::Stale => {
            let attempts = b
                .store
                .lock()
                .ok()
                .and_then(|s| s.job(&job.id).ok().flatten().map(|j| j.collect_attempts))
                .unwrap_or(MAX_COLLECT_ATTEMPTS);
            if attempts >= MAX_COLLECT_ATTEMPTS {
                mark_job(b, &job, RunStatus::Suppressed, "stale-candidates");
            } else {
                mark_job(b, &job, RunStatus::Queued, "stale-candidates");
            }
        }
    }
}

fn mark_job(b: &super::BriefingApp, job: &JobRow, status: RunStatus, reason: &str) {
    if let Ok(mut store) = b.store.lock() {
        let _ = store.mark_status(&job.id, status, Some(reason), b.clock().now_ms());
    }
}

/// Emit the id-only briefing event once after the durable commit. The event
/// always goes out so a client view refreshes; `notify` is true only when the
/// persisted notification preference is on and the current local time is
/// outside quiet hours, and then allows the OS alert. A crash between commit
/// and emission loses that one notification (at-most-once); the delivered
/// message itself is durable.
fn notify(b: &super::BriefingApp, message_id: &str) {
    let now = b.clock().now_ms();
    let Some((_, settings)) = settings_of(b, now) else {
        return;
    };
    let notify = settings.notifications && !store::quiet_now(&settings, now).unwrap_or(true);
    b.notifier().briefing_ready(message_id, notify);
}

/// The loop task: tick every minute, wake immediately for manual requests, and
/// stop on shutdown. All scheduling logic lives in `run_once` so tests drive it
/// with the injected clock directly.
pub(super) async fn loop_task(
    b: super::BriefingApp,
    mut shutdown: tokio::sync::watch::Receiver<bool>,
) {
    let mut ticker = tokio::time::interval(std::time::Duration::from_secs(60));
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    ticker.tick().await;
    loop {
        tokio::select! {
            changed = shutdown.changed() => {
                if changed.is_err() || *shutdown.borrow() {
                    break;
                }
            }
            _ = ticker.tick() => {}
            _ = b.notify.notified() => {}
        }
        if *shutdown.borrow() {
            break;
        }
        run_once(&b).await;
    }
}

/// Earliest instant a brief can still arrive, for the state endpoint. Disabled
/// settings schedule nothing; a used morning slot rolls to tomorrow.
pub(crate) fn next_scheduled_at(
    b: &super::BriefingApp,
    store: &mut Store,
    settings: &super::BriefingSettings,
    now: i64,
) -> Option<String> {
    if !settings.enabled || !settings.consent_to_model_processing {
        return None;
    }
    let tz = schedule::zone(&settings.timezone).ok()?;
    let local = schedule::local_now(now, &tz).ok()?;
    let morning_time = schedule::parse_hh_mm(&settings.morning_time).ok()?;
    let quiet_start = schedule::parse_hh_mm(&settings.quiet_start).ok()?;
    let quiet_end = schedule::parse_hh_mm(&settings.quiet_end).ok()?;
    let push = |date: jiff::civil::Date| -> Option<i64> {
        schedule::at_local(date, morning_time, &tz)
            .ok()
            .and_then(|due| schedule::push_out_of_quiet(due, quiet_start, quiet_end).ok())
            .map(|z| z.timestamp().as_millisecond())
    };
    let today_due = push(local.date())?;
    let today_slot = format!("morning-{}", schedule::local_date_string(&local));
    let used = store
        .job_by_slot(&today_slot)
        .ok()
        .flatten()
        .map(|job| {
            matches!(job.status, RunStatus::Delivered | RunStatus::Failed)
                || (job.status == RunStatus::Suppressed
                    && job.reason.as_deref() != Some("settings-changed"))
        })
        .unwrap_or(false);
    let mut instant = if used {
        local.date().tomorrow().ok().and_then(push)?
    } else if now < today_due {
        today_due
    } else if now < today_due + CATCH_UP_HOURS * 3_600_000 {
        now
    } else {
        local.date().tomorrow().ok().and_then(push)?
    };
    if settings.deadline_nudges && instant > now {
        let nudge_slot = format!("nudge-{}", schedule::local_date_string(&local));
        let slot_free = store.job_by_slot(&nudge_slot).ok().flatten().is_none();
        if slot_free {
            let candidates = records::deadline_candidates(&b.memory, now).unwrap_or_default();
            let has_fresh = candidates.iter().any(|c| {
                !store
                    .dedup_seen(&c.promise_id, &c.due_revision)
                    .unwrap_or(true)
            });
            if has_fresh {
                instant = now;
            }
        }
    }
    Some(schedule::iso(instant))
}

#[cfg(test)]
mod tests {
    use super::super::tests_support::*;
    use super::*;
    use crate::desktop_chat::brain::Memory;
    use crate::desktop_chat::briefing::schedule::Clock as _;
    use crate::desktop_chat::briefing::store::{
        MAX_COLLECT_ATTEMPTS, MAX_MODEL_CALLS, RunStatus, Store,
    };
    use std::sync::Arc;
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicU64, Ordering};

    /// 2026-12-01 08:00 UTC.
    const MORNING: i64 = 1_796_112_000_000;

    struct Bench {
        dir: tempfile::TempDir,
        b: super::super::BriefingApp,
        clock: schedule::TestClock,
        model: Arc<ScriptModel>,
        sources: Arc<FakeSources>,
        notes: Arc<CaptureNotifier>,
    }

    fn bench_dir() -> tempfile::TempDir {
        tempfile::tempdir().expect("temp dir")
    }

    async fn bench(now_ms: i64) -> Bench {
        bench_with(bench_dir(), now_ms).await
    }

    async fn bench_with(dir: tempfile::TempDir, now_ms: i64) -> Bench {
        let (b, clock) = test_app(dir.path(), "owner-1", now_ms);
        let model = ScriptModel::new(Vec::new());
        let sources = FakeSources::new(super::super::evidence::ExternalEvidence::default());
        let notes = Arc::new(CaptureNotifier(Mutex::new(Vec::new())));
        b.set_model(model.clone());
        b.set_sources(sources.clone());
        b.set_notifier(notes.clone());
        Bench {
            dir,
            b,
            clock,
            model,
            sources,
            notes,
        }
    }

    impl Bench {
        /// Queue one fresh web source plus the model reply that cites it.
        fn deliver_web(&self, id: &str, content: &str, sentence: &str) {
            self.sources.evidence.lock().unwrap().sources.push(
                super::super::evidence::BriefingSource {
                    id: id.into(),
                    kind: super::super::evidence::SourceChannel::Web,
                    title: "Release notes".into(),
                    excerpt: content.into(),
                    url: Some("https://example.com/notes".into()),
                    fetched_at: schedule::iso(self.clock.now_ms()),
                    record_id: None,
                },
            );
            self.model
                .answers
                .lock()
                .unwrap()
                .push(Ok(reply_for(id, content, sentence)));
        }
        fn store(&self) -> std::sync::MutexGuard<'_, Store> {
            self.b.store.lock().expect("briefing store")
        }
        /// Enable briefings under the current revision.
        fn enable(&self) -> i64 {
            let now = self.clock.now_ms();
            // Enable the CURRENT settings so pushes like morningTime survive.
            let (rev, mut next) = self.store().read_settings(now).expect("settings");
            next.enabled = true;
            next.consent_to_model_processing = true;
            let (rev, _) = self
                .store()
                .write_settings(rev, &next, now)
                .expect("enable");
            rev
        }
        fn settings_revision(&self) -> i64 {
            self.store()
                .read_settings(self.clock.now_ms())
                .expect("settings")
                .0
        }
        fn push_settings(&self, change: impl FnOnce(&mut super::super::BriefingSettings)) -> i64 {
            let now = self.clock.now_ms();
            let (rev, mut settings) = self.store().read_settings(now).expect("settings");
            change(&mut settings);
            self.store()
                .write_settings(rev, &settings, now)
                .expect("write settings")
                .0
        }
        fn delivered(&self) -> Option<super::store::JobRow> {
            self.store()
                .recent_runs()
                .expect("runs")
                .into_iter()
                .find(|j| j.status == RunStatus::Delivered)
        }
        async fn run(&self) {
            run_once(&self.b).await;
        }
        fn message_count(&self) -> i64 {
            self.store().message_count().expect("messages")
        }
    }

    /// A model that completes the promise while it runs: the explicit race hook
    /// for local records changing during generation.
    struct PromiseCompleter {
        memory: Arc<Memory>,
        promise_id: String,
        reply: String,
        calls: AtomicU64,
    }

    impl PromiseCompleter {
        fn complete_promise(memory: Arc<Memory>, promise_id: String, reply: String) -> Arc<Self> {
            Arc::new(Self {
                memory,
                promise_id,
                reply,
                calls: AtomicU64::new(0),
            })
        }
    }

    #[async_trait::async_trait]
    impl super::Model for PromiseCompleter {
        async fn generate(&self, _prompt: String) -> Result<String, String> {
            self.calls.fetch_add(1, Ordering::SeqCst);
            let promise = self
                .memory
                .store
                .list_promises(None)
                .expect("promises")
                .into_iter()
                .find(|p| p.id == self.promise_id)
                .expect("promise");
            self.memory
                .store
                .set_promise_state(
                    &arca_brain::Commit::new("race-hook", "complete", "race-hash"),
                    &self.promise_id,
                    promise.seq,
                    arca_brain::PromiseState::Done {
                        evidence: arca_brain::Citation {
                            event_id: promise.source_event_id,
                            span: arca_brain::SourceSpan::Record,
                        },
                    },
                )
                .expect("complete promise");
            Ok(self.reply.clone())
        }
    }

    // --- Morning schedule ---

    #[tokio::test]
    async fn a_morning_due_within_the_window_publishes_once_and_notifies() {
        let bench = bench(MORNING + 60_000).await;
        let rev = bench.enable();
        bench.deliver_web(
            "feed-1#1",
            "Arca 3.2 shipped yesterday",
            "Arca 3.2 shipped yesterday.",
        );
        bench.run().await;
        let delivered = bench.delivered().expect("delivered morning");
        assert_eq!(delivered.kind, super::store::RunKind::Morning);
        assert_eq!(delivered.settings_revision, rev);
        assert_eq!(bench.message_count(), 1);
        assert_eq!(bench.model.calls(), 1);
        // The notification carries exactly the durable message id, once, with
        // the OS alert allowed (notifications on, outside quiet hours).
        {
            let notes = bench.notes.0.lock().unwrap();
            assert_eq!(notes.len(), 1);
            assert_eq!(
                notes[0],
                (delivered.message_id.clone().expect("message id"), true)
            );
        }
        let view = super::super::detail_view(&bench.b).expect("detail");
        let messages = view["messages"].as_array().expect("messages");
        assert_eq!(messages.len(), 1);
        assert_eq!(messages[0]["role"], "assistant");
        assert_eq!(messages[0]["briefing"]["kind"], "morning");
        assert_eq!(
            messages[0]["briefing"]["id"],
            delivered.message_id.expect("message id")
        );
        // A second pass on the same day is a no-op.
        bench.run().await;
        assert_eq!(bench.model.calls(), 1);
        assert_eq!(bench.message_count(), 1);
        assert_eq!(bench.notes.0.lock().unwrap().len(), 1);
    }

    #[tokio::test]
    async fn a_morning_before_the_due_and_past_the_window_neither_runs_nor_backfills() {
        // Due is 08:00; at 07:59 nothing is created yet.
        let early = bench(MORNING - 60_000).await;
        early.enable();
        early.run().await;
        assert!(early.delivered().is_none());
        assert_eq!(early.model.calls(), 0);
        assert_eq!(early.store().recent_runs().expect("runs").len(), 0);
        // Five hours past due: outside the catch-up window, no stale-day backlog.
        let late = bench(MORNING + 5 * 3_600_000).await;
        late.enable();
        late.run().await;
        assert!(late.delivered().is_none());
        assert_eq!(late.model.calls(), 0);
        assert_eq!(late.store().recent_runs().expect("runs").len(), 0);
    }

    #[tokio::test]
    async fn catchup_once_survives_a_restart_within_the_same_day() {
        let dir = bench_dir();
        let first = bench_with(dir, MORNING + 30 * 60_000).await;
        first.enable();
        first.deliver_web(
            "feed-1#1",
            "Arca 3.2 shipped yesterday",
            "Arca 3.2 shipped yesterday.",
        );
        first.run().await;
        assert_eq!(first.message_count(), 1);
        // Reopen the canonical store as a fresh process would.
        let (restarted, _) = test_app(first.dir.path(), "owner-1", MORNING + 31 * 60_000);
        restarted.set_model(ScriptModel::new(Vec::new()) as Arc<dyn super::Model>);
        restarted.set_sources(FakeSources::new(
            super::super::evidence::ExternalEvidence::default(),
        ));
        {
            let now = restarted.clock().now_ms();
            let mut store = restarted.store.lock().expect("store");
            let (rev, mut settings) = store.read_settings(now).expect("settings");
            settings.enabled = true;
            settings.consent_to_model_processing = true;
            store.write_settings(rev, &settings, now).expect("enable");
        }
        run_once(&restarted).await;
        let store = restarted.store.lock().expect("store");
        assert_eq!(store.message_count().expect("messages"), 1);
        assert_eq!(store.recent_runs().expect("runs").len(), 1);
    }

    // --- Settings revisions ---

    #[tokio::test]
    async fn a_settings_change_during_generation_suppresses_the_prepared_work() {
        let bench = bench(MORNING + 60_000).await;
        bench.enable();
        // The model bumps the settings revision through the runtime's own store
        // while it generates: the explicit invalidation race hook.
        bench.deliver_web(
            "feed-1#1",
            "Arca 3.2 shipped yesterday",
            "Arca 3.2 shipped yesterday.",
        );
        let bump = {
            let clock = bench.clock.clone();
            let b = bench.b.clone();
            move || {
                let now = clock.now_ms();
                let mut store = b.store.lock().expect("store");
                let (rev, mut settings) = store.read_settings(now).expect("settings");
                settings.display_name = "changed mid-run".into();
                store.write_settings(rev, &settings, now).expect("bump");
            }
        };
        struct BumpModel<F: Fn() + Send + Sync>(F, AtomicU64, String);
        #[async_trait::async_trait]
        impl<F: Fn() + Send + Sync> super::Model for BumpModel<F> {
            async fn generate(&self, _prompt: String) -> Result<String, String> {
                self.1.fetch_add(1, Ordering::SeqCst);
                self.0();
                Ok(self.2.clone())
            }
        }
        let reply = reply_for(
            "feed-1#1",
            "Arca 3.2 shipped yesterday",
            "Arca 3.2 shipped yesterday.",
        );
        let model = Arc::new(BumpModel(bump, AtomicU64::new(0), reply));
        bench.b.set_model(model.clone() as Arc<dyn super::Model>);
        bench.run().await;
        let runs = bench.store().recent_runs().expect("runs");
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].status, RunStatus::Suppressed);
        assert_eq!(runs[0].reason.as_deref(), Some("settings-changed"));
        assert_eq!(model.1.load(Ordering::SeqCst), 1);
        assert_eq!(bench.message_count(), 0);
    }

    #[tokio::test]
    async fn a_suppressed_slot_restarts_once_under_the_new_revision() {
        let bench = bench(MORNING + 60_000).await;
        let first = bench.enable();
        // A slot prepared under the first revision.
        bench
            .store()
            .insert_job(super::store::JobInsert {
                id: &super::job_id("owner-1", "morning-2026-12-01"),
                slot: Some("morning-2026-12-01"),
                command_id: None,
                kind: super::store::RunKind::Morning,
                settings_revision: first,
                scheduled_for: MORNING,
                now: MORNING + 60_000,
            })
            .expect("slot job");
        // Invalidate before pickup: the queued slot suppresses.
        let _ = bench.push_settings(|s| s.display_name = "renamed".into());
        bench.run().await;
        let runs = bench.store().recent_runs().expect("runs");
        assert_eq!(runs[0].status, RunStatus::Suppressed);
        assert_eq!(runs[0].reason.as_deref(), Some("settings-changed"));
        // A further settings change makes the suppressed slot new work again:
        // it restarts once under the current revision and delivers.
        let _ = bench.push_settings(|s| s.display_name = "renamed again".into());
        bench.deliver_web(
            "feed-2#1",
            "Something new shipped",
            "Something new shipped.",
        );
        bench.run().await;
        let runs = bench.store().recent_runs().expect("runs");
        assert_eq!(
            runs.len(),
            1,
            "the same slot restarts, it is not duplicated"
        );
        assert_eq!(runs[0].status, RunStatus::Delivered);
        assert!(runs[0].settings_revision > first);
    }

    #[tokio::test]
    async fn a_queued_manual_request_adopts_the_current_revision() {
        let bench = bench(MORNING + 60_000).await;
        let rev = bench.enable();
        // Queue a manual run, then change settings before it is picked up.
        let id = super::manual_job_id("owner-1", "cmd-1");
        bench
            .store()
            .insert_job(super::store::JobInsert {
                id: &id,
                slot: None,
                command_id: Some("cmd-1"),
                kind: super::store::RunKind::Manual,
                settings_revision: rev,
                scheduled_for: bench.clock.now_ms(),
                now: bench.clock.now_ms(),
            })
            .expect("manual job");
        let _ = bench.push_settings(|s| s.display_name = "renamed".into());
        bench.deliver_web(
            "feed-2#1",
            "Something new shipped",
            "Something new shipped.",
        );
        bench.run().await;
        let job = bench.store().job(&id).expect("job").expect("exists");
        assert_eq!(job.status, RunStatus::Delivered);
        assert_eq!(job.settings_revision, bench.settings_revision());
    }

    // --- Model budget and validation ---

    #[tokio::test]
    async fn an_invalid_reply_is_retried_once_then_suppressed_without_a_message() {
        let bench = bench(MORNING + 60_000).await;
        bench.enable();
        bench.deliver_web("feed-1#1", "Arca 3.2 shipped yesterday", "ignored");
        bench
            .model
            .answers
            .lock()
            .unwrap()
            .push(Ok("not json at all".into()));
        bench
            .model
            .answers
            .lock()
            .unwrap()
            .push(Ok("still not json".into()));
        bench.run().await;
        let runs = bench.store().recent_runs().expect("runs");
        assert_eq!(runs[0].status, RunStatus::Suppressed);
        assert_eq!(runs[0].reason.as_deref(), Some("validation:invalid-reply"));
        assert_eq!(bench.model.calls(), MAX_MODEL_CALLS as u64);
        assert_eq!(bench.message_count(), 0);
    }

    #[tokio::test]
    async fn no_content_suppresses_immediately() {
        let bench = bench(MORNING + 60_000).await;
        bench.enable();
        bench.deliver_web("feed-1#1", "Arca 3.2 shipped yesterday", "ignored");
        bench
            .model
            .answers
            .lock()
            .unwrap()
            .push(Ok(serde_json::json!({"items": []}).to_string()));
        bench.run().await;
        let runs = bench.store().recent_runs().expect("runs");
        assert_eq!(runs[0].status, RunStatus::Suppressed);
        assert_eq!(runs[0].reason.as_deref(), Some("no-content"));
        assert_eq!(bench.model.calls(), 1);
        assert_eq!(bench.message_count(), 0);
    }

    #[tokio::test]
    async fn provider_failure_burns_the_durable_budget_then_fails() {
        let bench = bench(MORNING + 60_000).await;
        bench.enable();
        bench.deliver_web("feed-1#1", "Arca 3.2 shipped yesterday", "ignored");
        bench
            .model
            .answers
            .lock()
            .unwrap()
            .push(Err("no-provider".into()));
        bench.run().await;
        let runs = bench.store().recent_runs().expect("runs");
        assert_eq!(runs[0].status, RunStatus::Queued);
        assert_eq!(runs[0].reason.as_deref(), Some("no-provider"));
        assert_eq!(runs[0].attempts, 1);
        // The retry delay holds the next attempt.
        bench.clock.set(MORNING + 60_000 + 61_000);
        bench
            .model
            .answers
            .lock()
            .unwrap()
            .push(Err("no-provider".into()));
        bench.run().await;
        let runs = bench.store().recent_runs().expect("runs");
        assert_eq!(runs[0].status, RunStatus::Failed);
        assert_eq!(runs[0].reason.as_deref(), Some("no-provider"));
        assert_eq!(runs[0].attempts, MAX_MODEL_CALLS);
        assert_eq!(bench.message_count(), 0);
    }

    // --- Quiet hours and deferral ---

    #[tokio::test]
    async fn a_manual_run_inside_quiet_hours_defers_until_quiet_ends() {
        // 2026-12-01 23:00 UTC, inside the 22:00-07:00 window.
        let bench = bench(MORNING + 15 * 3_600_000).await;
        let rev = bench.enable();
        let id = super::manual_job_id("owner-1", "cmd-quiet");
        bench
            .store()
            .insert_job(super::store::JobInsert {
                id: &id,
                slot: None,
                command_id: Some("cmd-quiet"),
                kind: super::store::RunKind::Manual,
                settings_revision: rev,
                scheduled_for: bench.clock.now_ms(),
                now: bench.clock.now_ms(),
            })
            .expect("manual job");
        bench.run().await;
        let job = bench.store().job(&id).expect("job").expect("exists");
        assert_eq!(job.status, RunStatus::Queued);
        assert_eq!(job.reason.as_deref(), Some("quiet-hours"));
        assert_eq!(bench.model.calls(), 0);
        // 07:30 the next morning: quiet has ended.
        bench
            .clock
            .set(MORNING + 15 * 3_600_000 + 8 * 3_600_000 + 1_800_000);
        bench.deliver_web(
            "feed-2#1",
            "Something new shipped",
            "Something new shipped.",
        );
        bench.run().await;
        let job = bench.store().job(&id).expect("job").expect("exists");
        assert_eq!(job.status, RunStatus::Delivered);
    }

    #[tokio::test]
    async fn a_scheduled_morning_inside_quiet_hours_waits_for_quiet_end() {
        // morningTime 06:30 lands inside 22:00-07:00; the slot's due instant is
        // pushed to 07:00, so nothing exists before it and the run starts after.
        let bench = bench(MORNING).await;
        bench.push_settings(|s| s.morning_time = "06:30".into());
        bench.enable();
        // 06:00: before the pushed due instant, no slot exists.
        bench.clock.set(MORNING - 2 * 3_600_000);
        bench.run().await;
        assert!(
            bench
                .store()
                .job_by_slot("morning-2026-12-01")
                .expect("job")
                .is_none()
        );
        // 07:01: the slot is created and picked up on the same pass.
        bench.clock.set(MORNING + 60_000);
        bench.deliver_web(
            "feed-2#1",
            "Something new shipped",
            "Something new shipped.",
        );
        bench.run().await;
        let job = bench
            .store()
            .job_by_slot("morning-2026-12-01")
            .expect("job")
            .expect("created");
        assert_eq!(job.status, RunStatus::Delivered);
        assert_eq!(bench.message_count(), 1);
    }

    // --- Deadline nudges ---

    #[tokio::test]
    async fn a_deadline_nudge_coalesces_dedups_and_revalidates() {
        let bench = bench(MORNING + 60_000).await;
        // Push the morning slot out of the way (due inside quiet tomorrow).
        bench.push_settings(|s| s.morning_time = "23:59".into());
        bench.enable();
        let promise = seed_due_promise(&bench.b.memory, "p1", MORNING + 2 * 3_600_000);
        bench.model.answers.lock().unwrap().push(Ok(reply_for(
            &format!("promise:{}", promise.id),
            "send the report",
            "The report is due soon.",
        )));
        bench.run().await;
        let delivered = bench.delivered().expect("nudge delivered");
        assert_eq!(delivered.kind, super::store::RunKind::Deadline);
        // The dedup ledger carries the promise+due revision pair.
        assert!(
            bench
                .store()
                .dedup_seen(&promise.id, &format!("at:{}", MORNING + 2 * 3_600_000))
                .expect("dedup")
        );
        // A restart the same day cannot re-nudge.
        let dir = bench.dir.path().to_path_buf();
        let (bench2, _) = test_app(&dir, "owner-1", MORNING + 120_000);
        bench2.set_model(ScriptModel::new(Vec::new()) as Arc<dyn super::Model>);
        bench2.set_sources(FakeSources::new(
            super::super::evidence::ExternalEvidence::default(),
        ));
        run_once(&bench2).await;
        assert_eq!(
            bench2
                .store
                .lock()
                .expect("store")
                .message_count()
                .expect("messages"),
            1
        );
    }

    #[tokio::test]
    async fn a_promise_completed_mid_generation_suppresses_before_commit() {
        let bench = bench(MORNING + 60_000).await;
        bench.push_settings(|s| s.morning_time = "23:59".into());
        bench.enable();
        let promise = seed_due_promise(&bench.b.memory, "p1", MORNING + 2 * 3_600_000);
        // The race hook: while the model runs, the promise completes.
        let memory = bench.b.memory.clone();
        let hook = PromiseCompleter::complete_promise(
            memory,
            promise.id.clone(),
            reply_for(
                &format!("promise:{}", promise.id),
                "send the report",
                "The report is due soon.",
            ),
        );
        bench.b.set_model(hook.clone() as Arc<dyn super::Model>);
        bench.run().await;
        // Publication aborted: the fingerprint changed under the prepared work.
        let runs = bench.store().recent_runs().expect("runs");
        assert_eq!(runs[0].status, RunStatus::Queued);
        assert_eq!(runs[0].reason.as_deref(), Some("stale-candidates"));
        assert_eq!(hook.calls.load(Ordering::SeqCst), 1);
        assert_eq!(bench.message_count(), 0);
        assert_eq!(
            runs[0].attempts, 1,
            "revalidation does not consume the model budget"
        );
        // The recollection sees no candidates left and suppresses explicitly.
        bench.clock.set(MORNING + 121_000);
        bench.run().await;
        let runs = bench.store().recent_runs().expect("runs");
        assert_eq!(runs[0].status, RunStatus::Suppressed);
        assert_eq!(runs[0].reason.as_deref(), Some("no-eligible"));
        assert_eq!(bench.message_count(), 0);
    }

    #[tokio::test]
    async fn a_changed_due_rearms_the_nudge_on_a_later_day() {
        let bench = bench(MORNING + 60_000).await;
        bench.push_settings(|s| s.morning_time = "23:59".into());
        bench.enable();
        let promise = seed_due_promise(&bench.b.memory, "p1", MORNING + 20 * 3_600_000);
        bench.model.answers.lock().unwrap().push(Ok(reply_for(
            &format!("promise:{}", promise.id),
            "send the report",
            "The report is due soon.",
        )));
        bench.run().await;
        assert_eq!(bench.message_count(), 1);
        // The due moves: a new due revision is eligible again the next day.
        let memory = bench.b.memory.clone();
        memory
            .store
            .set_promise_due(
                &arca_brain::Commit::new("briefing-runner-tests", "p1-due", "due-hash"),
                &promise.id,
                promise.seq,
                Some(arca_brain::DueSpec::At(MORNING + 44 * 3_600_000)),
            )
            .expect("due change");
        bench.clock.set(MORNING + 24 * 3_600_000 + 60_000);
        bench.model.answers.lock().unwrap().push(Ok(reply_for(
            &format!("promise:{}", promise.id),
            "send the report",
            "The report is due soon.",
        )));
        bench.run().await;
        assert_eq!(bench.message_count(), 2);
        assert!(
            bench
                .store()
                .dedup_seen(&promise.id, &format!("at:{}", MORNING + 44 * 3_600_000))
                .expect("dedup")
        );
    }

    // --- Collection failures ---

    #[tokio::test]
    async fn source_failures_stay_visible_and_bounded() {
        let bench = bench(MORNING + 60_000).await;
        bench.enable();
        bench
            .sources
            .evidence
            .lock()
            .unwrap()
            .failures
            .push("feed-1:status-503".into());
        for _ in 0..MAX_COLLECT_ATTEMPTS - 1 {
            bench.run().await;
            let runs = bench.store().recent_runs().expect("runs");
            assert_eq!(runs[0].status, RunStatus::Queued);
            assert_eq!(runs[0].reason.as_deref(), Some("feed-1:status-503"));
            bench.clock.set(bench.clock.now_ms() + 61_000);
        }
        bench.run().await;
        let runs = bench.store().recent_runs().expect("runs");
        assert_eq!(runs[0].status, RunStatus::Suppressed);
        assert_eq!(runs[0].reason.as_deref(), Some("feed-1:status-503"));
        assert_eq!(
            bench.model.calls(),
            0,
            "a failed collection never reaches the model"
        );
        assert_eq!(bench.message_count(), 0);
    }

    #[tokio::test]
    async fn external_evidence_reaches_the_prompt_and_the_message_meta() {
        let bench = bench(MORNING + 60_000).await;
        bench.enable();
        let web = super::super::evidence::BriefingSource {
            id: "feed-1#1".into(),
            kind: super::super::evidence::SourceChannel::Web,
            title: "Release notes".into(),
            excerpt: "Arca 3.2 shipped yesterday".into(),
            url: Some("https://example.com/notes".into()),
            fetched_at: schedule::iso(bench.clock.now_ms()),
            record_id: None,
        };
        bench
            .sources
            .evidence
            .lock()
            .unwrap()
            .sources
            .push(web.clone());
        bench.model.answers.lock().unwrap().push(Ok(reply_for(
            &web.id,
            &web.excerpt,
            "Arca 3.2 shipped yesterday.",
        )));
        bench.run().await;
        assert_eq!(bench.message_count(), 1);
        let view = super::super::detail_view(&bench.b).expect("detail");
        let meta = &view["messages"][0]["briefing"];
        assert_eq!(meta["sources"][0]["id"], "feed-1#1");
        assert_eq!(meta["sources"][0]["url"], "https://example.com/notes");
        let prompt = bench.model.prompts()[0].clone();
        assert!(
            prompt.contains("Release notes"),
            "the prompt carries the source pack"
        );
    }

    #[tokio::test]
    async fn a_disabled_notification_preference_still_refreshes_without_the_alert() {
        let bench = bench(MORNING + 60_000).await;
        bench.enable();
        let _ = bench.push_settings(|s| s.notifications = false);
        bench.deliver_web(
            "feed-1#1",
            "Arca 3.2 shipped yesterday",
            "Arca 3.2 shipped yesterday.",
        );
        bench.run().await;
        assert_eq!(bench.message_count(), 1);
        // The event is emitted so an open Briefings view refreshes; the OS
        // alert is not.
        let notes = bench.notes.0.lock().unwrap();
        assert_eq!(notes.len(), 1);
        assert!(!notes[0].1);
    }

    // --- Content dedup across automatic slots (review B1) ---

    fn web_source(id: &str, content: &str) -> super::super::evidence::BriefingSource {
        web_source_at(id, content, MORNING)
    }

    fn web_source_at(
        id: &str,
        content: &str,
        fetched_ms: i64,
    ) -> super::super::evidence::BriefingSource {
        super::super::evidence::BriefingSource {
            id: id.into(),
            kind: super::super::evidence::SourceChannel::Web,
            title: "Release notes".into(),
            excerpt: content.into(),
            url: Some("https://example.com/notes".into()),
            fetched_at: schedule::iso(fetched_ms),
            record_id: None,
        }
    }

    #[tokio::test]
    async fn the_same_web_recommendation_is_suppressed_until_its_content_changes() {
        let dir = bench_dir();
        let bench = bench_with(dir, MORNING + 60_000).await;
        bench.enable();
        bench
            .sources
            .evidence
            .lock()
            .unwrap()
            .sources
            .push(web_source("feed-1#1", "Arca 3.2 shipped yesterday"));
        bench.model.answers.lock().unwrap().push(Ok(reply_for(
            "feed-1#1",
            "Arca 3.2 shipped yesterday",
            "Arca 3.2 shipped yesterday.",
        )));
        bench.run().await;
        assert_eq!(bench.message_count(), 1);
        // The next local day, the unchanged source content is skipped.
        bench.clock.set(MORNING + 24 * 3_600_000 + 60_000);
        bench.run().await;
        let runs = bench.store().recent_runs().expect("runs");
        assert_eq!(runs[0].status, RunStatus::Suppressed);
        assert_eq!(runs[0].reason.as_deref(), Some("already-delivered"));
        assert_eq!(
            bench.message_count(),
            1,
            "no second delivery of the same content"
        );
        assert_eq!(
            bench.model.calls(),
            1,
            "filtered content never reaches the model"
        );
        // Changed source content re-arms the recommendation on a later day.
        bench.clock.set(MORNING + 48 * 3_600_000 + 60_000);
        bench
            .sources
            .evidence
            .lock()
            .unwrap()
            .sources
            .push(web_source_at(
                "feed-1#1",
                "Arca 3.3 shipped this morning",
                MORNING + 48 * 3_600_000,
            ));
        bench.model.answers.lock().unwrap().push(Ok(reply_for(
            "feed-1#1",
            "Arca 3.3 shipped this morning",
            "Arca 3.3 shipped this morning.",
        )));
        bench.run().await;
        assert_eq!(bench.message_count(), 2);
        let runs = bench.store().recent_runs().expect("runs");
        assert_eq!(runs[0].status, RunStatus::Delivered);
    }

    #[tokio::test]
    async fn a_manual_run_may_repeat_but_command_ids_still_dedup() {
        let bench = bench(MORNING + 60_000).await;
        let rev = bench.enable();
        bench
            .sources
            .evidence
            .lock()
            .unwrap()
            .sources
            .push(web_source("feed-1#1", "Arca 3.2 shipped yesterday"));
        for command in ["cmd-a", "cmd-b"] {
            let id = super::manual_job_id("owner-1", command);
            bench
                .store()
                .insert_job(super::store::JobInsert {
                    id: &id,
                    slot: None,
                    command_id: Some(command),
                    kind: super::store::RunKind::Manual,
                    settings_revision: rev,
                    scheduled_for: bench.clock.now_ms(),
                    now: bench.clock.now_ms(),
                })
                .expect("manual job");
            let reply = reply_for(
                "feed-1#1",
                "Arca 3.2 shipped yesterday",
                "Arca 3.2 shipped yesterday.",
            );
            bench.model.answers.lock().unwrap().push(Ok(reply));
            bench.run().await;
        }
        // Two distinct explicit commands delivered the same content twice: the
        // ledger only binds automatic slots.
        assert_eq!(bench.message_count(), 2);
    }

    #[tokio::test]
    async fn a_nudge_does_not_repeat_the_morning_coverage_of_the_same_promise() {
        let bench = bench(MORNING + 60_000).await;
        bench.enable();
        let promise = seed_due_promise(&bench.b.memory, "p1", MORNING + 5 * 3_600_000);
        bench.model.answers.lock().unwrap().push(Ok(reply_for(
            &format!("promise:{}", promise.id),
            "send the report",
            "The report is due today.",
        )));
        bench.run().await;
        // The morning slot delivered and recorded the promise+due pair.
        assert_eq!(bench.message_count(), 1);
        assert!(
            bench
                .store()
                .dedup_seen(&promise.id, &format!("at:{}", MORNING + 5 * 3_600_000))
                .expect("dedup")
        );
        // The deadline slot for the same day never delivers: the morning
        // already covered the promise at the same urgency. Its slot may exist
        // as suppressed audit, but there is no second alert.
        bench.clock.set(MORNING + 120_000);
        bench.run().await;
        let runs = bench.store().recent_runs().expect("runs");
        assert!(
            runs.iter()
                .all(|j| !(j.kind == super::store::RunKind::Deadline
                    && j.status == RunStatus::Delivered)),
            "no nudge for a promise the morning already covered"
        );
        assert_eq!(bench.message_count(), 1);
    }

    #[tokio::test]
    async fn a_quiet_publication_window_discards_late_work() {
        // The clock crosses into quiet hours between generation and commit:
        // the publication transaction refuses and the late brief is discarded
        // instead of delivered after bedtime.
        let bench = bench(MORNING + 60_000).await;
        bench.enable();
        let _ = bench.push_settings(|s| s.quiet_start = "21:00".into());
        bench.deliver_web(
            "feed-1#1",
            "Arca 3.2 shipped yesterday",
            "Arca 3.2 shipped yesterday.",
        );
        let advance = {
            let clock = bench.clock.clone();
            move || clock.set(MORNING + 21 * 3_600_000 + 60_000)
        };
        struct AdvanceClockModel<F: Fn() + Send + Sync>(F, String);
        #[async_trait::async_trait]
        impl<F: Fn() + Send + Sync> super::Model for AdvanceClockModel<F> {
            async fn generate(&self, _prompt: String) -> Result<String, String> {
                self.0();
                Ok(self.1.clone())
            }
        }
        bench.b.set_model(Arc::new(AdvanceClockModel(
            advance,
            reply_for(
                "feed-1#1",
                "Arca 3.2 shipped yesterday",
                "Arca 3.2 shipped yesterday.",
            ),
        )) as Arc<dyn super::Model>);
        bench.run().await;
        let runs = bench.store().recent_runs().expect("runs");
        assert_eq!(runs[0].status, RunStatus::Suppressed);
        assert_eq!(runs[0].reason.as_deref(), Some("quiet-hours"));
        assert_eq!(bench.message_count(), 0);
        assert_eq!(bench.notes.0.lock().unwrap().len(), 0);
    }
}
