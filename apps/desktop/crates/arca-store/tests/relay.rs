mod support;

use std::{
    collections::BTreeMap,
    path::Path,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering::SeqCst},
    },
    time::Duration,
};

use arca_core::secrets::{MemorySecretStore, SecretStore, SecretStoreError};
use arca_store::{
    AttachmentEntry, AttachmentStore, AttachmentTransaction, DevicePoll, DisconnectOutcome,
    JsonAttachmentStore, MeetingList, MeetingNoteSection, MeetingRead, RelayError, RelayStore,
};
use support::{
    ForbiddenResponse, GitHubFixture, LEGACY_UID, LOGIN, OTHER_REPO, PRIVATE_REPO, TOKEN,
    TOKEN_TWO, UID, attach, authorize, authorize_current,
};
use tokio::{sync::oneshot, time::advance};

#[tokio::test(start_paused = true)]
async fn picks_only_existing_private_repositories_without_reading_contents() {
    let github = Arc::new(GitHubFixture::default());
    github.paged_installations.store(true, SeqCst);
    let store = github.store(Some("fixture-client"));
    authorize(&store).await;
    let repos = store.repositories().await.unwrap();
    assert_eq!(repos.value.len(), 1);
    assert_eq!(repos.value[0].full_name, PRIVATE_REPO);
    assert_eq!(
        store
            .confirm_repository(store.generation(), "another-login", PRIVATE_REPO)
            .await,
        Err(RelayError::WrongAccount)
    );
    assert_eq!(github.content_reads.load(SeqCst), 0);
    github.off_origin_page.store(true, SeqCst);
    assert_eq!(store.repositories().await, Err(RelayError::InvalidResponse));
}

#[tokio::test(start_paused = true)]
async fn reads_only_session_files_at_the_verified_revision() {
    let github = Arc::new(GitHubFixture::default());
    let store = github.store(Some("fixture-client"));
    attach(&store).await;
    assert_eq!(github.content_reads.load(SeqCst), 0);
    let response = store.list_meetings().await.unwrap();
    assert_eq!(response.generation, store.generation());
    let MeetingList::Ready { meetings } = response.value else {
        panic!("expected ready")
    };
    assert_eq!(
        meetings
            .iter()
            .map(|meeting| meeting.uid.as_str())
            .collect::<Vec<_>>(),
        [UID, LEGACY_UID]
    );
    assert_eq!(github.content_reads.load(SeqCst), 2);
    assert_eq!(github.file_reads.load(SeqCst), 2);
    assert_eq!(github.branch_reads.load(SeqCst), 4);

    let cached = store.list_meetings().await.unwrap();
    assert_eq!(
        cached.value,
        MeetingList::Ready {
            meetings: meetings.clone()
        }
    );
    assert_eq!(github.content_reads.load(SeqCst), 2);
    assert_eq!(github.branch_reads.load(SeqCst), 5);

    let detail = store.read_meeting(UID).await.unwrap();
    let MeetingRead::Ready { meeting } = detail.value else {
        panic!("expected ready")
    };
    assert_eq!(meeting.summary, meetings[0]);
    assert_eq!(
        meeting.segments[0].speaker_name.as_deref(),
        Some("Test Speaker")
    );
    let baseline = github.file_reads.load(SeqCst);
    for uid in ["linked", "outside", "../tasks", "missing"] {
        assert_eq!(
            store.read_meeting(uid).await.unwrap().value,
            MeetingRead::Missing
        );
    }
    assert_eq!(github.file_reads.load(SeqCst), baseline);
}

#[tokio::test(start_paused = true)]
async fn refuses_every_content_read_when_identity_privacy_or_token_changes() {
    let github = Arc::new(GitHubFixture::default());
    let store = github.store(Some("fixture-client"));
    attach(&store).await;
    assert!(matches!(
        store.list_meetings().await.unwrap().value,
        MeetingList::Ready { .. }
    ));

    for (condition, reason) in [
        (&github.other_account, RelayError::WrongAccount),
        (&github.repo_now_public, RelayError::PublicRepository),
        (
            &github.unknown_repo_visibility,
            RelayError::PublicRepository,
        ),
        (&github.token_revoked, RelayError::InvalidToken),
    ] {
        let before = github.content_reads.load(SeqCst);
        condition.store(true, SeqCst);
        assert_eq!(store.list_meetings().await, Err(reason.clone()));
        assert_eq!(store.read_meeting(UID).await, Err(RelayError::NotAttached));
        assert_eq!(github.content_reads.load(SeqCst), before);
        condition.store(false, SeqCst);
        github.offline.store(true, SeqCst);
        assert_eq!(store.list_meetings().await, Err(RelayError::NotAttached));
        github.offline.store(false, SeqCst);
        attach(&store).await;
    }
}

#[tokio::test(start_paused = true)]
async fn offline_list_only_contains_summaries_from_the_current_attachment() {
    let github = Arc::new(GitHubFixture::default());
    let store = github.store(Some("fixture-client"));
    attach(&store).await;
    let MeetingList::Ready { meetings } = store.list_meetings().await.unwrap().value else {
        panic!("expected ready")
    };
    github.offline.store(true, SeqCst);
    assert_eq!(
        store.list_meetings().await.unwrap().value,
        MeetingList::Offline {
            meetings: Some(meetings)
        }
    );
    assert_eq!(
        store.read_meeting(UID).await.unwrap().value,
        MeetingRead::Offline
    );
}

#[tokio::test(start_paused = true)]
async fn missing_sessions_directory_is_explicitly_empty() {
    let github = Arc::new(GitHubFixture::default());
    let store = github.store(Some("fixture-client"));
    attach(&store).await;
    github.no_sessions.store(true, SeqCst);
    assert_eq!(
        store.list_meetings().await.unwrap().value,
        MeetingList::Empty
    );
    assert_eq!(
        store.read_meeting(UID).await.unwrap().value,
        MeetingRead::Missing
    );
}

#[tokio::test(start_paused = true)]
async fn branch_change_between_the_listing_and_a_file_stops_the_read() {
    let github = Arc::new(GitHubFixture::default());
    let store = github.store(Some("fixture-client"));
    attach(&store).await;
    github.move_branch_after_listing.store(true, SeqCst);
    assert_eq!(
        store.list_meetings().await,
        Err(RelayError::RevisionChanged)
    );
    assert_eq!(github.content_reads.load(SeqCst), 0);
    assert_eq!(github.file_reads.load(SeqCst), 0);
}

