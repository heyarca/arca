//! Recurring permissions for this Mac profile. Discovery never grants access.
//! Consumers must match their current destination and the grant they started with
//! before every transfer. Absence, unreadable state and pause all deny access.
use super::*;
use std::collections::BTreeSet;

const FILE: &str = "auto-yes.json";
const HISTORY: usize = 50;
const CHANGED: Failure = Failure("Auto Yes changed. Refresh and review your choices.");
const INVALID: Failure = Failure("Review the available Auto Yes actions again.");

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Scope {
    pub kind: String,
    pub id: String,
    pub label: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub filter: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metered: Option<bool>,
}

impl Scope {
    pub(super) fn new(kind: &str, id: &str, label: &str) -> Self {
        Self {
            kind: kind.into(),
            id: id.into(),
            label: label.into(),
            group: None,
            requires: None,
            filter: None,
            metered: None,
        }
    }
    pub(super) fn group(mut self, group: &str) -> Self {
        self.group = Some(group.into());
        self
    }
    pub(super) fn requires(mut self, id: &str) -> Self {
        self.requires = Some(id.into());
        self
    }
    fn matches(&self, kind: &str, id: &str) -> bool {
        self.kind == kind && self.id == id
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Grant {
    pub id: String,
    pub since: i64,
    pub scope: Scope,
}

#[derive(Serialize, Deserialize)]
struct Entry {
    at: i64,
    event: String,
    scope: Option<Scope>,
    #[serde(default)]
    approval: Option<String>,
}

#[derive(Default, Serialize, Deserialize)]
struct Policy {
    revision: u64,
    paused: bool,
    grants: Vec<Grant>,
    excluded: BTreeSet<Uuid>,
    history: Vec<Entry>,
}

impl Policy {
    fn load(s: &Meetings) -> Result<Self> {
        let path = s.dir.join(FILE);
        if path.try_exists()? {
            read(&path)
        } else {
            Ok(Self::default())
        }
    }
    fn note(&mut self, event: &str, approval: Option<&Grant>) {
        self.history.insert(
            0,
            Entry {
                at: now(),
                event: event.into(),
                scope: approval.map(|g| g.scope.clone()),
                approval: approval.map(|g| g.id.clone()),
            },
        );
        self.history.truncate(HISTORY);
    }
    fn replace(&mut self, chosen: Vec<Scope>, available: &[Scope]) -> Result<()> {
        let mut unique = BTreeSet::new();
        let mut groups = BTreeSet::new();
        for scope in &chosen {
            if !available.contains(scope)
                || scope
                    .requires
                    .as_ref()
                    .is_some_and(|id| !chosen.iter().any(|c| c.matches("gmailImport", id)))
                || !unique.insert((&scope.kind, &scope.id))
                || scope.group.as_ref().is_some_and(|g| !groups.insert(g))
            {
                return Err(INVALID);
            }
        }
        let old = std::mem::take(&mut self.grants);
        for revoked in old.iter().filter(|g| !chosen.contains(&g.scope)) {
            self.note("revoked", Some(revoked));
        }
        let since = now();
        for scope in chosen {
            if !self.paused
                && let Some(existing) = old.iter().find(|g| g.scope == scope)
            {
                self.grants.push(existing.clone());
            } else {
                let grant = Grant {
                    id: Uuid::new_v4().to_string(),
                    since,
                    scope,
                };
                self.note("enabled", Some(&grant));
                self.grants.push(grant);
            }
        }
        self.paused = false;
        Ok(())
    }
}

// A worker can finish while Settings is open. Serialize the short file transactions,
// never catalog discovery or model calls, and don't invalidate a review for a run log.
fn modify(s: &Meetings, update: impl FnOnce(&mut Policy) -> Result<()>) -> Result<Policy> {
    let lock = fs::File::options()
        .create(true)
        .truncate(false)
        .write(true)
        .open(s.dir.join("auto-yes.lock"))?;
    lock.lock()?;
    let mut policy = Policy::load(s)?;
    update(&mut policy)?;
    write(&s.dir.join(FILE), &policy)?;
    Ok(policy)
}

pub(super) fn revoke_mail(s: &Meetings) -> Result<()> {
    modify(s, |policy| {
        policy
            .grants
            .retain(|g| !matches!(g.scope.kind.as_str(), "gmailImport" | "gmailAnalysis"));
        policy.revision += 1;
        Ok(())
    })?;
    Ok(())
}

pub(super) fn active(s: &Meetings, kind: &str) -> bool {
    Policy::load(s).is_ok_and(|p| !p.paused && p.grants.iter().any(|g| g.scope.kind == kind))
}

pub(super) fn grant(s: &Meetings, kind: &str, id: &str) -> Option<Grant> {
    let state = Policy::load(s).ok()?;
    if state.paused {
        return None;
    }
    state.grants.into_iter().find(|g| g.scope.matches(kind, id))
}

pub(super) fn record(s: &Meetings, admitted: &Grant, result: &str) {
    if !matches!(
        result,
        "completed" | "failed" | "skipped" | "receiptTimeUnavailable"
    ) {
        return;
    }
    let _ = modify(s, |state| {
        state.note(result, Some(admitted));
        Ok(())
    });
}

pub(super) fn private(s: &Meetings, meeting: Uuid) -> bool {
    Policy::load(s).map_or(true, |p| p.excluded.contains(&meeting))
}

pub(super) fn set_private(s: &Meetings, meeting: Uuid, private: bool) -> Result<()> {
    modify(s, |policy| {
        if private {
            policy.excluded.insert(meeting);
        } else {
            policy.excluded.remove(&meeting);
        }
        policy.note(if private { "excluded" } else { "included" }, None);
        Ok(())
    })?;
    Ok(())
}

#[cfg(test)]
pub(super) fn allow_test(s: &Meetings, kind: &str, id: &str, since: i64) {
    modify(s, |p| {
        p.paused = false;
        p.grants.retain(|g| !g.scope.matches(kind, id));
        p.grants.push(Grant {
            id: Uuid::new_v4().to_string(),
            since,
            scope: Scope::new(kind, id, id),
        });
        Ok(())
    })
    .unwrap();
}

#[cfg(test)]
pub(super) fn pause_test(s: &Meetings) {
    modify(s, |p| {
        p.paused = true;
        Ok(())
    })
    .unwrap();
}

async fn available(s: &MeetingsApp) -> Vec<Scope> {
    let (mut options, mail, devices) =
        tokio::join!(scribe::scopes(s), gmail::scopes(s), device::scopes(s));
    options.extend(mail);
    options.extend(devices);
    options
}

#[derive(Deserialize)]
#[serde(tag = "op", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum Update {
    Pause,
    Disable,
    Enable {
        profile: String,
        revision: u64,
        choices: Vec<Scope>,
    },
}

fn profile_id(s: &Meetings) -> String {
    use sha2::{Digest, Sha256};
    // The shell starts a private daemon per organization/user directory.
    let mut hash = Sha256::new();
    hash.update(s.dir.as_os_str().as_encoded_bytes());
    hash.update([0]);
    hash.update(s.chat.owner.as_bytes());
    format!("{:x}", hash.finalize())
}

fn view(s: &Meetings, policy: Policy) -> Value {
    let selected: Vec<_> = policy.grants.iter().map(|g| &g.scope).collect();
    json!({ "profile":profile_id(s), "revision":policy.revision, "paused":policy.paused,
            "selected":selected, "history":policy.history })
}

pub(super) async fn settings(
    State(s): State<MeetingsApp>,
    phone: Option<Extension<super::super::idle::FromPhone>>,
) -> Result<Json<Value>> {
    require_local(phone)?;
    Ok(Json(view(&s, Policy::load(&s)?)))
}

pub(super) async fn choices(
    State(s): State<MeetingsApp>,
    phone: Option<Extension<super::super::idle::FromPhone>>,
) -> Result<Json<Vec<Scope>>> {
    require_local(phone)?;
    Ok(Json(available(&s).await))
}

fn apply(s: &Meetings, command: Update, options: &[Scope]) -> Result<Policy> {
    modify(s, |state| {
        match command {
            Update::Pause => {
                if !state.paused {
                    state.paused = true;
                    state.note("paused", None);
                }
            }
            Update::Disable => state.replace(vec![], &[])?,
            Update::Enable {
                revision,
                profile,
                choices,
            } => {
                if profile != profile_id(s) || state.revision != revision {
                    return Err(CHANGED);
                }
                if choices.is_empty() {
                    return Err(INVALID);
                }
                state.replace(choices, options)?;
            }
        }
        state.revision += 1;
        Ok(())
    })
}

pub(super) async fn update(
    State(s): State<MeetingsApp>,
    phone: Option<Extension<super::super::idle::FromPhone>>,
    Json(command): Json<Update>,
) -> Result<Json<Value>> {
    require_local(phone)?;
    // Pause and revoke never depend on online provider discovery.
    let options = if matches!(command, Update::Enable { .. }) {
        available(&s).await
    } else {
        vec![]
    };
    Ok(Json(view(&s, apply(&s, command, &options)?)))
}

pub(super) async fn exclusion(
    State(s): State<MeetingsApp>,
    phone: Option<Extension<super::super::idle::FromPhone>>,
    Path(id): Path<Uuid>,
) -> Result<Json<bool>> {
    require_local(phone)?;
    Ok(Json(
        s.get(id).is_ok_and(|m| m.is_swift_import()) || Policy::load(&s)?.excluded.contains(&id),
    ))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Exclude {
    excluded: bool,
}

pub(super) async fn exclude(
    State(s): State<MeetingsApp>,
    phone: Option<Extension<super::super::idle::FromPhone>>,
    Path(id): Path<Uuid>,
    Json(input): Json<Exclude>,
) -> Result<Json<bool>> {
    require_local(phone)?;
    if s.get(id).is_ok_and(|m| m.is_swift_import()) {
        return if input.excluded {
            Ok(Json(true))
        } else {
            Err(Failure("Swift archive copies stay on this Mac"))
        };
    }
    if !draft::owned(&s, id)? {
        return Err(Failure("Recording unavailable"));
    }
    set_private(&s, id, input.excluded)?;
    Ok(Json(input.excluded))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::tempdir;

    fn app(dir: &FsPath) -> MeetingsApp {
        super::super::tests::service_with(dir, share::Share::new(Arc::new(share::Offline)))
    }

    fn enable(s: &Meetings, revision: u64, choices: &[Scope]) -> Update {
        Update::Enable {
            profile: profile_id(s),
            revision,
            choices: choices.to_vec(),
        }
    }

    #[test]
    fn pause_is_immediate_and_resume_creates_new_grants_only_for_reviewed_destinations() {
        let dir = tempdir().unwrap();
        let s = app(dir.path());
        let choices = [
            Scope::new("audioSync", "a", "Phone"),
            Scope::new("gmailImport", "b", "Inbox"),
        ];
        assert!(!active(&s, "audioSync"));
        apply(&s, enable(&s, 0, &choices), &choices).unwrap();
        let before = grant(&s, "audioSync", "a").unwrap();
        assert!(before.since > 0);
        assert!(grant(&s, "draftSync", "a").is_none());
        assert!(grant(&s, "gmailAnalysis", "b").is_none());
        assert!(grant(&s, "audioSync", "another").is_none());
        drop(s);
        let s = app(dir.path());
        assert_eq!(grant(&s, "audioSync", "a").unwrap().id, before.id);
        apply(&s, Update::Pause, &[]).unwrap();
        assert!(grant(&s, "audioSync", "a").is_none());
        assert!(!active(&s, "gmailImport"));
        assert!(apply(&s, enable(&s, 1, &choices), &choices).is_err());
        assert!(apply(&s, enable(&s, 2, &choices), &choices[..1]).is_err());
        apply(&s, enable(&s, 2, &choices[..1]), &choices).unwrap();
        assert_ne!(grant(&s, "audioSync", "a").unwrap().id, before.id);
        assert!(!active(&s, "gmailImport"));
        apply(&s, Update::Disable, &[]).unwrap();
        assert!(grant(&s, "audioSync", "a").is_none());
    }

    #[test]
    fn consent_is_profile_bound_exact_and_audited_without_arbitrary_content() {
        let da = tempdir().unwrap();
        let db = tempdir().unwrap();
        let s = app(da.path());
        let other = app(db.path());
        let choices = [
            Scope::new("gmailImport", "a", "Inbox").group("mail"),
            Scope::new("gmailImport", "b", "All").group("mail"),
        ];
        assert!(apply(&s, enable(&other, 0, &choices[..1]), &choices).is_err());
        assert!(apply(&s, enable(&s, 0, &choices), &choices).is_err());
        let fake = Scope::new("sendMail", "a", "Inbox");
        assert!(apply(&s, enable(&s, 0, &[fake]), &choices).is_err());
        let mut changed = choices[0].clone();
        changed.label = "other".into();
        assert!(apply(&s, enable(&s, 0, &[changed]), &choices).is_err());
        apply(&s, enable(&s, 0, &choices[..1]), &choices).unwrap();
        let admitted = grant(&s, "gmailImport", "a").unwrap();
        record(&s, &admitted, "completed");
        record(&s, &admitted, "private message");
        let state = Policy::load(&s).unwrap();
        assert_eq!(state.history.len(), 2);
        assert_eq!(state.history[0].event, "completed");
        assert!(active(&s, "gmailImport"));
        assert!(!active(&other, "gmailImport"));
    }

    #[test]
    fn a_late_result_keeps_the_original_approval_after_replacement() {
        let dir = tempdir().unwrap();
        let s = app(dir.path());
        allow_test(&s, "scribe", "account", 1);
        let original = grant(&s, "scribe", "account").unwrap();
        apply(&s, Update::Disable, &[]).unwrap();
        allow_test(&s, "scribe", "account", 2);
        record(&s, &original, "failed");
        let state = Policy::load(&s).unwrap();
        let logged = state.history[0].approval.as_ref().unwrap();
        assert_eq!(logged, &original.id);
        assert_ne!(logged, &state.grants[0].id);
    }

    #[tokio::test]
    async fn item_exclusions_survive_changes_and_the_phone_cannot_enable_automation() {
        let dir = tempdir().unwrap();
        let s = app(dir.path());
        let id = Uuid::new_v4();
        allow_test(&s, "scribe", "test", 0);
        set_private(&s, id, true).unwrap();
        pause_test(&s);
        assert!(private(&s, id));
        assert!(!private(&s, Uuid::new_v4()));
        let phone = Some(Extension(super::super::super::idle::FromPhone));
        assert!(
            update(State(s.clone()), phone, Json(Update::Disable))
                .await
                .is_err()
        );
        assert!(Policy::load(&s).unwrap().paused);
        fs::write(s.dir.join(FILE), b"{").unwrap();
        assert!(private(&s, id));
        assert!(!active(&s, "scribe"));
        assert!(grant(&s, "scribe", "test").is_none());
    }
}
