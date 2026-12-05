//! Notes written in Memory: save, list, index for search, delete. Synthetic text only.
use arca_brain::{
    BrainStore, Commit, DueSpec, EntityKind, NewPromise, PromiseState, SourceSpan, note_title,
};

fn store() -> BrainStore {
    BrainStore::open_in_memory().unwrap()
}

#[test]
fn notes_save_list_newest_first_and_take_their_title_from_the_first_line() {
    let s = store();
    s.save_note("n1", "# Pilot kickoff\n\nAgenda for **Monday**", 1_000)
        .unwrap();
    s.save_note("n2", "- [ ] Call the bank", 2_000).unwrap();
    let again = s
        .save_note("n1", "# Pilot kickoff\n\nAgenda for **Monday**", 9_000)
        .unwrap();
    assert_eq!(again.updated_at, 1_000, "an unchanged save is not an edit");
    let list = s.list_notes().unwrap();
    assert_eq!(
        list.iter().map(|n| n.id.as_str()).collect::<Vec<_>>(),
        ["n2", "n1"]
    );
    assert_eq!(list[0].title, "Call the bank");
    assert_eq!(list[1].title, "Pilot kickoff");
    let edited = s.save_note("n1", "Renamed", 3_000).unwrap();
    assert_eq!((edited.created_at, edited.updated_at), (1_000, 3_000));
    assert_eq!(s.list_notes().unwrap()[0].id, "n1");
    assert!(s.save_note("../x", "bad id", 1).is_err());
}

#[test]
fn titles_skip_markers_images_and_blank_lines() {
    assert_eq!(
        note_title("\n\n![](data:image/png;base64,AAAA)\n## 회의 메모  \nbody"),
        "회의 메모"
    );
    assert_eq!(note_title("> [!NOTE]\n> hi"), "[!NOTE]");
    assert_eq!(note_title(""), "");
}

#[test]
fn an_indexed_note_is_searchable_and_a_new_revision_replaces_the_old_one() {
    let s = store();
    s.save_note("n1", "Hana wants the estimate for the greenhouse", 1_000)
        .unwrap();
    let first = s.index_note("n1", "h1").unwrap().unwrap();
    assert_eq!(s.search_notes("greenhouse").unwrap(), ["n1"]);
    assert_eq!(
        s.index_note("n1", "h1").unwrap().as_deref(),
        Some(first.as_str()),
        "same text, same event"
    );

    s.save_note("n1", "Hana wants the estimate for the orchard", 2_000)
        .unwrap();
    let second = s.index_note("n1", "h2").unwrap().unwrap();
    assert_ne!(first, second);
    assert!(
        s.search_notes("greenhouse").unwrap().is_empty(),
        "the old revision is revoked"
    );
    assert_eq!(s.search_notes("orchard").unwrap(), ["n1"]);
    assert!(s.event_is_revoked(&first).unwrap());

    // Back to the first text: searchable again, not stuck on the revoked first revision.
    s.save_note("n1", "Hana wants the estimate for the greenhouse", 3_000)
        .unwrap();
    s.index_note("n1", "h1").unwrap();
    assert_eq!(s.search_notes("greenhouse").unwrap(), ["n1"]);
    s.save_note("n1", "Hana wants the estimate for the orchard", 4_000)
        .unwrap();
    s.index_note("n1", "h2").unwrap();

    s.delete_note(&Commit::new("t", "del-n1", "h"), "n1")
        .unwrap();
    assert!(s.search_notes("orchard").unwrap().is_empty());
    assert!(s.list_notes().unwrap().is_empty());
    s.delete_note(&Commit::new("t", "del-n1-again", "h"), "n1")
        .unwrap();
}

#[test]
fn korean_notes_are_searchable() {
    let s = store();
    s.save_note("k1", "다음 주에 온실 견적 보내기", 1_000)
        .unwrap();
    s.index_note("k1", "hk").unwrap();
    assert_eq!(s.search_notes("온실").unwrap(), ["k1"]);
}

#[test]
fn only_an_untouched_open_promise_can_be_withdrawn() {
    let s = store();
    let me = s
        .create_entity(&Commit::new("t", "me", "me"), EntityKind::Person, "Me")
        .unwrap()
        .value;
    let arca = s
        .create_entity(&Commit::new("t", "arca", "arca"), EntityKind::Topic, "Arca")
        .unwrap()
        .value;
    s.save_note("n1", "call the bank", 1_000).unwrap();
    let event = s.index_note("n1", "h1").unwrap().unwrap();
    let promise = |key: &str| {
        s.add_promise(
            &Commit::new("t", key, key),
            NewPromise {
                commitment_key: key.into(),
                promisor_id: me.id.clone(),
                beneficiary_id: arca.id.clone(),
                action: format!("do {key}"),
                source_event_id: event.clone(),
                source_span: SourceSpan::Record,
                due: Some(DueSpec::LocalDate {
                    date: "2026-12-05".into(),
                    timezone: "UTC".into(),
                }),
            },
            None,
        )
        .unwrap()
        .value
    };
    let open = promise("a");
    let snoozed = promise("b");
    s.set_promise_state(
        &Commit::new("t", "snooze-b", "b"),
        &snoozed.id,
        snoozed.seq,
        PromiseState::Snoozed { until: 99_999 },
    )
    .unwrap();
    assert!(s.withdraw_promise(&open.id).unwrap());
    assert!(!s.withdraw_promise(&open.id).unwrap(), "already gone");
    assert!(
        !s.withdraw_promise(&snoozed.id).unwrap(),
        "the person acted on it"
    );
    let left = s.list_promises(None).unwrap();
    assert_eq!(left.len(), 1);
    assert_eq!(left[0].id, snoozed.id);
}

#[test]
fn a_file_store_reopens_with_its_notes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("brain.sqlite3");
    BrainStore::open(&path)
        .unwrap()
        .save_note("n1", "kept", 1)
        .unwrap();
    assert_eq!(
        BrainStore::open(&path)
            .unwrap()
            .get_note("n1")
            .unwrap()
            .markdown,
        "kept"
    );
}