#[tokio::test(start_paused = true)]
async fn late_content_from_the_previous_account_is_neither_returned_nor_cached() {
    let github = Arc::new(GitHubFixture::default());
    let store = Arc::new(github.store(Some("fixture-client")));
    attach(&store).await;
    let (started, reached_file) = oneshot::channel();
    let (resume, paused) = oneshot::channel();
    *github.pause_file.lock().unwrap() = Some((started, paused));
    let old_read = tokio::spawn({
        let store = store.clone();
        async move { store.list_meetings().await }
    });
    reached_file.await.unwrap();
    let prior_generation = store.generation();
    assert_ne!(
        store.set_profile(Some("new-profile".into())),
        prior_generation
    );
    github.other_account.store(true, SeqCst);
    let session = store.start_device_flow(store.generation()).await.unwrap();
    advance(Duration::from_secs(session.value.interval_seconds.into())).await;
    store.poll_device_flow(store.generation()).await.unwrap();
    store
        .confirm_repository(store.generation(), LOGIN, PRIVATE_REPO)
        .await
        .unwrap();
    resume.send(()).unwrap();
    assert_eq!(old_read.await.unwrap(), Err(RelayError::Stale));
    assert_eq!(github.file_reads.load(SeqCst), 1);
    github.offline.store(true, SeqCst);
    assert_eq!(
        store.list_meetings().await.unwrap().value,
        MeetingList::Offline { meetings: None }
    );
}

#[tokio::test(start_paused = true)]
async fn device_flow_respects_poll_intervals_slow_down_and_expiry() {
    let github = Arc::new(GitHubFixture::default());
    let store = github.store(Some("fixture-client"));
    github.alternate_polls.store(true, SeqCst);
    store.set_profile(Some("fixture-profile".into()));
    let started = store.start_device_flow(store.generation()).await.unwrap();
    assert_eq!(started.value.interval_seconds, 5);
    assert_eq!(
        store
            .poll_device_flow(store.generation())
            .await
            .unwrap()
            .value,
        DevicePoll::Pending {
            interval_seconds: 5
        }
    );
    assert_eq!(github.token_polls.load(SeqCst), 0);
    advance(Duration::from_secs(5)).await;
    assert_eq!(
        store
            .poll_device_flow(store.generation())
            .await
            .unwrap()
            .value,
        DevicePoll::Pending {
            interval_seconds: 5
        }
    );
    assert_eq!(github.token_polls.load(SeqCst), 1);
    advance(Duration::from_secs(5)).await;
    assert_eq!(
        store
            .poll_device_flow(store.generation())
            .await
            .unwrap()
            .value,
        DevicePoll::Pending {
            interval_seconds: 12
        }
    );
    advance(Duration::from_secs(10)).await;
    assert_eq!(
        store
            .poll_device_flow(store.generation())
            .await
            .unwrap()
            .value,
        DevicePoll::Pending {
            interval_seconds: 2
        }
    );
    assert_eq!(github.token_polls.load(SeqCst), 2);
    advance(Duration::from_secs(2)).await;
    assert!(matches!(
        store
            .poll_device_flow(store.generation())
            .await
            .unwrap()
            .value,
        DevicePoll::Authorized { .. }
    ));

    let started = store.start_device_flow(store.generation()).await.unwrap();
    advance(Duration::from_secs(started.value.expires_in_seconds.into())).await;
    assert_eq!(
        store.poll_device_flow(store.generation()).await,
        Err(RelayError::DeviceFlowExpired)
    );
}

#[tokio::test(start_paused = true)]
async fn device_authorization_cannot_publish_after_polling_has_expired() {
    let github = Arc::new(GitHubFixture::default());
    let store = Arc::new(github.store(Some("fixture-client")));
    let started = store
        .start_device_flow(store.set_profile(Some("fixture-profile".into())))
        .await
        .unwrap();
    let (at_user, reached_user) = oneshot::channel();
    let (resume, paused) = oneshot::channel();
    *github.pause_user.lock().unwrap() = Some((at_user, paused));
    advance(Duration::from_secs(started.value.interval_seconds.into())).await;
    let generation = started.generation;
    let old_poll = tokio::spawn({
        let store = store.clone();
        async move { store.poll_device_flow(generation).await }
    });
    reached_user.await.unwrap();
    advance(Duration::from_secs(started.value.expires_in_seconds.into())).await;
    assert_eq!(
        store.poll_device_flow(generation).await,
        Err(RelayError::DeviceFlowExpired)
    );
    resume.send(()).unwrap();
    assert_eq!(old_poll.await.unwrap(), Err(RelayError::DeviceFlowExpired));
    assert_eq!(
        store
            .confirm_repository(generation, LOGIN, PRIVATE_REPO)
            .await,
        Err(RelayError::InvalidToken)
    );
}

#[tokio::test(start_paused = true)]
async fn rate_limit_signals_preserve_the_attachment_but_permission_denial_fences_it() {
    let github = Arc::new(GitHubFixture::default());
    let store = github.store(Some("fixture-client"));
    attach(&store).await;
    let generation = store.generation();
    for (forbidden, retry_after_seconds) in [
        (ForbiddenResponse::RetryAfter, Some(30)),
        (ForbiddenResponse::Exhausted, None),
        (ForbiddenResponse::Secondary, None),
    ] {
        *github.forbidden_user.lock().unwrap() = Some(forbidden);
        assert_eq!(
            store.list_meetings().await,
            Err(RelayError::RateLimited {
                retry_after_seconds
            })
        );
        assert_eq!(store.generation(), generation);
        assert_eq!(github.content_reads.load(SeqCst), 0);
    }
    *github.forbidden_user.lock().unwrap() = None;
    assert!(matches!(
        store.list_meetings().await.unwrap().value,
        MeetingList::Ready { .. }
    ));
    let prior_reads = github.content_reads.load(SeqCst);
    *github.forbidden_user.lock().unwrap() = Some(ForbiddenResponse::Permission);
    assert_eq!(store.list_meetings().await, Err(RelayError::Forbidden));
    assert_ne!(store.generation(), generation);
    assert_eq!(store.list_meetings().await, Err(RelayError::NotAttached));
    assert_eq!(github.content_reads.load(SeqCst), prior_reads);
}

