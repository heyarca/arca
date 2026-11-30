use std::fs;

use arca_brain::BrainStore;
use arca_connectors::{Connectors, Item, Kind, ReadError, Recordings, Source};
use serde_json::{Value, json};

struct Denied;

impl Source for Denied {
    fn read(&self) -> Result<Vec<Item>, ReadError> {
        Err(ReadError::NotAuthorized)
    }
}

#[test]
fn calendar_without_access_does_not_create_brain() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("brain.sqlite");
    let connectors = Connectors::new(db.clone(), Box::new(Denied), Box::new(Denied));
    let status = connectors.sync(Kind::Calendar);
    assert_eq!(status.status, "needs_auth");
    assert_eq!(status.detail, "not authorized");
    assert_eq!(status.imported, 0);
    assert!(!db.exists());
}

#[test]
fn recordings_resync_and_revision_preserve_candidates_without_promises() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("recordings");
    fs::create_dir_all(root.join("accounts/one")).unwrap();
    let db = dir.path().join("brain.sqlite");
    let file = root.join("accounts/one/fixture.recording.json");
    let mut fixture = json!({
        "id":"recording-1", "state":"ready", "title":"정기 회의",
        "createdAt":"2026-11-26T12:00:00Z", "transcript":"정기회의 전사입니다",
        "participants":[{"name":"김일정","email":"fixture@example.test"}],
        "actionItems":[{"text":"서류 정리","assigneeName":"김일정","otp":123456}]
    });
    fs::write(&file, fixture.to_string()).unwrap();
    let service = || {
        Connectors::new(
            db.clone(),
            Box::new(Recordings {
                root: root.clone(),
                owner: "one".into(),
            }),
            Box::new(Denied),
        )
    };
    let connectors = service();
    assert_eq!(connectors.status()[0].status, "needs_auth");
    assert_eq!(connectors.sync(Kind::Recordings).imported, 1);
    assert_eq!(service().sync(Kind::Recordings).imported, 0);
    fixture["transcript"] = Value::String(
        "수정된 정기회의\nPassword: sample-password\nOTP 123456\nsk-proj-fixtureOnly1234567890"
            .into(),
    );
    fs::write(&file, fixture.to_string()).unwrap();
    assert_eq!(connectors.sync(Kind::Recordings).imported, 1);
    assert_eq!(connectors.status()[0].status, "connected");

    let brain = BrainStore::open(&db).unwrap();
    assert_eq!(brain.list_people().unwrap().len(), 1);
    let hits = brain.search_documents("정기회의").unwrap();
    assert_eq!(hits.len(), 2);
    for hit in hits {
        let event = brain.get_event(&hit.event_id).unwrap();
        let candidates = &event.source_ref["actionItemCandidates"];
        assert_eq!(candidates[0]["text"], "서류 정리");
        assert!(candidates[0].get("otp").is_none());
    }
    for secret in ["sample-password", "123456", "fixtureOnly1234567890"] {
        assert!(brain.search_documents(secret).unwrap().is_empty());
    }
    assert!(brain.list_promises(None).unwrap().is_empty());
}

#[test]
fn swiftdata_reads_ready_sessions_and_only_final_segments() {
    let dir = tempfile::tempdir().unwrap();
    let account = dir.path().join("accounts/one");
    fs::create_dir_all(&account).unwrap();
    fs::create_dir_all(dir.path().join("accounts/two")).unwrap();
    fs::write(
        dir.path().join("accounts/two/arca.store"),
        b"not a database",
    )
    .unwrap();
    fs::write(dir.path().join("legacy.recording.json"), b"not JSON").unwrap();
    let store = account.join("arca.store");
    let fixture = rusqlite::Connection::open(&store).unwrap();
    fixture
        .execute_batch(
            "
        CREATE TABLE ZRECORDINGSESSION(Z_PK, ZDIRECTORYNAME, ZCREATEDAT, ZTITLE,
            ZPARTICIPANTSJSON, ZNOTE, ZSTATERAW, ZUPDATEDAT);
        CREATE TABLE ZSESSIONNOTE(Z_PK, ZACTIONITEMSJSON, ZSUMMARYMARKDOWN, ZENHANCEDMARKDOWN);
        CREATE TABLE ZSTOREDSEGMENT(Z_PK, Z1SEGMENTS, ZISFINAL, ZSTART, ZTEXT);
        INSERT INTO ZRECORDINGSESSION VALUES (1,'session-1',1.0,'title','[]',1,'ready',2.0),
            (2,'session-2',1.0,'draft','[]',NULL,'recording',2.0);
        INSERT INTO ZSESSIONNOTE VALUES (1,'[]',NULL,'summary');
        INSERT INTO ZSTOREDSEGMENT VALUES (1,1,1,2.0,'second'),(2,1,0,3.0,'draft'),
            (3,1,1,1.0,'first');
    ",
        )
        .unwrap();
    drop(fixture);
    let before = fs::read(&store).unwrap();
    let recordings = |owner: &str| Recordings {
        root: dir.path().into(),
        owner: owner.into(),
    };
    for owner in ["local", "", "../one", ".", "default", "missing"] {
        assert!(matches!(
            recordings(owner).read(),
            Err(ReadError::NotAuthorized)
        ));
    }
    let batch = recordings("one").read().unwrap();
    assert_eq!(batch.len(), 1);
    assert_eq!(batch[0].id, "session-1");
    assert_eq!(batch[0].at, 978_307_201_000);
    assert_eq!(batch[0].body, "title\n\nfirst\nsecond\n\nsummary");
    assert_eq!(fs::read(&store).unwrap(), before);
}
