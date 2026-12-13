use super::*;
use digest::KeyInit;
use hmac::{Hmac, Mac};
use sha2_11::Sha256;

pub(super) const KIND: &str = "scribe";
pub(super) const ENDPOINT: &str = "https://api.elevenlabs.io/v1/speech-to-text";

#[derive(Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Mode {
    #[default]
    Automatic,
    Local,
    AllowOnce,
}

#[derive(Serialize, Deserialize)]
struct Binding {
    id: Uuid,
    salt: Uuid,
    proof: Vec<u8>,
}

struct Credential {
    key: String,
    scope: String,
}

// Unit tests never touch the real credential store, even without a fixture.
#[cfg(test)]
fn saved_key(s: &Meetings) -> Option<(String, &'static str)> {
    s.scribe_test_key
        .lock()
        .ok()?
        .clone()
        .map(|key| (key, "test"))
}

#[cfg(not(test))]
fn saved_key(_s: &Meetings) -> Option<(String, &'static str)> {
    if let Ok(key) = std::env::var("ELEVENLABS_API_KEY")
        && !key.trim().is_empty()
    {
        return Some((key, "environment"));
    }
    #[cfg(target_os = "macos")]
    {
        use security_framework::{
            item::{ItemClass, ItemSearchOptions, SearchResult},
            os::macos::keychain::{SecKeychain, SecPreferencesDomain},
        };
        let user = std::env::var("USER").ok().filter(|s| !s.is_empty())?;
        let keychains = [SecKeychain::default_for_domain(SecPreferencesDomain::User).ok()?];
        let results = ItemSearchOptions::new()
            .keychains(&keychains)
            .class(ItemClass::generic_password())
            .service("com.thezone.arca.harnessd.elevenlabs")
            .account(&user)
            .load_data(true)
            .skip_authenticated_items(true)
            .search()
            .ok()?;
        if let [SearchResult::Data(bytes)] = results.as_slice() {
            let key = String::from_utf8(bytes.clone()).ok()?;
            return (!key.trim().is_empty()).then_some((key, "keychain"));
        }
    }
    None
}

// The public scope ID is random, not a hash of the key. Rotating or removing
// an observed credential invalidates the previous scope without exposing it.
fn credential(s: &Meetings) -> Option<Credential> {
    let _lock = s.scribe_binding.lock().ok()?;
    let path = s.dir.join("scribe-binding.json");
    let Some((key, route)) = saved_key(s) else {
        let _ = fs::remove_file(path);
        return None;
    };
    let saved = read::<Binding>(&path).ok();
    let proof = |salt: Uuid| {
        let mut mac = Hmac::<Sha256>::new_from_slice(salt.as_bytes()).expect("HMAC key");
        for part in [ENDPOINT, route, &s.chat.owner, &key] {
            mac.update(&(part.len() as u64).to_be_bytes());
            mac.update(part.as_bytes());
        }
        mac.finalize().into_bytes().to_vec()
    };
    let id = match saved {
        Some(binding) if binding.proof == proof(binding.salt) => binding.id,
        _ => {
            let id = Uuid::new_v4();
            let salt = Uuid::new_v4();
            let binding = Binding {
                id,
                salt,
                proof: proof(salt),
            };
            let mut file = tempfile::NamedTempFile::new_in(&s.dir).ok()?;
            serde_json::to_writer(&mut file, &binding).ok()?;
            file.persist(path).ok()?;
            id
        }
    };
    Some(Credential {
        key,
        scope: id.to_string(),
    })
}

pub(super) async fn scopes(s: &MeetingsApp) -> Vec<auto_yes::Scope> {
    credential(s)
        .map(|c| {
            auto_yes::Scope::new(
                KIND,
                &c.scope,
                "ElevenLabs Scribe (api.elevenlabs.io); your API account may be charged",
            )
        })
        .into_iter()
        .collect()
}

pub(super) fn settings(s: &Meetings) -> Value {
    let scope = credential(s).map(|c| c.scope);
    let automatic = scope
        .as_ref()
        .is_some_and(|id| auto_yes::grant(s, KIND, id).is_some());
    json!({"scope": scope, "automatic": automatic})
}

#[derive(Serialize, Deserialize)]
pub(super) struct Automatic {
    scope: String,
    grant: String,
    admitted_at: i64,
}

#[derive(Default)]
pub(super) enum Approval {
    #[default]
    Local,
    Once(String),
    Automatic(Automatic),
}

pub(super) fn admit(s: &Meetings, id: Uuid, choice: &Choice) -> Result<Approval> {
    match choice.transcription {
        Mode::Local => {
            auto_yes::set_private(s, id, true)?;
            Ok(Approval::Local)
        }
        Mode::AllowOnce => {
            let current = credential(s).ok_or(Failure(
                "speech provider changed; review transcription options",
            ))?;
            if choice.scribe_scope.as_deref() != Some(&current.scope) {
                return Err(Failure(
                    "speech provider changed; review transcription options",
                ));
            }
            Ok(Approval::Once(current.scope))
        }
        Mode::Automatic => {
            let admitted_at = now();
            Ok(credential(s)
                .and_then(|c| {
                    let grant = auto_yes::grant(s, KIND, &c.scope)?;
                    (grant.since <= admitted_at).then_some(Approval::Automatic(Automatic {
                        scope: c.scope,
                        grant: grant.id,
                        admitted_at,
                    }))
                })
                .unwrap_or_default())
        }
    }
}

/// An automatic grant can survive a restart only if no worker started the job.
/// One-time consent lives in the current capture and queue, never on disk.
pub(super) fn queue(s: &Meetings, id: Uuid, approval: Approval) -> Result<Option<String>> {
    match approval {
        Approval::Automatic(approval) => {
            write(&approval_path(s, id), &approval)?;
            Ok(None)
        }
        Approval::Once(scope) => Ok(Some(scope)),
        Approval::Local => Ok(None),
    }
}