#[tokio::test]
async fn an_unconfigured_build_reports_a_refusal() {
    let github = Arc::new(GitHubFixture::default());
    let store = github.store(None);
    store.set_profile(Some("fixture-profile".into()));
    assert_eq!(
        store.start_device_flow(store.generation()).await,
        Err(RelayError::NotConfigured)
    );
}

#[tokio::test(start_paused = true)]
async fn only_attachment_metadata_goes_to_disk_and_restore_revalidates() {
    let github = Arc::new(GitHubFixture::default());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("attachments.json");
    let store = github.store(Some("fixture-client")).with_persistence(
        MemorySecretStore::default(),
        JsonAttachmentStore::new(&path),
    );
    attach(&store).await;
    let contents = std::fs::read_to_string(path).unwrap();
    assert!(!contents.contains(TOKEN));
    let records: serde_json::Value = serde_json::from_str(&contents).unwrap();
    let record = &records["fixture-profile"];
    assert_eq!(record["accountLogin"], LOGIN);
    assert_eq!(record["accountId"], 100);
    assert_eq!(record["repoFullName"], PRIVATE_REPO);
    assert_eq!(record["repoId"], 1000);
    assert!(record["attachedAtUnixSeconds"].as_u64().unwrap() > 0);
    assert!(record["credentialFingerprint"].as_str().is_some());
    assert!(record["credentialSlot"].as_str().is_some());

    store.set_profile(None);
    store.set_profile(Some("fixture-profile".into()));
    assert_eq!(store.read_meeting(UID).await, Err(RelayError::NotAttached));
    github.token_revoked.store(true, SeqCst);
    assert_eq!(
        store.restore_connection(store.generation()).await,
        Err(RelayError::InvalidToken)
    );
    assert_eq!(store.list_meetings().await, Err(RelayError::NotAttached));
    github.token_revoked.store(false, SeqCst);
    assert_eq!(
        store
            .restore_connection(store.generation())
            .await
            .unwrap()
            .value
            .unwrap()
            .repository
            .full_name,
        PRIVATE_REPO
    );
    assert_eq!(github.content_reads.load(SeqCst), 0);
    store.disconnect(store.generation()).unwrap();
    assert_eq!(
        store
            .restore_connection(store.generation())
            .await
            .unwrap()
            .value,
        None
    );
}

#[tokio::test(start_paused = true)]
async fn refuses_non_directory_and_truncated_tree_before_reading_contents() {
    let github = Arc::new(GitHubFixture::default());
    let store = github.store(Some("fixture-client"));
    attach(&store).await;
    github.non_tree_sessions.store(true, SeqCst);
    assert_eq!(
        store.list_meetings().await,
        Err(RelayError::InvalidSessionsDirectory)
    );
    assert_eq!(
        store.read_meeting(UID).await,
        Err(RelayError::InvalidSessionsDirectory)
    );
    github.non_tree_sessions.store(false, SeqCst);
    github.truncate_tree.store(true, SeqCst);
    assert_eq!(store.list_meetings().await, Err(RelayError::IncompleteTree));
    assert_eq!(github.content_reads.load(SeqCst), 0);
}

#[tokio::test(start_paused = true)]
async fn public_or_discovery_refusal_fences_pending_meeting_details_and_cache() {
    let github = Arc::new(GitHubFixture::default());
    let store = Arc::new(github.store(Some("fixture-client")));
    for discovery in [false, true] {
        attach(&store).await;
        assert!(matches!(
            store.list_meetings().await.unwrap().value,
            MeetingList::Ready { .. }
        ));
        let (started, reached_file) = oneshot::channel();
        let (resume, paused) = oneshot::channel();
        *github.pause_file.lock().unwrap() = Some((started, paused));
        let read = tokio::spawn({
            let store = store.clone();
            async move { store.read_meeting(UID).await }
        });
        reached_file.await.unwrap();
        let active_generation = store.generation();
        if discovery {
            github.discovery_revoked.store(true, SeqCst);
            assert_eq!(store.repositories().await, Err(RelayError::InvalidToken));
            github.discovery_revoked.store(false, SeqCst);
        } else {
            github.repo_now_public.store(true, SeqCst);
            assert_eq!(
                store.list_meetings().await,
                Err(RelayError::PublicRepository)
            );
            github.repo_now_public.store(false, SeqCst);
        }
        assert_ne!(active_generation, store.generation());
        resume.send(()).unwrap();
        assert_eq!(read.await.unwrap(), Err(RelayError::Stale));
        github.offline.store(true, SeqCst);
        assert_eq!(store.list_meetings().await, Err(RelayError::NotAttached));
        github.offline.store(false, SeqCst);
    }
}

#[tokio::test(start_paused = true)]
async fn unsupported_inner_notes_do_not_hide_the_list_or_transcript() {
    let github = Arc::new(GitHubFixture::default());
    let store = github.store(Some("fixture-client"));
    github.malformed_note.store(true, SeqCst);
    attach(&store).await;
    let MeetingList::Ready { meetings } = store.list_meetings().await.unwrap().value else {
        panic!("expected both meetings")
    };
    assert_eq!(
        meetings
            .iter()
            .map(|meeting| meeting.uid.as_str())
            .collect::<Vec<_>>(),
        [UID, LEGACY_UID]
    );
    let MeetingRead::Ready { meeting } = store.read_meeting(UID).await.unwrap().value else {
        panic!("expected transcript")
    };
    assert_eq!(meeting.segments.len(), 2);
    assert!(meeting.decisions.is_some() && meeting.action_items.is_none());
    assert_eq!(
        meeting.omitted_note_sections,
        [MeetingNoteSection::ActionItems]
    );
}

#[tokio::test(start_paused = true)]
async fn missing_ref_requires_positive_empty_repository_evidence() {
    let github = Arc::new(GitHubFixture::default());
    let store = github.store(Some("fixture-client"));
    attach(&store).await;
    github.branch_missing.store(true, SeqCst);
    assert_eq!(
        store.list_meetings().await,
        Err(RelayError::RevisionChanged)
    );
    github.ambiguous_commit_conflict.store(true, SeqCst);
    assert_eq!(
        store.list_meetings().await,
        Err(RelayError::Http { status: 409 })
    );
    github.ambiguous_commit_conflict.store(false, SeqCst);
    github.empty_repository.store(true, SeqCst);
    assert_eq!(
        store.list_meetings().await.unwrap().value,
        MeetingList::Empty
    );
    github.commits_denied.store(true, SeqCst);
    assert_eq!(store.list_meetings().await, Err(RelayError::Forbidden));
    assert_eq!(github.commit_probes.load(SeqCst), 4);
    assert_eq!(github.content_reads.load(SeqCst), 0);
}

