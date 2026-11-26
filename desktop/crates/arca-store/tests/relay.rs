mod support;

use std::{
    sync::{Arc, atomic::Ordering::SeqCst},
    time::Duration,
};

use arca_core::secrets::MemorySecretStore;
use arca_store::{DevicePoll, JsonAttachmentStore, MeetingList, MeetingRead, RelayError};
use support::{GitHubFixture, LEGACY_UID, LOGIN, PRIVATE_REPO, TOKEN, UID, attach, authorize};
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
            .confirm_repository("another-login", PRIVATE_REPO)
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
    assert_eq!(github.content_reads.load(SeqCst), 3);
    assert_eq!(github.file_reads.load(SeqCst), 2);
    assert_eq!(github.branch_reads.load(SeqCst), 4);

    let cached = store.list_meetings().await.unwrap();
    assert_eq!(
        cached.value,
        MeetingList::Ready {
            meetings: meetings.clone()
        }
    );
    assert_eq!(github.content_reads.load(SeqCst), 3);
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
    let original = github.content_reads.load(SeqCst);

    for (condition, reason) in [
        (&github.other_account, RelayError::WrongAccount),
        (&github.repo_now_public, RelayError::PublicRepository),
        (&github.token_revoked, RelayError::InvalidToken),
    ] {
        condition.store(true, SeqCst);
        assert_eq!(store.list_meetings().await, Err(reason.clone()));
        assert_eq!(store.read_meeting(UID).await, Err(reason));
        assert_eq!(github.content_reads.load(SeqCst), original);
        condition.store(false, SeqCst);
        github.offline.store(true, SeqCst);
        assert_eq!(
            store.list_meetings().await.unwrap().value,
            MeetingList::Offline { meetings: None }
        );
        github.offline.store(false, SeqCst);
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
    assert_eq!(github.content_reads.load(SeqCst), 1);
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
    let session = store.start_device_flow().await.unwrap();
    advance(Duration::from_secs(session.value.interval_seconds.into())).await;
    store.poll_device_flow().await.unwrap();
    store.confirm_repository(LOGIN, PRIVATE_REPO).await.unwrap();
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
    let started = store.start_device_flow().await.unwrap();
    assert_eq!(started.value.interval_seconds, 5);
    assert_eq!(
        store.poll_device_flow().await.unwrap().value,
        DevicePoll::Pending {
            interval_seconds: 5
        }
    );
    assert_eq!(github.token_polls.load(SeqCst), 0);
    advance(Duration::from_secs(5)).await;
    assert_eq!(
        store.poll_device_flow().await.unwrap().value,
        DevicePoll::Pending {
            interval_seconds: 5
        }
    );
    assert_eq!(github.token_polls.load(SeqCst), 1);
    advance(Duration::from_secs(5)).await;
    assert_eq!(
        store.poll_device_flow().await.unwrap().value,
        DevicePoll::Pending {
            interval_seconds: 12
        }
    );
    advance(Duration::from_secs(10)).await;
    assert_eq!(
        store.poll_device_flow().await.unwrap().value,
        DevicePoll::Pending {
            interval_seconds: 2
        }
    );
    assert_eq!(github.token_polls.load(SeqCst), 2);
    advance(Duration::from_secs(2)).await;
    assert!(matches!(
        store.poll_device_flow().await.unwrap().value,
        DevicePoll::Authorized { .. }
    ));

    let started = store.start_device_flow().await.unwrap();
    advance(Duration::from_secs(started.value.expires_in_seconds.into())).await;
    assert_eq!(
        store.poll_device_flow().await,
        Err(RelayError::DeviceFlowExpired)
    );
}

#[tokio::test]
async fn an_unconfigured_build_reports_a_refusal() {
    let github = Arc::new(GitHubFixture::default());
    let store = github.store(None);
    store.set_profile(Some("fixture-profile".into()));
    assert_eq!(
        store.start_device_flow().await,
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
    assert_eq!(record.as_object().unwrap().len(), 5);

    store.set_profile(None);
    store.set_profile(Some("fixture-profile".into()));
    assert_eq!(store.read_meeting(UID).await, Err(RelayError::NotAttached));
    github.token_revoked.store(true, SeqCst);
    assert_eq!(
        store.restore_connection().await,
        Err(RelayError::InvalidToken)
    );
    assert_eq!(store.list_meetings().await, Err(RelayError::NotAttached));
    github.token_revoked.store(false, SeqCst);
    assert_eq!(
        store
            .restore_connection()
            .await
            .unwrap()
            .value
            .unwrap()
            .repository
            .full_name,
        PRIVATE_REPO
    );
    assert_eq!(github.content_reads.load(SeqCst), 0);
    store.disconnect().unwrap();
    assert_eq!(store.restore_connection().await.unwrap().value, None);
}
