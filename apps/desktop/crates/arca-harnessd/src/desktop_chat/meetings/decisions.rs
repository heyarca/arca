use super::*;
use arca_brain::{
    ClaimEvidenceInput, ClaimPredicate, Event, EventChannel, EventTrust, EvidencePolarity,
    NewClaim, NewEvent, Provenance, SourceSpan,
};

const ACCOUNT: &str = "local-meeting-decisions";
const SEGMENT: &str = "note-decisions";

fn ledger(_: arca_brain::BrainError) -> Failure {
    Failure("could not save meeting decisions to the local brain")
}

fn latest(s: &Meetings, id: &str) -> Result<Option<Event>> {
    Ok(s.brain()
        .import_events(EventChannel::Recording, ACCOUNT, Some(id), false, 1)
        .map_err(ledger)?
        .pop())
}

fn revoke(s: &Meetings, event: &Event) -> Result<()> {
    s.brain()
        .revoke_event(
            &notes::commit(&format!("{}/revoke", event.id), "decision list replaced"),
            &event.id,
        )
        .map_err(ledger)?;
    Ok(())
}

pub(super) fn remove(s: &Meetings, id: Uuid) -> Result<()> {
    if let Some(event) = latest(s, &id.to_string())? {
        revoke(s, &event)?;
    }
    Ok(())
}

/// At the end of `notes::persist`, after an edit is saved, and at startup. The note is the
/// record, so Memory never fails a meeting or an edit: a write it missed is made up for by the
/// next edit or start. Notes that never filed their decisions stay as they are: no backfill.
pub(super) fn follow(s: &Meetings, m: &Meeting) {
    if let Err(e) = recover(s, m) {
        eprintln!("Arca meetings: decisions of {} pending ({})", m.id, e.0);
    }
}

fn recover(s: &Meetings, m: &Meeting) -> Result<()> {
    if m.is_swift_import() || m.notes.is_none() {
        return Ok(());
    }
    let previous = latest(s, &m.id.to_string())?;
    if m.decisions_filed || previous.is_some() {
        reconcile(s, m, previous)?;
    }
    Ok(())
}