#[tokio::test(start_paused = true)]
async fn moved_default_branch_is_retried_once_without_following_a_redirect() {
    for redirect in [false, true] {
        let github = Arc::new(GitHubFixture::default());
        github.branch_redirect.store(redirect, SeqCst);
        let store = Arc::new(github.store(Some("fixture-client")));
        attach(&store).await;
        let (started, reached_branch) = oneshot::channel();
        let (resume, paused) = oneshot::channel();
        *github.pause_branch.lock().unwrap() = Some((started, paused));
        let read = tokio::spawn({
            let store = store.clone();
            async move { store.list_meetings().await }
        });
        reached_branch.await.unwrap();
        github.branch_renamed.store(true, SeqCst);
        resume.send(()).unwrap();
        assert!(matches!(
            read.await.unwrap().unwrap().value,
            MeetingList::Ready { .. }
        ));
        assert_eq!(github.commit_probes.load(SeqCst), 0);
        assert_eq!(github.branch_reads.load(SeqCst), 5);
    }
}

#[tokio::test(start_paused = true)]
async fn directory_entry_ceiling_refuses_before_any_file_read() {
    let github = Arc::new(GitHubFixture::default());
    let store = github.store(Some("fixture-client"));
    attach(&store).await;
    github.directory_entry_count.store(1000, SeqCst);
    assert_eq!(store.list_meetings().await, Err(RelayError::DirectoryLimit));
    assert_eq!(
        store.read_meeting(UID).await,
        Err(RelayError::DirectoryLimit)
    );
    assert_eq!(github.file_reads.load(SeqCst), 0);
    github.directory_entry_count.store(999, SeqCst);
    assert!(matches!(
        store.list_meetings().await.unwrap().value,
        MeetingList::Ready { .. }
    ));
    assert_eq!(github.file_reads.load(SeqCst), 2);
}

#[derive(Clone, Default)]
struct SharedVault {
    entries: Arc<Mutex<BTreeMap<String, String>>>,
    faults: Arc<AtomicUsize>,
}

const FAIL_AFTER_TOKEN_STAGE: usize = 1;
const FAIL_BEFORE_RECORD_COMMIT: usize = 2;
const FAIL_AFTER_RECORD_COMMIT: usize = 3;
const FAIL_RETIRING_TOKEN: usize = 4;

impl SharedVault {
    fn entries(&self) -> BTreeMap<String, String> {
        self.entries.lock().unwrap().clone()
    }
}

impl SecretStore for SharedVault {
    fn get(&self, account: &str) -> Result<Option<String>, SecretStoreError> {
        Ok(self.entries.lock().unwrap().get(account).cloned())
    }

    fn set(&self, account: &str, secret: &str) -> Result<(), SecretStoreError> {
        self.entries
            .lock()
            .unwrap()
            .insert(account.to_owned(), secret.to_owned());
        if self.faults.load(SeqCst) == FAIL_AFTER_TOKEN_STAGE {
            return Err(SecretStoreError::Unavailable);
        }
        Ok(())
    }

    fn delete(&self, account: &str) -> Result<(), SecretStoreError> {
        if self.faults.load(SeqCst) == FAIL_RETIRING_TOKEN {
            return Err(SecretStoreError::Unavailable);
        }
        self.entries.lock().unwrap().remove(account);
        Ok(())
    }
}

struct FaultAttachments {
    store: JsonAttachmentStore,
    faults: Arc<AtomicUsize>,
}

struct FaultTransaction<'a> {
    tx: Box<dyn AttachmentTransaction + 'a>,
    faults: &'a AtomicUsize,
}

impl AttachmentStore for FaultAttachments {
    fn lock(&self) -> Result<Box<dyn AttachmentTransaction + '_>, RelayError> {
        Ok(Box::new(FaultTransaction {
            tx: self.store.lock()?,
            faults: &self.faults,
        }))
    }
}

impl AttachmentTransaction for FaultTransaction<'_> {
    fn load(&self, profile: &str) -> Result<Option<AttachmentEntry>, RelayError> {
        self.tx.load(profile)
    }

    fn save(&mut self, profile: &str, record: &AttachmentEntry) -> Result<(), RelayError> {
        let fault = self.faults.load(SeqCst);
        if fault == FAIL_BEFORE_RECORD_COMMIT {
            return Err(RelayError::Persistence);
        }
        self.tx.save(profile, record)?;
        if fault == FAIL_AFTER_RECORD_COMMIT {
            return Err(RelayError::Persistence);
        }
        Ok(())
    }
}

fn persisted(github: &Arc<GitHubFixture>, path: &Path, vault: &SharedVault) -> RelayStore {
    github.store(Some("fixture-client")).with_persistence(
        vault.clone(),
        FaultAttachments {
            store: JsonAttachmentStore::new(path),
            faults: vault.faults.clone(),
        },
    )
}

#[tokio::test(start_paused = true)]
async fn vault_deletion_and_replacement_fence_even_a_working_remote_token() {
    for replace in [false, true] {
        let github = Arc::new(GitHubFixture::default());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("attachments.json");
        let vault = SharedVault::default();
        let store = persisted(&github, &path, &vault);
        attach(&store).await;
        store.list_meetings().await.unwrap();
        let slot = vault.entries().into_keys().next().unwrap();
        if replace {
            vault.set(&slot, TOKEN_TWO).unwrap();
        } else {
            vault.delete(&slot).unwrap();
        }
        let prior = store.generation();
        let reads = github.content_reads.load(SeqCst);
        assert_eq!(store.list_meetings().await, Err(RelayError::InvalidToken));
        assert_ne!(store.generation(), prior);
        assert_eq!(store.read_meeting(UID).await, Err(RelayError::NotAttached));
        assert_eq!(
            store.restore_connection(store.generation()).await,
            Err(RelayError::InvalidToken)
        );
        assert_eq!(github.content_reads.load(SeqCst), reads);
    }
}