fn approval_path(s: &Meetings, id: Uuid) -> PathBuf {
    s.folder(id).join("scribe-approval.json")
}

pub(super) fn take(s: &Meetings, id: Uuid, phase: Phase, once: Option<String>) -> Approval {
    if phase != Phase::Queued {
        return Approval::Local;
    }
    if let Some(scope) = once {
        return Approval::Once(scope);
    }
    let path = approval_path(s, id);
    let Ok(approval) = read(&path) else {
        return Approval::Local;
    };
    if fs::remove_file(path).is_err() {
        return Approval::Local;
    }
    Approval::Automatic(approval)
}

/// Called immediately before each HTTP send, after preparing the request body.
pub(super) fn authorize(s: &Meetings, id: Uuid, approval: &Approval) -> Option<String> {
    if matches!(approval, Approval::Local) || auto_yes::private(s, id) {
        return None;
    }
    let c = credential(s)?;
    match approval {
        Approval::Once(scope) if *scope == c.scope => Some(c.key),
        Approval::Automatic(approval) if approval.scope == c.scope => {
            let grant = auto_yes::grant(s, KIND, &c.scope)?;
            (approval.grant == grant.id && approval.admitted_at >= grant.since).then_some(c.key)
        }
        _ => None,
    }
}

pub(super) fn record(s: &Meetings, approval: &Approval, outcome: &str) {
    if let Approval::Automatic(approval) = approval {
        auto_yes::record(s, KIND, &approval.scope, outcome);
    }
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Processing {
    Local,
    ElevenLabs,
    Mixed,
}

impl Processing {
    pub(super) fn record(self, m: &mut Meeting, s: &Meetings) -> Result<()> {
        let next = match m.transcription {
            Some(current) if current != self => Self::Mixed,
            _ => self,
        };
        if m.transcription != Some(next) {
            m.transcription = Some(next);
            s.save(m)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(path: &FsPath, key: &str) -> MeetingsApp {
        let s =
            super::super::tests::service_with(path, share::Share::new(Arc::new(share::Offline)));
        *s.scribe_test_key.lock().unwrap() = Some(key.into());
        s
    }

    #[tokio::test]
    async fn only_the_admitted_scope_can_survive_the_queue() {
        let temp = tempfile::tempdir().unwrap();
        let s = app(temp.path(), "dummy-key");
        let id = super::super::tests::fixture(&s).id;
        let denied = admit(&s, id, &Choice::default()).unwrap();
        let scope = scopes(&s).await.remove(0).id;
        auto_yes::allow_test(&s, KIND, &scope, 0);
        assert!(authorize(&s, id, &denied).is_none());
        let pending = admit(&s, id, &Choice::default()).unwrap();
        assert!(queue(&s, id, pending).unwrap().is_none());
        let reopened = app(temp.path(), "dummy-key");
        let resumed = take(&reopened, id, Phase::Queued, None);
        assert!(authorize(&reopened, id, &resumed).is_some());
        assert!(
            authorize(
                &reopened,
                id,
                &take(&reopened, id, Phase::Transcribing, None)
            )
            .is_none()
        );
        assert!(authorize(&reopened, id, &take(&reopened, id, Phase::Queued, None)).is_none());
        auto_yes::pause_test(&reopened);
        auto_yes::allow_test(&reopened, KIND, &scope, 0);
        assert!(authorize(&reopened, id, &resumed).is_none());
    }

    #[tokio::test]
    async fn allow_once_is_bound_to_the_credential_and_lost_on_restart() {
        let temp = tempfile::tempdir().unwrap();
        let different = tempfile::tempdir().unwrap();
        let s = app(temp.path(), "dummy-key");
        let other = app(different.path(), "dummy-key");
        let id = super::super::tests::fixture(&s).id;
        let scope = scopes(&s).await.remove(0).id;
        let choice = Choice {
            transcription: Mode::AllowOnce,
            scribe_scope: Some(scope.clone()),
            ..Choice::default()
        };
        assert!(admit(&other, id, &choice).is_err());
        let once = queue(&s, id, admit(&s, id, &choice).unwrap()).unwrap();
        assert!(authorize(&s, id, &take(&s, id, Phase::Queued, None)).is_none());
        let once = take(&s, id, Phase::Queued, once);
        assert!(authorize(&s, id, &once).is_some());
        *s.scribe_test_key.lock().unwrap() = Some("dummy-new-key".into());
        assert!(authorize(&s, id, &once).is_none());
        *s.scribe_test_key.lock().unwrap() = Some("dummy-key".into());
        assert!(authorize(&s, id, &once).is_none());
        assert!(admit(&s, id, &choice).is_err());
    }

    #[tokio::test]
    async fn a_local_choice_excludes_this_recording_without_disabling_other_recordings() {
        let temp = tempfile::tempdir().unwrap();
        let s = app(temp.path(), "dummy-key");
        let id = Uuid::new_v4();
        let other = Uuid::new_v4();
        let scope = scopes(&s).await.remove(0).id;
        auto_yes::allow_test(&s, KIND, &scope, 0);
        let pending = admit(&s, id, &Choice::default()).unwrap();
        let local = Choice {
            transcription: Mode::Local,
            ..Choice::default()
        };
        assert!(matches!(admit(&s, id, &local).unwrap(), Approval::Local));
        assert!(auto_yes::private(&s, id));
        assert!(authorize(&s, id, &pending).is_none());
        assert!(authorize(&s, other, &admit(&s, other, &Choice::default()).unwrap()).is_some());
    }
}