fn reconcile(s: &Meetings, m: &Meeting, previous: Option<Event>) -> Result<()> {
    let brain = s.brain();
    let id = m.id.to_string();
    let decisions: Vec<_> = m
        .notes
        .iter()
        .flat_map(|note| &note.decisions)
        .map(|text| text.trim())
        .filter(|text| !text.is_empty())
        .collect();
    let content =
        serde_json::to_string(&decisions).map_err(|_| Failure("invalid meeting decisions"))?;
    let digest = super::super::brain::hash(&content);
    let active = match &previous {
        Some(event) => !brain.event_is_revoked(&event.id).map_err(ledger)?,
        None => false,
    };
    if decisions.is_empty() {
        if let Some(event) = previous.as_ref().filter(|_| active) {
            revoke(s, event)?;
        }
        return Ok(());
    }
    let event = if let Some(event) = previous
        .as_ref()
        .filter(|e| active && e.content_hash == digest)
    {
        event.clone()
    } else {
        let parent = if let Some(parent) = previous
            .as_ref()
            .and_then(|e| e.source_ref["recordingEventId"].as_str())
        {
            parent.to_owned()
        } else {
            match brain
                .import_events(EventChannel::Recording, "local", Some(&id), false, 1)
                .map_err(ledger)?
                .pop()
            {
                Some(event) => event.id,
                None => notes::recording_event(s, m)?.id,
            }
        };
        if let Some(event) = previous.as_ref().filter(|_| active) {
            revoke(s, event)?;
        }
        // A restored list needs a new generation because revocations are permanent.
        let predecessor = previous.as_ref().map_or("first", |e| e.id.as_str());
        let revision = format!("{predecessor}/{digest}");
        brain
            .record_event(
                &notes::commit(&format!("{id}/{SEGMENT}/{revision}"), &digest),
                NewEvent {
                    channel: EventChannel::Recording,
                    source_account: ACCOUNT.into(),
                    source_object: id.clone(),
                    source_revision: revision,
                    segment_key: SEGMENT.into(),
                    thread_key: Some(id.clone()),
                    occurred_at: m.created_at,
                    trust: EventTrust::Derived,
                    source_ref: json!({"meetingId": id, "recordingEventId": parent}),
                    content_hash: digest,
                },
            )
            .map_err(ledger)?
            .value
    };
    for (index, text) in decisions.into_iter().enumerate() {
        // Notes carry no turn citation. Cite the whole recording until each decision has a cited segment.
        let slot = format!("{}/decision/{index}", event.id);
        brain
            .add_claim(
                &notes::commit(&slot, text),
                &s.chat.memory.owner,
                NewClaim {
                    slot_key: slot.clone(),
                    predicate: ClaimPredicate::Decision,
                    object_entity_id: None,
                    value: Some(json!({"text": text})),
                    valid_from: Some(m.created_at),
                    confidence: 0.7,
                    provenance: Provenance::Ai,
                    source_event_id: event.id.clone(),
                    evidence: vec![ClaimEvidenceInput {
                        event_id: event.id.clone(),
                        span: SourceSpan::Record,
                        polarity: EvidencePolarity::Supports,
                        extractor_version: SEGMENT.into(),
                    }],
                },
            )
            .map_err(ledger)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desktop_chat::meetings::tests::{fixture, service_with};
    use tempfile::tempdir;

    fn service(path: &FsPath) -> MeetingsApp {
        service_with(path, share::Share::new(Arc::new(share::Offline)))
    }

    fn save(s: &MeetingsApp, m: &mut Meeting) {
        notes::persist(s, m).unwrap();
        m.phase = Phase::Complete;
        s.save(m).unwrap();
    }

    fn visible(s: &Meetings) -> Vec<Value> {
        s.chat.memory.index_json().unwrap()["decisions"]
            .as_array()
            .unwrap()
            .clone()
    }

    fn text(s: &Meetings) -> Vec<String> {
        let mut decisions: Vec<_> = visible(s)
            .iter()
            .map(|d| d["value"].as_str().unwrap().to_owned())
            .collect();
        decisions.sort_unstable();
        decisions
    }

    /// Memory takes no new source and lets go of none, as on a full disk, until `allow_writes`.
    fn refuse_writes(s: &Meetings) {
        store(s)
            .execute_batch(
                "CREATE TRIGGER refuse_new BEFORE INSERT ON events
                 BEGIN SELECT RAISE(ABORT, 'full'); END;
                 CREATE TRIGGER refuse_revoke BEFORE INSERT ON event_revocations
                 BEGIN SELECT RAISE(ABORT, 'full'); END;",
            )
            .unwrap();
    }

    fn allow_writes(s: &Meetings) {
        store(s)
            .execute_batch("DROP TRIGGER refuse_new; DROP TRIGGER refuse_revoke;")
            .unwrap();
    }

    fn store(s: &Meetings) -> rusqlite::Connection {
        rusqlite::Connection::open(s.chat.state.join("brain.sqlite3")).unwrap()
    }

    async fn correct(s: &MeetingsApp, id: Uuid, line: i64, old: &str, replacement: &[&str]) {
        let request = json!({
            "revision": actions::revision(&s.get(id).unwrap()).unwrap(),
            "edits": {"decisions": [{"op": "replace", "pos": arca_hashline::tag(line, old), "lines": replacement}]}
        });
        let _ = corrections::apply(
            State(s.clone()),
            Path(id),
            None,
            Json(serde_json::from_value(request).unwrap()),
        )
        .await
        .unwrap();
    }

    #[test]
    fn save_exposes_one_searchable_decision_and_one_meeting_without_extra_contacts_or_writes() {
        let tmp = tempdir().unwrap();
        let s = service(tmp.path());
        let mut m = fixture(&s);
        m.notes.as_mut().unwrap().decisions = vec!["Keep the zircon prototype.".into()];
        save(&s, &mut m);
        let decisions = visible(&s);
        assert_eq!(decisions.len(), 1);
        let decision = &decisions[0];
        let source = &decision["evidence"][0];
        assert_eq!(decision["subjectId"], s.chat.memory.owner);
        assert_eq!(decision["value"], "Keep the zircon prototype.");
        assert_eq!(source["meetingId"], m.id.to_string());
        assert_eq!(source["title"], "Review");
        assert!(decision["decidedBy"].is_null());
        let hits = s.brain().search("zircon").unwrap().claims;
        assert_eq!(hits.len(), 1);
        assert_eq!(decision["id"], hits[0].id);
        assert_eq!(
            s.brain().claim_evidence(&hits[0].id).unwrap()[0].span,
            SourceSpan::Record
        );

        let day = &s.chat.memory.days_json(0, None, "en", None, 1).unwrap()["days"][0];
        assert_eq!(day["episodes"].as_array().unwrap().len(), 1);
        assert_eq!(day["decisions"], json!(decisions));
        let owner = s.chat.memory.entity_json(&s.chat.memory.owner).unwrap();
        assert_eq!(owner["events"].as_array().unwrap().len(), 1);
        assert_eq!(
            owner["events"][0]["eventId"],
            notes::recording_event(&s, &m).unwrap().id
        );
        let person = s
            .brain()
            .memory_index()
            .unwrap()
            .entries
            .into_iter()
            .find(|entry| entry.entity.display_name == "Mina")
            .unwrap();
        assert_eq!(person.last_interaction_at, Some(m.created_at));
        assert_eq!(
            s.chat.memory.entity_json(&person.entity.id).unwrap()["events"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        let seq = s.brain().current_seq().unwrap();
        save(&s, &mut m);
        assert_eq!(s.brain().current_seq().unwrap(), seq);
        assert_eq!(visible(&s), decisions);
    }

    #[tokio::test]
    async fn correction_rewords_and_removes_decisions_and_undo_restores_the_removed_one() {
        let tmp = tempdir().unwrap();
        let s = service(tmp.path());
        let mut m = fixture(&s);
        m.notes.as_mut().unwrap().decisions =
            vec!["Keep the zircon prototype.".into(), "Use glass.".into()];
        save(&s, &mut m);

        correct(
            &s,
            m.id,
            1,
            "Keep the zircon prototype.",
            &["Keep the quartz prototype."],
        )
        .await;
        assert_eq!(text(&s), ["Keep the quartz prototype.", "Use glass."]);
        assert!(s.brain().search("zircon").unwrap().claims.is_empty());
        correct(&s, m.id, 2, "Use glass.", &[]).await;
        assert_eq!(text(&s), ["Keep the quartz prototype."]);

        let request =
            json!({"expectedRevision": actions::revision(&s.get(m.id).unwrap()).unwrap()});
        let _ = corrections::undo(
            State(s.clone()),
            Path(m.id),
            None,
            Json(serde_json::from_value(request).unwrap()),
        )
        .await
        .unwrap();
        assert_eq!(text(&s), ["Keep the quartz prototype.", "Use glass."]);
        assert_eq!(s.get(m.id).unwrap().notes.unwrap().decisions, text(&s));
    }

    #[tokio::test]
    async fn an_empty_list_and_recording_deletion_remove_only_their_own_source() {
        let tmp = tempdir().unwrap();
        let s = service(tmp.path());
        let mut a = fixture(&s);
        let mut b = fixture(&s);
        save(&s, &mut a);
        save(&s, &mut b);
        let ids: std::collections::BTreeSet<_> = visible(&s)
            .into_iter()
            .map(|d| d["evidence"][0]["meetingId"].as_str().unwrap().to_owned())
            .collect();
        assert_eq!(
            ids,
            [a.id.to_string(), b.id.to_string()].into_iter().collect()
        );

        correct(&s, a.id, 1, "We decided to ship.", &[]).await;
        assert_eq!(visible(&s)[0]["evidence"][0]["meetingId"], b.id.to_string());
        assert_eq!(visible(&s).len(), 1);
        let empty = s.get(a.id).unwrap();
        assert!(empty.notes.unwrap().decisions.is_empty());
        let mut c = fixture(&s);
        c.notes.as_mut().unwrap().decisions.clear();
        save(&s, &mut c);
        assert!(latest(&s, &c.id.to_string()).unwrap().is_none());
        assert_eq!(visible(&s).len(), 1);

        let result = recording_tools::delete(State(s.clone()), Path(b.id))
            .await
            .unwrap();
        assert_eq!(result.0, "deleted");
        assert!(visible(&s).is_empty());
        assert!(s.brain().search("ship").unwrap().claims.is_empty());
    }

    #[test]
    fn meeting_decisions_leave_the_chat_prompt_its_reusable_keys() {
        let tmp = tempdir().unwrap();
        let s = service(tmp.path());
        let mut m = fixture(&s);
        // More than the prompt lists, and all newer than the chat's decision.
        m.notes.as_mut().unwrap().decisions = (0..101).map(|i| format!("Zircon {i}.")).collect();
        save(&s, &mut m);
        let event = notes::recording_event(&s, &m).unwrap().id;
        let owner = &s.chat.memory.owner;
        s.brain()
            .add_claim(
                &notes::commit("chat-decision", "launch"),
                owner,
                NewClaim {
                    slot_key: format!("{owner}\u{1f}decision\u{1f}launch-day"),
                    predicate: ClaimPredicate::Decision,
                    object_entity_id: None,
                    value: Some(json!({"text": "We decided to launch on Monday."})),
                    valid_from: Some(m.created_at - 1),
                    confidence: 0.7,
                    provenance: Provenance::Ai,
                    source_event_id: event.clone(),
                    evidence: vec![ClaimEvidenceInput {
                        event_id: event,
                        span: SourceSpan::Record,
                        polarity: EvidencePolarity::Supports,
                        extractor_version: "test".into(),
                    }],
                },
            )
            .unwrap();
        assert_eq!(visible(&s).len(), 102);
        let prompt = s.chat.memory.prompt("hello").unwrap();
        assert!(prompt.contains("launch-day"));
        assert!(!prompt.contains("Zircon"));
    }

    #[tokio::test]
    async fn a_correction_is_saved_without_memory_and_the_next_edit_repairs_it() {
        let tmp = tempdir().unwrap();
        let s = service(tmp.path());
        let mut m = fixture(&s);
        save(&s, &mut m);
        refuse_writes(&s);
        correct(&s, m.id, 1, "We decided to ship.", &["We decided to wait."]).await;
        let saved = s.get(m.id).unwrap();
        let notes = saved.notes.as_ref().unwrap();
        assert_eq!(notes.decisions, ["We decided to wait."]);
        assert_eq!(text(&s), ["We decided to ship."]);

        allow_writes(&s);
        let request = json!({
            "revision": actions::revision(&saved).unwrap(),
            "edits": {"summary": [{"op": "replace", "pos": arca_hashline::tag(1, &notes.tldr), "lines": ["A new summary."]}]}
        });
        let _ = corrections::apply(
            State(s.clone()),
            Path(m.id),
            None,
            Json(serde_json::from_value(request).unwrap()),
        )
        .await
        .unwrap();
        assert_eq!(text(&s), ["We decided to wait."]);
    }

    #[tokio::test]
    async fn a_refused_decision_neither_fails_the_meeting_nor_stays_missing() {
        let tmp = tempdir().unwrap();
        let s = service(tmp.path());
        let mut m = fixture(&s);
        store(&s)
            .execute_batch(
                "CREATE TRIGGER refuse_claim BEFORE INSERT ON claims
                 BEGIN SELECT RAISE(ABORT, 'full'); END;",
            )
            .unwrap();
        process_notes(&s, &mut m, NotesRun::Automatic)
            .await
            .unwrap();
        let saved = s.get(m.id).unwrap();
        assert!(saved.phase == Phase::Complete && saved.error.is_none());
        assert!(visible(&s).is_empty());

        store(&s)
            .execute_batch("DROP TRIGGER refuse_claim;")
            .unwrap();
        let _router = router(s.chat.clone()).unwrap();
        assert_eq!(text(&s), ["We decided to ship."]);
    }

    #[test]
    fn meeting_decisions_do_not_crowd_a_saved_writing_out_of_search() {
        let tmp = tempdir().unwrap();
        let s = service(tmp.path());
        let mut m = fixture(&s);
        m.notes.as_mut().unwrap().decisions = (0..25)
            .map(|i| format!("예산 {i}번을 줄이고 일정 {i}번을 늦춘다."))
            .collect();
        save(&s, &mut m);
        let event = notes::recording_event(&s, &m).unwrap().id;
        s.brain()
            .add_claim(
                &notes::commit("writing", "budget"),
                &s.chat.memory.owner,
                NewClaim {
                    slot_key: "writing".into(),
                    predicate: ClaimPredicate::Note,
                    object_entity_id: None,
                    value: Some(json!({"text": "예산은 아끼고 새 일정은 천천히 잡자."})),
                    valid_from: Some(m.created_at - 1),
                    confidence: 1.0,
                    provenance: Provenance::User,
                    source_event_id: event.clone(),
                    evidence: vec![ClaimEvidenceInput {
                        event_id: event,
                        span: SourceSpan::Record,
                        polarity: EvidencePolarity::Supports,
                        extractor_version: "test".into(),
                    }],
                },
            )
            .unwrap();
        for query in ["예산", "일정 예산"] {
            let found = s.chat.memory.search_json(query).unwrap();
            let claims = found["claims"].as_array().unwrap();
            assert_eq!(claims.len(), 1, "{query}");
            assert_eq!(claims[0]["predicate"], "note");
        }
    }

    #[tokio::test]
    async fn a_note_memory_refused_from_the_start_files_its_decisions_at_the_next_start() {
        let tmp = tempdir().unwrap();
        let s = service(tmp.path());
        let mut m = fixture(&s);
        refuse_writes(&s);
        assert!(notes::persist(&s, &mut m).is_err());
        m.phase = Phase::Failed;
        s.save(&m).unwrap();
        allow_writes(&s);
        let _router = router(s.chat.clone()).unwrap();
        assert_eq!(text(&s), ["We decided to ship."]);
    }

    #[tokio::test]
    async fn a_first_decision_memory_missed_is_filed_at_the_next_start() {
        let tmp = tempdir().unwrap();
        let s = service(tmp.path());
        let mut m = fixture(&s);
        // Saved by a version that filed no decisions, so nothing in Memory points at it.
        m.notes.as_mut().unwrap().decisions.clear();
        m.phase = Phase::Complete;
        s.save(&m).unwrap();
        refuse_writes(&s);
        let request = json!({
            "revision": actions::revision(&s.get(m.id).unwrap()).unwrap(),
            "edits": {"decisions": [{"op": "append", "pos": null, "lines": ["We decided to wait."]}]}
        });
        let _ = corrections::apply(
            State(s.clone()),
            Path(m.id),
            None,
            Json(serde_json::from_value(request).unwrap()),
        )
        .await
        .unwrap();
        let saved = s.get(m.id).unwrap().notes.unwrap();
        assert_eq!(saved.decisions, ["We decided to wait."]);
        assert!(visible(&s).is_empty());

        allow_writes(&s);
        let _router = router(s.chat.clone()).unwrap();
        assert_eq!(text(&s), ["We decided to wait."]);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn deletion_forgets_the_decisions_even_when_a_file_cannot_be_removed() {
        use std::os::unix::fs::PermissionsExt;
        let tmp = tempdir().unwrap();
        let s = service(tmp.path());
        let mut m = fixture(&s);
        save(&s, &mut m);
        let images = s.folder(m.id).join("snapshots");
        fs::create_dir(&images).unwrap();
        fs::write(images.join("1.jpg"), b"image").unwrap();
        fs::set_permissions(&images, fs::Permissions::from_mode(0o500)).unwrap();
        let result = recording_tools::delete(State(s.clone()), Path(m.id))
            .await
            .unwrap();
        // Before the asserts, so that the temporary folder can always be cleaned up.
        for entry in fs::read_dir(&s.dir).unwrap() {
            let images = entry.unwrap().path().join("snapshots");
            if images.exists() {
                fs::set_permissions(images, fs::Permissions::from_mode(0o700)).unwrap();
            }
        }
        assert_eq!(result.0, "cleanupPending");
        assert!(visible(&s).is_empty());
    }

    #[tokio::test]
    async fn deletion_frees_the_audio_even_when_memory_cannot_be_written() {
        let tmp = tempdir().unwrap();
        let s = service(tmp.path());
        let mut m = fixture(&s);
        save(&s, &mut m);
        fs::write(s.folder(m.id).join("import.wav"), b"audio").unwrap();
        refuse_writes(&s);
        let result = recording_tools::delete(State(s.clone()), Path(m.id))
            .await
            .unwrap();
        assert_eq!(result.0, "cleanupPending");
        let left = |name: &str| {
            fs::read_dir(&s.dir)
                .unwrap()
                .any(|entry| entry.unwrap().path().join(name).exists())
        };
        assert!(!left("import.wav"));
        assert!(left("meeting.json"));

        allow_writes(&s);
        recording_tools::resume_deletions(&s).unwrap();
        assert!(!left("meeting.json"));
        assert!(visible(&s).is_empty());
    }

    #[tokio::test]
    async fn startup_reconciles_an_interrupted_edit_without_backfilling_other_notes() {
        let tmp = tempdir().unwrap();
        let s = service(tmp.path());
        let mut m = fixture(&s);
        save(&s, &mut m);
        // Its decisions were filed, another part of the save was not.
        m.phase = Phase::Failed;
        s.save(&m).unwrap();
        let mut old = fixture(&s);
        old.phase = Phase::Complete;
        s.save(&old).unwrap();
        m.notes.as_mut().unwrap().decisions = vec!["Keep the zircon prototype.".into()];
        recover(&s, &m).unwrap();
        assert_eq!(text(&s), ["Keep the zircon prototype."]);
        let _router = router(s.chat.clone()).unwrap();
        assert_eq!(text(&s), ["We decided to ship."]);
        assert_eq!(visible(&s)[0]["evidence"][0]["meetingId"], m.id.to_string());
    }
}