#[tokio::test(start_paused = true)]
async fn delayed_mutations_cannot_modify_a_different_profiles_credentials() {
    let github = Arc::new(GitHubFixture::default());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("attachments.json");
    let vault = SharedVault::default();
    let store = persisted(&github, &path, &vault);
    attach(&store).await;
    let first_generation = store.generation();
    store.set_profile(Some("second-profile".into()));
    github.issue_second_token.store(true, SeqCst);
    authorize_current(&store).await;
    store
        .confirm_repository(store.generation(), LOGIN, OTHER_REPO)
        .await
        .unwrap();
    let saved = vault.entries();
    assert_eq!(
        saved.values().map(String::as_str).collect::<Vec<_>>(),
        [TOKEN, TOKEN_TWO]
    );
    assert_eq!(store.disconnect(first_generation), Err(RelayError::Stale));
    assert_eq!(
        store.cancel_device_flow(first_generation),
        Err(RelayError::Stale)
    );
    assert_eq!(
        store.start_device_flow(first_generation).await,
        Err(RelayError::Stale)
    );
    assert_eq!(
        store.poll_device_flow(first_generation).await,
        Err(RelayError::Stale)
    );
    assert_eq!(
        store.restore_connection(first_generation).await,
        Err(RelayError::Stale)
    );
    assert_eq!(
        store
            .confirm_repository(first_generation, LOGIN, PRIVATE_REPO)
            .await,
        Err(RelayError::Stale)
    );
    assert_eq!(vault.entries(), saved);
    assert_eq!(
        store
            .restore_connection(store.generation())
            .await
            .unwrap()
            .value
            .unwrap()
            .repository
            .full_name,
        OTHER_REPO
    );
    store.set_profile(Some("fixture-profile".into()));
    assert_eq!(
        store
            .restore_connection(store.generation())
            .await
            .unwrap()
            .value
            .unwrap()
            .repository
            .full_name,
        PRIVATE_REPO
    );
}

#[tokio::test(start_paused = true)]
async fn local_disconnect_of_the_active_owner_works_offline_and_fences_cached_meetings() {
    let github = Arc::new(GitHubFixture::default());
    let dir = tempfile::tempdir().unwrap();
    let vault = SharedVault::default();
    let store = persisted(&github, &dir.path().join("attachments.json"), &vault);
    attach(&store).await;
    store.list_meetings().await.unwrap();
    github.offline.store(true, SeqCst);
    let requests = github.requests.load(SeqCst);
    let generation = store.generation();
    let owner = "fixture-profile";
    let observed = store.inspect_local(owner).unwrap();
    let display = observed.connection().unwrap();
    assert_eq!(display.account.login, LOGIN);
    assert_eq!(display.repository.full_name, PRIVATE_REPO);
    assert!(!observed.cleanup_pending());
    assert_eq!(
        store.disconnect_local(owner, observed),
        Ok(DisconnectOutcome::Disconnected)
    );
    assert_ne!(store.generation(), generation);
    assert_eq!(store.list_meetings().await, Err(RelayError::NotAttached));
    assert!(vault.entries().is_empty());
    let disconnected = store.inspect_local(owner).unwrap();
    assert!(disconnected.connection().is_none());
    assert_eq!(
        store.disconnect_local(owner, disconnected),
        Ok(DisconnectOutcome::AlreadyDisconnected)
    );
    assert_eq!(github.requests.load(SeqCst), requests);
}

#[tokio::test(start_paused = true)]
async fn delayed_local_disconnect_noop_preserves_new_authorization() {
    for previously_disconnected in [false, true] {
        let github = Arc::new(GitHubFixture::default());
        let dir = tempfile::tempdir().unwrap();
        let vault = SharedVault::default();
        let store = persisted(&github, &dir.path().join("attachments.json"), &vault);
        let owner = "fixture-profile";
        store.set_profile(Some(owner.into()));
        if previously_disconnected {
            attach(&store).await;
            store.disconnect(store.generation()).unwrap();
        }
        let observed = store.inspect_local(owner).unwrap();
        assert!(observed.connection().is_none());
        authorize_current(&store).await;
        let generation = store.generation();
        let requests = github.requests.load(SeqCst);
        assert_eq!(
            store.disconnect_local(owner, observed),
            Ok(DisconnectOutcome::AlreadyDisconnected)
        );
        assert_eq!(store.generation(), generation);
        assert_eq!(github.requests.load(SeqCst), requests);
        let confirmed = store
            .confirm_repository(generation, LOGIN, PRIVATE_REPO)
            .await
            .unwrap();
        assert_eq!(confirmed.value.repository.full_name, PRIVATE_REPO);
    }
}

#[tokio::test(start_paused = true)]
async fn acknowledging_a_newer_disconnect_allows_the_old_handle_to_reattach() {
    let github = Arc::new(GitHubFixture::default());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("attachments.json");
    let vault = SharedVault::default();
    let owner = "fixture-profile";
    let first = persisted(&github, &path, &vault);
    attach(&first).await;
    let generation = first.generation();
    let second = persisted(&github, &path, &vault);
    let second_generation = second.set_profile(Some(owner.into()));
    second.restore_connection(second_generation).await.unwrap();
    second.disconnect(second.generation()).unwrap();

    let requests = github.requests.load(SeqCst);
    let observed = first.inspect_local(owner).unwrap();
    assert!(observed.connection().is_none());
    assert_eq!(
        first.disconnect_local(owner, observed),
        Ok(DisconnectOutcome::AlreadyDisconnected)
    );
    let acknowledged_generation = first.generation();
    assert_eq!(github.requests.load(SeqCst), requests);
    github.issue_second_token.store(true, SeqCst);
    authorize_current(&first).await;
    let reattached = first
        .confirm_repository(first.generation(), LOGIN, OTHER_REPO)
        .await
        .unwrap();
    assert_eq!(reattached.value.repository.full_name, OTHER_REPO);
    assert_ne!(acknowledged_generation, generation);
    assert_eq!(
        vault
            .entries()
            .values()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        [TOKEN_TWO]
    );
}

#[tokio::test(start_paused = true)]
async fn local_disconnect_after_account_change_only_touches_the_old_owner() {
    let github = Arc::new(GitHubFixture::default());
    let dir = tempfile::tempdir().unwrap();
    let vault = SharedVault::default();
    let store = persisted(&github, &dir.path().join("attachments.json"), &vault);
    attach(&store).await;
    let old_owner = "fixture-profile";
    let new_owner = "new-owner";
    let observed = store.inspect_local(old_owner).unwrap();
    store.set_profile(Some(new_owner.into()));
    github.issue_second_token.store(true, SeqCst);
    authorize_current(&store).await;
    store
        .confirm_repository(store.generation(), LOGIN, OTHER_REPO)
        .await
        .unwrap();
    let generation = store.generation();
    let requests = github.requests.load(SeqCst);
    github.offline.store(true, SeqCst);
    assert_eq!(
        store.disconnect_local(old_owner, observed),
        Ok(DisconnectOutcome::Disconnected)
    );
    assert_eq!(store.generation(), generation);
    assert_eq!(
        vault
            .entries()
            .values()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        [TOKEN_TWO]
    );
    assert!(
        store
            .inspect_local(old_owner)
            .unwrap()
            .connection()
            .is_none()
    );
    assert_eq!(
        store
            .inspect_local(new_owner)
            .unwrap()
            .connection()
            .unwrap()
            .repository
            .full_name,
        OTHER_REPO
    );
    assert_eq!(github.requests.load(SeqCst), requests);
}

#[tokio::test(start_paused = true)]
async fn local_disconnect_refuses_a_stale_or_wrong_owner_observation() {
    let github = Arc::new(GitHubFixture::default());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("attachments.json");
    let vault = SharedVault::default();
    let owner = "fixture-profile";
    let first = persisted(&github, &path, &vault);
    attach(&first).await;
    let observed = first.inspect_local(owner).unwrap();
    let second = persisted(&github, &path, &vault);
    second.set_profile(Some(owner.into()));
    github.issue_second_token.store(true, SeqCst);
    authorize_current(&second).await;
    second
        .confirm_repository(second.generation(), LOGIN, OTHER_REPO)
        .await
        .unwrap();
    let requests = github.requests.load(SeqCst);
    github.offline.store(true, SeqCst);
    let generation = first.generation();
    assert_eq!(
        first.disconnect_local(owner, observed),
        Err(RelayError::Stale)
    );
    let never_attached = first.inspect_local("one-owner").unwrap();
    assert_eq!(
        first.disconnect_local("another-owner", never_attached),
        Err(RelayError::Stale)
    );
    assert_eq!(first.generation(), generation);
    assert_eq!(
        vault
            .entries()
            .values()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        [TOKEN_TWO]
    );
    assert_eq!(
        first
            .inspect_local(owner)
            .unwrap()
            .connection()
            .unwrap()
            .repository
            .full_name,
        OTHER_REPO
    );
    assert_eq!(github.requests.load(SeqCst), requests);
}

#[tokio::test(start_paused = true)]
async fn local_disconnect_reobservation_retries_vault_cleanup_offline() {
    let github = Arc::new(GitHubFixture::default());
    let dir = tempfile::tempdir().unwrap();
    let vault = SharedVault::default();
    let store = persisted(&github, &dir.path().join("attachments.json"), &vault);
    attach(&store).await;
    let owner = "fixture-profile";
    let requests = github.requests.load(SeqCst);
    github.offline.store(true, SeqCst);
    let observed = store.inspect_local(owner).unwrap();
    vault.faults.store(FAIL_RETIRING_TOKEN, SeqCst);
    assert_eq!(
        store.disconnect_local(owner, observed.clone()),
        Err(RelayError::Persistence)
    );
    assert!(!vault.entries().is_empty());
    let pending = store.inspect_local(owner).unwrap();
    assert!(pending.connection().is_none());
    assert!(pending.cleanup_pending());
    vault.faults.store(0, SeqCst);
    assert_eq!(
        store.disconnect_local(owner, observed),
        Err(RelayError::Stale)
    );
    assert_eq!(
        store.disconnect_local(owner, pending),
        Ok(DisconnectOutcome::CleanupCompleted)
    );
    assert!(vault.entries().is_empty());
    assert!(!store.inspect_local(owner).unwrap().cleanup_pending());
    assert_eq!(github.requests.load(SeqCst), requests);
}

#[tokio::test(start_paused = true)]
async fn a_stale_disconnect_cannot_delete_a_newer_confirmation_for_the_same_profile() {
    let github = Arc::new(GitHubFixture::default());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("attachments.json");
    let vault = SharedVault::default();
    let first = persisted(&github, &path, &vault);
    attach(&first).await;
    let old_generation = first.generation();
    let second = persisted(&github, &path, &vault);
    second.set_profile(Some("fixture-profile".into()));
    github.issue_second_token.store(true, SeqCst);
    authorize_current(&second).await;
    second
        .confirm_repository(second.generation(), LOGIN, OTHER_REPO)
        .await
        .unwrap();
    assert_eq!(first.disconnect(old_generation), Err(RelayError::Stale));
    assert_newer_pair_is_intact(&second, &vault).await;
}

#[tokio::test(start_paused = true)]
async fn fresh_oauth_cannot_overwrite_a_competing_confirmation_from_present_or_absent() {
    for previously_attached in [false, true] {
        let github = Arc::new(GitHubFixture::default());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("attachments.json");
        let vault = SharedVault::default();
        let first = Arc::new(persisted(&github, &path, &vault));
        if previously_attached {
            attach(&first).await;
        } else {
            first.set_profile(Some("fixture-profile".into()));
        }
        authorize_current(&first).await;
        let (at_branch, reached_branch) = oneshot::channel();
        let (resume, paused) = oneshot::channel();
        *github.pause_branch.lock().unwrap() = Some((at_branch, paused));
        let pending = tokio::spawn({
            let first = first.clone();
            async move {
                first
                    .confirm_repository(first.generation(), LOGIN, PRIVATE_REPO)
                    .await
            }
        });
        reached_branch.await.unwrap();
        let second = persisted(&github, &path, &vault);
        second.set_profile(Some("fixture-profile".into()));
        github.issue_second_token.store(true, SeqCst);
        authorize_current(&second).await;
        second
            .confirm_repository(second.generation(), LOGIN, OTHER_REPO)
            .await
            .unwrap();
        resume.send(()).unwrap();
        assert_eq!(pending.await.unwrap(), Err(RelayError::Stale));
        assert_newer_pair_is_intact(&second, &vault).await;
    }
}

async fn assert_newer_pair_is_intact(store: &RelayStore, vault: &SharedVault) {
    let restored = store
        .restore_connection(store.generation())
        .await
        .unwrap()
        .value
        .unwrap();
    assert_eq!(restored.repository.full_name, OTHER_REPO);
    assert_eq!(
        vault
            .entries()
            .values()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        [TOKEN_TWO]
    );
}

#[tokio::test(start_paused = true)]
async fn late_confirmation_cannot_undo_a_competing_attach_then_disconnect() {
    let github = Arc::new(GitHubFixture::default());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("attachments.json");
    let vault = SharedVault::default();
    let first = Arc::new(persisted(&github, &path, &vault));
    first.set_profile(Some("fixture-profile".into()));
    authorize_current(&first).await;
    let (at_branch, reached_branch) = oneshot::channel();
    let (resume, paused) = oneshot::channel();
    *github.pause_branch.lock().unwrap() = Some((at_branch, paused));
    let late = tokio::spawn({
        let first = first.clone();
        async move {
            first
                .confirm_repository(first.generation(), LOGIN, PRIVATE_REPO)
                .await
        }
    });
    reached_branch.await.unwrap();
    github.issue_second_token.store(true, SeqCst);
    let second = persisted(&github, &path, &vault);
    second.set_profile(Some("fixture-profile".into()));
    authorize_current(&second).await;
    second
        .confirm_repository(second.generation(), LOGIN, OTHER_REPO)
        .await
        .unwrap();
    second.disconnect(second.generation()).unwrap();
    resume.send(()).unwrap();
    assert_eq!(late.await.unwrap(), Err(RelayError::Stale));
    assert!(vault.entries().is_empty());
    assert_eq!(
        second
            .restore_connection(second.generation())
            .await
            .unwrap()
            .value,
        None
    );
}

#[tokio::test(start_paused = true)]
async fn retrying_disconnect_retires_tokens_after_a_transient_vault_failure() {
    for restart in [false, true] {
        let github = Arc::new(GitHubFixture::default());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("attachments.json");
        let vault = SharedVault::default();
        let store = persisted(&github, &path, &vault);
        attach(&store).await;
        let load = || {
            JsonAttachmentStore::new(&path)
                .lock()
                .unwrap()
                .load("fixture-profile")
                .unwrap()
                .unwrap()
        };
        let AttachmentEntry::Attached(before) = load() else {
            panic!("expected attached entry")
        };
        vault.faults.store(FAIL_RETIRING_TOKEN, SeqCst);
        assert_eq!(
            store.disconnect(store.generation()),
            Err(RelayError::Persistence)
        );
        let version = before.version + 1;
        assert_eq!(
            load(),
            AttachmentEntry::Disconnected {
                version,
                cleanup_pending: true
            }
        );
        assert!(!vault.entries().is_empty());
        assert_eq!(store.list_meetings().await, Err(RelayError::NotAttached));
        vault.faults.store(0, SeqCst);
        let store = if restart {
            drop(store);
            let reopened = persisted(&github, &path, &vault);
            reopened.set_profile(Some("fixture-profile".into()));
            reopened
        } else {
            store
        };
        store.disconnect(store.generation()).unwrap();
        assert!(vault.entries().is_empty());
        let clean = AttachmentEntry::Disconnected {
            version,
            cleanup_pending: false,
        };
        assert_eq!(load(), clean);
        store.disconnect(store.generation()).unwrap();
        assert_eq!(load(), clean);
        assert_eq!(
            store
                .restore_connection(store.generation())
                .await
                .unwrap()
                .value,
            None
        );
    }
}

#[tokio::test(start_paused = true)]
async fn a_disconnect_retry_never_deletes_a_newer_confirmation() {
    let github = Arc::new(GitHubFixture::default());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("attachments.json");
    let vault = SharedVault::default();
    let first = persisted(&github, &path, &vault);
    attach(&first).await;
    vault.faults.store(FAIL_RETIRING_TOKEN, SeqCst);
    assert_eq!(
        first.disconnect(first.generation()),
        Err(RelayError::Persistence)
    );
    vault.faults.store(0, SeqCst);
    let second = persisted(&github, &path, &vault);
    second.set_profile(Some("fixture-profile".into()));
    github.issue_second_token.store(true, SeqCst);
    authorize_current(&second).await;
    second
        .confirm_repository(second.generation(), LOGIN, OTHER_REPO)
        .await
        .unwrap();
    assert_eq!(first.disconnect(first.generation()), Err(RelayError::Stale));
    assert_newer_pair_is_intact(&second, &vault).await;
}

#[tokio::test(start_paused = true)]
async fn restoring_a_clean_disconnected_version_cleans_an_interrupted_reattach() {
    let github = Arc::new(GitHubFixture::default());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("attachments.json");
    let vault = SharedVault::default();
    let store = persisted(&github, &path, &vault);
    attach(&store).await;
    store.disconnect(store.generation()).unwrap();
    authorize_current(&store).await;
    vault.faults.store(FAIL_BEFORE_RECORD_COMMIT, SeqCst);
    assert_eq!(
        store
            .confirm_repository(store.generation(), LOGIN, OTHER_REPO)
            .await,
        Err(RelayError::Persistence)
    );
    assert!(!vault.entries().is_empty());
    drop(store);
    vault.faults.store(0, SeqCst);
    let reopened = persisted(&github, &path, &vault);
    let generation = reopened.set_profile(Some("fixture-profile".into()));
    assert_eq!(
        reopened.restore_connection(generation).await.unwrap().value,
        None
    );
    assert!(vault.entries().is_empty());
}

#[tokio::test(start_paused = true)]
async fn restart_recovers_only_pairs_confirmed_together_at_each_failure_point() {
    for fault in [
        FAIL_AFTER_TOKEN_STAGE,
        FAIL_BEFORE_RECORD_COMMIT,
        FAIL_AFTER_RECORD_COMMIT,
        FAIL_RETIRING_TOKEN,
    ] {
        let github = Arc::new(GitHubFixture::default());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("attachments.json");
        let vault = SharedVault::default();
        let store = persisted(&github, &path, &vault);
        attach(&store).await;
        github.issue_second_token.store(true, SeqCst);
        authorize_current(&store).await;
        vault.faults.store(fault, SeqCst);
        assert_eq!(
            store
                .confirm_repository(store.generation(), LOGIN, OTHER_REPO)
                .await,
            Err(RelayError::Persistence)
        );
        drop(store);
        assert_eq!(vault.entries().len(), 2);
        vault.faults.store(0, SeqCst);
        let restarted = persisted(&github, &path, &vault);
        let generation = restarted.set_profile(Some("fixture-profile".into()));
        let restored = restarted
            .restore_connection(generation)
            .await
            .unwrap()
            .value
            .unwrap();
        let expected = if fault < FAIL_AFTER_RECORD_COMMIT {
            (PRIVATE_REPO, TOKEN)
        } else {
            (OTHER_REPO, TOKEN_TWO)
        };
        assert_eq!(restored.repository.full_name, expected.0);
        assert_eq!(
            vault
                .entries()
                .values()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            [expected.1]
        );
    }
}

#[tokio::test(start_paused = true)]
async fn switching_profile_during_cached_verification_or_restore_discards_the_result() {
    let github = Arc::new(GitHubFixture::default());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("attachments.json");
    let vault = SharedVault::default();
    let store = Arc::new(persisted(&github, &path, &vault));
    attach(&store).await;
    store.list_meetings().await.unwrap();
    let original_reads = github.content_reads.load(SeqCst);
    for restore in [false, true] {
        let (started, reached_branch) = oneshot::channel();
        let (resume, paused) = oneshot::channel();
        *github.pause_branch.lock().unwrap() = Some((started, paused));
        let response = tokio::spawn({
            let store = store.clone();
            async move {
                if restore {
                    store
                        .restore_connection(store.generation())
                        .await
                        .map(|_| ())
                } else {
                    store.list_meetings().await.map(|_| ())
                }
            }
        });
        reached_branch.await.unwrap();
        let generation = store.set_profile(Some("second-profile".into()));
        resume.send(()).unwrap();
        assert_eq!(response.await.unwrap(), Err(RelayError::Stale));
        assert_eq!(
            store.restore_connection(generation).await.unwrap().value,
            None
        );
        assert_eq!(store.list_meetings().await, Err(RelayError::NotAttached));
        store.set_profile(Some("fixture-profile".into()));
    }
    assert_eq!(github.content_reads.load(SeqCst), original_reads);
}

#[tokio::test(start_paused = true)]
async fn a_vault_change_during_restore_or_a_cached_probe_prevents_publication() {
    for restore in [false, true] {
        let github = Arc::new(GitHubFixture::default());
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("attachments.json");
        let vault = SharedVault::default();
        let store = Arc::new(persisted(&github, &path, &vault));
        attach(&store).await;
        store.list_meetings().await.unwrap();
        let before = github.content_reads.load(SeqCst);
        let (started, reached_branch) = oneshot::channel();
        let (resume, paused) = oneshot::channel();
        *github.pause_branch.lock().unwrap() = Some((started, paused));
        let read = tokio::spawn({
            let store = store.clone();
            async move {
                if restore {
                    store
                        .restore_connection(store.generation())
                        .await
                        .map(|_| ())
                } else {
                    store.list_meetings().await.map(|_| ())
                }
            }
        });
        reached_branch.await.unwrap();
        let slot = vault.entries().into_keys().next().unwrap();
        vault.set(&slot, TOKEN_TWO).unwrap();
        resume.send(()).unwrap();
        assert_eq!(read.await.unwrap(), Err(RelayError::InvalidToken));
        assert_eq!(store.list_meetings().await, Err(RelayError::NotAttached));
        assert_eq!(github.content_reads.load(SeqCst), before);
    }
}

#[tokio::test(start_paused = true)]
async fn an_independent_store_disconnect_fences_the_first_store() {
    let github = Arc::new(GitHubFixture::default());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("attachments.json");
    let vault = SharedVault::default();
    let first = Arc::new(persisted(&github, &path, &vault));
    attach(&first).await;
    let second = persisted(&github, &path, &vault);
    let generation = second.set_profile(Some("fixture-profile".into()));
    second.restore_connection(generation).await.unwrap();
    let (started, reached_file) = oneshot::channel();
    let (resume, paused) = oneshot::channel();
    *github.pause_file.lock().unwrap() = Some((started, paused));
    let read = tokio::spawn({
        let first = first.clone();
        async move { first.read_meeting(UID).await }
    });
    reached_file.await.unwrap();
    second.disconnect(second.generation()).unwrap();
    resume.send(()).unwrap();
    assert_eq!(read.await.unwrap(), Err(RelayError::InvalidToken));
    assert_eq!(first.list_meetings().await, Err(RelayError::NotAttached));
}

#[cfg(unix)]
#[tokio::test(start_paused = true)]
async fn attachment_files_are_private_on_write_and_replacement() {
    use std::os::unix::fs::PermissionsExt;
    let github = Arc::new(GitHubFixture::default());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("attachments.json");
    let vault = SharedVault::default();
    let store = persisted(&github, &path, &vault);
    attach(&store).await;
    let file_mode = || std::fs::metadata(&path).unwrap().permissions().mode() & 0o077;
    assert_eq!(file_mode(), 0);
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o644)).unwrap();
    store
        .confirm_repository(store.generation(), LOGIN, OTHER_REPO)
        .await
        .unwrap();
    assert_eq!(file_mode(), 0);
}

#[tokio::test(start_paused = true)]
async fn independent_json_handles_serialize_updates_and_preserve_other_profiles() {
    let github = Arc::new(GitHubFixture::default());
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("attachments.json");
    let store = persisted(&github, &path, &SharedVault::default());
    attach(&store).await;
    let first = JsonAttachmentStore::new(&path);
    let second = JsonAttachmentStore::new(&path);
    let snapshot = first.lock().unwrap();
    let advisory_lock = dir.path().join("attachments.json.lock");
    let another_descriptor = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(advisory_lock)
        .unwrap();
    assert!(matches!(
        another_descriptor.try_lock(),
        Err(std::fs::TryLockError::WouldBlock)
    ));
    let record = snapshot.load("fixture-profile").unwrap().unwrap();
    drop(snapshot);
    let disconnected = AttachmentEntry::Disconnected {
        version: 2,
        cleanup_pending: false,
    };
    std::thread::scope(|threads| {
        threads.spawn(|| {
            first
                .lock()
                .unwrap()
                .save("fixture-profile", &disconnected)
                .unwrap()
        });
        threads.spawn(|| {
            second
                .lock()
                .unwrap()
                .save("second-profile", &record)
                .unwrap()
        });
    });
    let final_snapshot = first.lock().unwrap();
    assert_eq!(
        final_snapshot.load("fixture-profile").unwrap(),
        Some(disconnected)
    );
    assert_eq!(final_snapshot.load("second-profile").unwrap(), Some(record));
}
