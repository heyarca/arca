use super::*;

fn role(s: &BrainStore, tag: &str, who: &str, at: i64, source: &str) -> arca_brain::Claim {
    fact_claim(
        s,
        tag,
        who,
        &format!("{who}\u{1f}role"),
        ClaimPredicate::Role,
        json!(tag),
        at,
        source,
    )
}

fn correct(s: &BrainStore, tag: &str, old: &str, at: i64, source: &str) {
    s.supersede_claim(
        &commit(tag),
        old,
        ClaimCorrection {
            object_entity_id: None,
            value: Some(json!(tag)),
            valid_from: Some(at),
            confidence: 0.9,
            provenance: Provenance::User,
            source_event_id: source.into(),
            evidence: vec![evidence(source)],
        },
    )
    .unwrap();
}

fn join(s: &BrainStore, tag: &str, a: &str, b: &str, source: &str) -> i64 {
    s.merge_entities(&commit(tag), a, b, source).unwrap();
    s.latest_person_merge(b).unwrap().unwrap()
}

fn changed_role(explicit: bool) {
    let s = store();
    let a = person(&s, "a", "Avery").id;
    let b = person(&s, "b", "Avery Bell").id;
    let ev = event(&s, "source", BASE).id;
    role(&s, "Engineer", &b, BASE, &ev);
    let pm = role(&s, "Manager", &a, BASE + 1, &ev);
    let seq = join(&s, "join", &a, &b, &ev);
    assert_eq!(s.get_dossier(&b).unwrap().facts[0].id, pm.id);
    assert_eq!(s.get_claim(&pm.id).unwrap().subject_id, b);
    if explicit {
        correct(&s, "Director", &pm.id, BASE + 3, &ev);
    } else {
        role(&s, "Director", &a, BASE + 3, &ev);
    }
    assert!(s.search("Manager").unwrap().claims.is_empty());
    assert_eq!(s.get_dossier(&b).unwrap().facts.len(), 1);
    s.undo_person_merge(&commit("undo"), &b, seq).unwrap();
    assert_eq!(s.get_dossier(&a).unwrap().facts, vec![pm.clone()]);
    let now = s.current_seq().unwrap();
    for at in [BASE, BASE + 1, BASE + 2] {
        assert_eq!(
            s.claims_as_of(&b, at, now).unwrap()[0].value,
            Some(json!("Engineer"))
        );
    }
    assert_eq!(
        s.claims_as_of(&b, BASE + 3, now).unwrap()[0].value,
        Some(json!("Director"))
    );
    assert_eq!(s.claims_as_of(&b, BASE + 2, seq).unwrap()[0].id, pm.id);
    assert_eq!(
        s.claims_as_of(&a, BASE + 2, pm.recorded_from).unwrap(),
        vec![pm]
    );
}

#[test]
fn h1_later_role_does_not_take_the_members_history() {
    changed_role(false)
}
#[test]
fn h1_explicit_correction_does_not_take_the_members_history() {
    changed_role(true)
}

#[test]
fn h2_concurrent_employers_survive_join_write_and_undo() {
    let s = store();
    let a = person(&s, "a", "Avery").id;
    let b = person(&s, "b", "Avery Bell").id;
    let ev = event(&s, "event", BASE).id;
    let employ = |name: &str, at| {
        let org = s
            .create_entity(&commit(name), EntityKind::Org, name)
            .unwrap()
            .value;
        s.add_claim(
            &commit(&format!("work-{name}")),
            &b,
            NewClaim {
                slot_key: format!("{b}\u{1f}works_at\u{1f}{}", org.id),
                predicate: ClaimPredicate::WorksAt,
                object_entity_id: Some(org.id),
                value: None,
                valid_from: Some(at),
                confidence: 0.9,
                provenance: Provenance::User,
                source_event_id: ev.clone(),
                evidence: vec![evidence(&ev)],
            },
        )
        .unwrap();
    };
    employ("Acme", BASE);
    employ("Studio", BASE + 1);
    let seq = join(&s, "join", &a, &b, &ev);
    assert_eq!(s.linked_entities(&b).unwrap().len(), 2);
    employ("Beta", BASE + 2);
    s.undo_person_merge(&commit("undo"), &b, seq).unwrap();
    assert_eq!(s.linked_entities(&b).unwrap().len(), 3);
    assert_eq!(s.get_dossier(&b).unwrap().facts.len(), 3);
}

#[test]
fn m1_revoked_role_never_shadows_or_replaces_a_visible_role() {
    let s = store();
    let a = person(&s, "a", "Avery").id;
    let b = person(&s, "b", "Avery Bell").id;
    let ev = event(&s, "source", BASE).id;
    let forgotten = event(&s, "forgotten", BASE).id;
    let stale = role(&s, "Engineer", &b, BASE + 2, &forgotten);
    s.revoke_event(&commit("forget"), &forgotten).unwrap();
    let pm = role(&s, "Manager", &a, BASE + 1, &ev);
    join(&s, "join", &a, &b, &ev);
    assert_eq!(s.get_dossier(&b).unwrap().facts[0].id, pm.id);
    let new = role(&s, "Director", &b, BASE + 3, &ev);
    assert_eq!(s.get_dossier(&b).unwrap().facts, vec![new.clone()]);
    assert_eq!(
        s.claims_by_predicate(ClaimPredicate::Role).unwrap(),
        vec![new]
    );
    assert_eq!(s.get_claim(&stale.id).unwrap().recorded_to, None);
}

#[test]
fn l1_colliding_observations_survive_on_both_pages() {
    let s = store();
    let a = person(&s, "a", "Avery").id;
    let b = person(&s, "b", "Avery Bell").id;
    let v = person(&s, "v", "Observer").id;
    let ev = event(&s, "event", BASE).id;
    let observe = |tag: &str| {
        s.add_signal(SignalInput {
            viewer_id: v.clone(),
            person_id: a.clone(),
            kind: SignalKind::Give,
            event_id: ev.clone(),
            occurred_at: BASE,
            reply_to_event_id: None,
            reply_ms: None,
            weight: Some(2),
        })
        .unwrap();
        s.add_alias(
            &commit(&format!("alias-{tag}")),
            &a,
            NewAlias {
                kind: AliasKind::Name,
                namespace: "local".into(),
                lookup_key: "Avie".into(),
                verified: false,
                valid_from: BASE,
                valid_to: None,
            },
            &ev,
        )
        .unwrap();
        s.link_event_entity(
            &commit(&format!("link-{tag}")),
            &ev,
            &a,
            EventRole::Mentioned,
        )
        .unwrap();
    };
    observe("first");
    let seq = join(&s, "join", &a, &b, &ev);
    observe("second");
    assert_eq!(
        s.relationship_temperature_as_of(&v, &b, BASE)
            .unwrap()
            .samples,
        1
    );
    assert_eq!(
        s.activity_links(&[&ev]).unwrap().entities[&ev],
        vec![b.clone()]
    );
    assert_eq!(
        s.get_dossier_as_of(&b, BASE).unwrap().recent_signals.len(),
        1
    );
    s.undo_person_merge(&commit("undo"), &b, seq).unwrap();
    for id in [&a, &b] {
        assert_eq!(s.list_aliases(id).unwrap().len(), 1);
        assert_eq!(s.entity_episodes(id, 10).unwrap().len(), 1);
        assert_eq!(
            s.relationship_temperature_as_of(&v, id, BASE)
                .unwrap()
                .samples,
            1
        );
    }
    join(&s, "again", &a, &b, &ev);
    assert_eq!(s.event_entities(&ev).unwrap().len(), 1);
}

#[test]
fn l2_dismissal_follows_joins_and_blocked_pairs_do_not_hide_the_next_match() {
    let s = store();
    let a = person(&s, "a", "Avery").id;
    let b = person(&s, "b", "Avery Bell").id;
    let c = person(&s, "c", "Avery Cole").id;
    let d = person(&s, "d", "Avery Dale").id;
    let ev = event(&s, "event", BASE).id;
    s.dismiss_same_person(&commit("dismiss"), &a, &b).unwrap();
    join(&s, "join", &b, &c, &ev);
    assert_eq!(s.same_person_candidate(&a, "", &[]).unwrap().unwrap().id, d);
    let e = person(&s, "e", "Avery East").id;
    open_promise(&s, "promise", &a, &d, "Send materials", &ev, None);
    assert_eq!(s.same_person_candidate(&a, "", &[]).unwrap().unwrap().id, e);
}

#[test]
fn l4_a_second_undo_request_is_harmless_even_after_a_new_join() {
    let s = store();
    let a = person(&s, "a", "Avery").id;
    let b = person(&s, "b", "Avery Bell").id;
    let ev = event(&s, "source", BASE).id;
    let seq = join(&s, "join", &a, &b, &ev);
    s.undo_person_merge(&commit("undo"), &b, seq).unwrap();
    let latest = join(&s, "again", &a, &b, &ev);
    s.undo_person_merge(&commit("second-click"), &b, seq)
        .unwrap();
    assert_eq!(s.latest_person_merge(&b).unwrap(), Some(latest));
}

#[test]
fn l3_main_statements_can_open_and_write_a_joined_store() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("test.db");
    let s = BrainStore::open(&path).unwrap();
    let a = person(&s, "a", "Avery").id;
    let b = person(&s, "b", "Avery Bell").id;
    let c = person(&s, "c", "Robin").id;
    let ev = event(&s, "event", BASE).id;
    let promise = open_promise(&s, "promise", &a, &c, "Send materials", &ev, None);
    let seq = join(&s, "join", &a, &b, &ev);
    drop(s);
    // A separate connection has only main's v4 schema, with no page views.
    let old = rusqlite::Connection::open(&path).unwrap();
    assert_eq!(
        old.query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))
            .unwrap(),
        4
    );
    let count = |id: &str| {
        old.query_row(
            "SELECT count(*) FROM current_promises WHERE promisor_id = ?1 AND status = 'open'",
            [id],
            |r| r.get::<_, i64>(0),
        )
        .unwrap()
    };
    assert_eq!((count(&a), count(&b)), (1, 0));
    let hit: String = old
        .query_row(
            "SELECT id FROM entity_fts JOIN entities ON entities.id = entity_fts.entity_id
        WHERE entity_fts MATCH ?1 ORDER BY bm25(entity_fts), entities.display_name, entities.id",
            ["Avery"],
            |r| r.get(0),
        )
        .unwrap();
    assert_eq!(hit, a);
    old.execute(
        "INSERT INTO event_entities (event_id, entity_id, role) VALUES (?1, ?2, ?3)",
        [&ev, &a, "mentioned"],
    )
    .unwrap();
    old.execute(
        "INSERT INTO commits (recorded_at, device_id, command_id, request_hash)
             VALUES (?1, ?2, ?3, ?4)",
        rusqlite::params![BASE, "legacy", "new-promise", "hash"],
    )
    .unwrap();
    let legacy_seq = old.last_insert_rowid();
    old.execute(
        "INSERT INTO promises (id, commitment_key, promisor_id, beneficiary_id, action,
                 source_event_id, source_span) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        rusqlite::params![
            "legacy",
            "legacy",
            &a,
            &c,
            "Follow up",
            &ev,
            serde_json::to_string(&SourceSpan::Record).unwrap()
        ],
    )
    .unwrap();
    old.execute(
        "INSERT INTO promise_history (promise_id, seq, status, due_at, due_local_date,
         due_timezone, snooze_until, evidence_event_id) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        rusqlite::params![
            "legacy",
            legacy_seq,
            "open",
            None::<i64>,
            None::<String>,
            None::<String>,
            None::<i64>,
            None::<String>
        ],
    )
    .unwrap();
    drop(old);
    let s = BrainStore::open(&path).unwrap();
    let joined = s.list_promises(Some(&b)).unwrap();
    assert_eq!(joined.len(), 2);
    assert!(joined.iter().all(|p| p.promisor_id == b));
    assert_eq!(s.event_entities(&ev).unwrap()[0].id, b);
    s.undo_person_merge(&commit("undo"), &b, seq).unwrap();
    let undone = s.list_promises(Some(&a)).unwrap();
    assert_eq!(undone.len(), 2);
    assert!(undone.contains(&promise));
    assert!(
        undone
            .iter()
            .any(|p| p.id == "legacy" && p.promisor_id == a)
    );
    assert_eq!(s.event_entities(&ev).unwrap()[0].id, a);
}

fn attendee(
    s: &BrainStore,
    tag: &str,
    name: &str,
    email: &str,
    saved: &str,
    event: &str,
) -> Entity {
    s.resolve_person(
        &commit(tag),
        name,
        Some(email),
        ("", false),
        Some(arca_brain::MeetingPerson {
            saved: Some(saved),
            row: name,
            event,
            at: BASE,
        }),
    )
    .unwrap()
}

#[test]
fn m2_shared_inbox_requires_a_compatible_name() {
    let s = store();
    let a = event(&s, "one", BASE).id;
    let b = event(&s, "two", BASE).id;
    let email = "team@example.test";
    let first = attendee(&s, "first", "Jordan Lee", email, "", &a);
    let other = attendee(&s, "other", "Kim", email, "", &b);
    assert_ne!(first, other);
    assert_eq!(attendee(&s, "again", "Jordan", email, "", &b), first);
}

#[test]
fn m2_corrected_and_removed_addresses_stop_matching_only_that_meeting() {
    let s = store();
    let a = event(&s, "one", BASE).id;
    let b = event(&s, "two", BASE).id;
    let email = "team@example.test";
    let first = attendee(&s, "first", "Jordan", email, "", &a);
    let corrected = "jordan@example.test";
    s.retain_meeting_emails(&a, &[("Jordan", corrected)])
        .unwrap();
    assert_eq!(
        attendee(&s, "edit", "Jordan", corrected, &first.id, &a),
        first
    );
    assert_ne!(attendee(&s, "other", "Jordan", email, "", &b), first);
    assert_eq!(attendee(&s, "again", "Jordan", corrected, "", &b), first);
    s.retain_meeting_emails(&a, &[]).unwrap();
    assert_eq!(attendee(&s, "still", "Jordan", corrected, "", &b), first);
    s.retain_meeting_emails(&b, &[]).unwrap();
    assert_ne!(attendee(&s, "new", "Jordan", corrected, "", &a), first);
}

#[test]
fn m2_forgotten_meeting_does_not_rebind_its_address() {
    let s = store();
    let a = event(&s, "one", BASE).id;
    let b = event(&s, "two", BASE).id;
    let email = "team@example.test";
    let first = attendee(&s, "first", "Jordan", email, "", &a);
    s.revoke_event(&commit("forget"), &a).unwrap();
    assert!(s.list_aliases(&first.id).unwrap().is_empty());
    assert_ne!(attendee(&s, "other", "Kim", email, "", &b), first);
    assert_ne!(attendee(&s, "same", "Jordan", email, "", &b), first);
}

#[test]
fn m2_saved_person_beats_another_pages_address() {
    let s = store();
    let a = event(&s, "one", BASE).id;
    let b = event(&s, "two", BASE).id;
    let email = "team@example.test";
    let first = person(&s, "first", "Jordan");
    let other = attendee(&s, "other", "Jordan", email, "", &a);
    assert_ne!(first, other);
    assert_eq!(
        attendee(&s, "edited", "Jordan", email, &first.id, &b),
        first
    );
}

#[test]
fn m4_owner_nickname_requires_confirmation_and_yields_to_a_namesake() {
    let s = store();
    let owner = person(&s, "owner", "Me");
    let a = event(&s, "one", BASE).id;
    let resolve = |tag: &str| {
        s.resolve_person(&commit(tag), "Avery", None, (&owner.id, false), None)
            .unwrap()
    };
    let nickname = resolve("first");
    assert_ne!(nickname, owner);
    join(&s, "join", &nickname.id, &owner.id, &a);
    assert_eq!(resolve("confirmed"), owner);
    assert_eq!(
        s.person_is_owner("Avery", (&owner.id, false)).unwrap(),
        Some(true)
    );
    let other = attendee(&s, "different", "Avery", "other@example.test", "", &a);
    assert_eq!(
        s.person_is_owner("Avery", (&owner.id, false)).unwrap(),
        Some(false)
    );
    let ambiguous = resolve("ambiguous");
    assert_ne!(ambiguous, owner);
    assert_ne!(ambiguous, other);
    assert_eq!(resolve("retry"), ambiguous);
    assert_eq!(
        s.person_is_owner("Avery", (&owner.id, false)).unwrap(),
        Some(false)
    );
}

#[test]
fn m5_identical_legacy_pages_choose_the_older_and_offer_review() {
    let s = store();
    let a = person(&s, "chat", "Avery Bell");
    let b = person(&s, "meeting", "Avery Bell");
    for tag in ["new", "retry"] {
        assert_eq!(
            s.resolve_person(&commit(tag), "Avery Bell", None, ("", false), None)
                .unwrap(),
            a
        );
    }
    assert_eq!(s.list_people().unwrap().len(), 2);
    assert_eq!(s.same_person_candidate(&a.id, "", &[]).unwrap(), Some(b));
}

#[test]
fn reads_and_writes_follow_the_whole_chain_beyond_the_legacy_limit() {
    let s = store();
    let source = event(&s, "source", BASE);
    let first = person(&s, "start", "Avery");
    let mut page = first.clone();
    for i in 0..=arca_brain::MERGE_MAX_REDIRECT_DEPTH {
        let next = person(&s, &format!("person-{i}"), &format!("Avery {i}"));
        join(&s, &format!("join-{i}"), &page.id, &next.id, &source.id);
        page = next;
    }
    let latest = role(&s, "Lead", &first.id, BASE, &source.id);
    assert_eq!(latest.subject_id, page.id);
    assert_eq!(s.get_dossier(&first.id).unwrap().facts, vec![latest]);
}

#[test]
fn randomised_join_undo_matches_an_unjoined_store() {
    // The control never joins. Route new writes according to a separate
    // parent array and reserve one unrelated event per join/undo so recorded
    // sequences (including correction copies and promise revisions) compare exactly.
    let mut totals = [0usize; 7];
    for seed in 1..=256u64 {
        let mut state = seed;
        let mut next = |n: usize| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1);
            (state >> 32) as usize % n
        };
        let s = store();
        let control = store();
        let setup = |store: &BrainStore| {
            let ids = ["Avery", "Robin", "Taylor", "Jordan", "Peer"]
                .map(|name| person(store, name, name).id);
            let source = event(store, "source", BASE).id;
            (ids, source)
        };
        let (ids, source) = setup(&s);
        assert_eq!(setup(&control), (ids.clone(), source.clone()));
        let mut parent = [0, 1, 2, 3];
        let mut stack = Vec::new();
        let mut evidence = Vec::new();
        let mut promises = 0;
        let root = |parent: &[usize; 4], mut i: usize| {
            while parent[i] != i {
                i = parent[i];
            }
            i
        };
        for step in 0..20 {
            let i = next(4);
            let j = root(&parent, i);
            let k = root(&parent, next(4));
            let tag = format!("step-{step}");
            let at = BASE + step + 1;
            match next(7) {
                0 | 1 if j != k => {
                    totals[0] += 1;
                    if parent
                        .iter()
                        .enumerate()
                        .any(|(x, _)| x != j && root(&parent, x) == j)
                    {
                        totals[1] += 1;
                    }
                    let seq = join(&s, &tag, &ids[j], &ids[k], &source);
                    event(&control, &tag, at);
                    stack.push((j, k, seq));
                    parent[j] = k;
                }
                2 if !stack.is_empty() => {
                    totals[2] += 1;
                    let (from, to, seq) = stack.pop().unwrap();
                    s.undo_person_merge(&commit(&tag), &ids[to], seq).unwrap();
                    event(&control, &tag, at);
                    parent[from] = from;
                }
                3 if !evidence.is_empty() => {
                    totals[3] += 1;
                    let ev: String = evidence.swap_remove(next(evidence.len()));
                    for store in [&s, &control] {
                        store.revoke_event(&commit(&tag), &ev).unwrap();
                    }
                }
                4 => {
                    totals[4] += 1;
                    for (store, target) in [(&s, i), (&control, j)] {
                        let (a, b) = if step % 2 == 0 {
                            (target, 4)
                        } else {
                            (4, target)
                        };
                        open_promise(store, &tag, &ids[a], &ids[b], &tag, &source, None);
                    }
                    promises += 1;
                }
                op => {
                    let old = s.get_dossier(&ids[i]).unwrap().facts.pop();
                    let ev = event(&s, &format!("ev-{tag}"), at).id;
                    event(&control, &format!("ev-{tag}"), at);
                    if op == 5
                        && let Some(old) = old
                    {
                        totals[5] += 1;
                        correct(&s, &tag, &old.id, at, &ev);
                        if let Some(prior) = control.get_dossier(&ids[j]).unwrap().facts.pop() {
                            correct(&control, &tag, &prior.id, at, &ev);
                        } else {
                            role(&control, &tag, &ids[j], at, &ev);
                        }
                    } else {
                        totals[6] += 1;
                        role(&s, &tag, &ids[i], at, &ev);
                        role(&control, &tag, &ids[j], at, &ev);
                    }
                    evidence.push(ev);
                }
            }
            let view = s.claims_by_predicate(ClaimPredicate::Role).unwrap();
            let mut seen = std::collections::HashSet::new();
            assert!(
                view.iter().all(|r| seen.insert(&r.subject_id)),
                "seed {seed} step {step}"
            );
            let mut expected = control.list_promises(None).unwrap();
            for p in &mut expected {
                for side in [&mut p.promisor_id, &mut p.beneficiary_id] {
                    if let Some(index) = ids[..4].iter().position(|id| id == side) {
                        *side = ids[root(&parent, index)].clone();
                    }
                }
            }
            assert_eq!(expected.len(), promises);
            assert_eq!(
                s.list_promises(None).unwrap(),
                expected,
                "seed {seed} step {step}"
            );
        }
        for (from, to, seq) in stack.into_iter().rev() {
            s.undo_person_merge(&commit(&format!("undo-{seq}")), &ids[to], seq)
                .unwrap();
            parent[from] = from;
        }
        assert_eq!(parent, [0, 1, 2, 3]);
        assert_eq!(
            s.memory_index().unwrap(),
            control.memory_index().unwrap(),
            "seed {seed}"
        );
        for id in &ids {
            assert_eq!(
                s.get_dossier(id).unwrap(),
                control.get_dossier(id).unwrap(),
                "seed {seed}"
            );
            assert_eq!(
                s.claims_for_subject(id, None).unwrap(),
                control.claims_for_subject(id, None).unwrap(),
                "seed {seed}"
            );
        }
    }
    assert!(totals.iter().all(|n| *n > 0));
    println!(
        "256 fixed seeds, 5120 steps; join/chain/undo/forget/promise/correct/observe counts {totals:?}"
    );
}

#[test]
fn restored_evidence_cannot_reopen_an_occupied_slot() {
    let s = store();
    let a = person(&s, "a", "Avery").id;
    let ev = event(&s, "one", BASE).id;
    let next = event(&s, "two", BASE + 1).id;
    let first = fact_claim(
        &s,
        "old",
        &a,
        "term",
        ClaimPredicate::ContractTerm,
        json!("trial"),
        BASE,
        &ev,
    );
    s.revoke_event(&commit("forget"), &ev).unwrap();
    let replacement = fact_claim(
        &s,
        "new",
        &a,
        "term",
        ClaimPredicate::ContractTerm,
        json!("annual"),
        BASE + 1,
        &next,
    );
    assert!(matches!(
        s.attach_claim_evidence(&commit("attach"), &first.id, evidence(&next)),
        Err(arca_brain::BrainError::Conflict(_))
    ));
    assert_eq!(s.get_dossier(&a).unwrap().facts, vec![replacement]);
}

#[test]
fn email_matches_until_its_expiry() {
    let s = store();
    let a = person(&s, "a", "Avery");
    let ev = event(&s, "event", BASE).id;
    for (address, end) in [("live@example.test", i64::MAX), ("expired@example.test", 2)] {
        s.add_alias(
            &commit(address),
            &a.id,
            NewAlias {
                kind: AliasKind::Email,
                namespace: "local".into(),
                lookup_key: address.into(),
                verified: false,
                valid_from: 1,
                valid_to: Some(end),
            },
            &ev,
        )
        .unwrap();
    }
    assert_eq!(
        attendee(&s, "live", "Avery", "live@example.test", "", &ev),
        a
    );
    assert_ne!(
        attendee(&s, "expired", "Avery", "expired@example.test", "", &ev),
        a
    );
}

#[test]
fn joined_signal_windows_ignore_other_pages_dates_and_revoked_events() {
    let s = store();
    let a = person(&s, "a", "Avery").id;
    let b = person(&s, "b", "Avery Bell").id;
    let v = person(&s, "v", "Observer").id;
    let peer = person(&s, "peer", "Peer").id;
    let ev = event(&s, "event", BASE).id;
    let future = event(&s, "future", BASE + 1).id;
    for (person, event, at) in [
        (&a, &ev, BASE),
        (&b, &ev, BASE),
        (&peer, &ev, BASE),
        (&a, &future, BASE + 1),
    ] {
        for kind in [SignalKind::Give, SignalKind::DirectContact] {
            s.add_signal(SignalInput {
                viewer_id: v.clone(),
                person_id: person.clone(),
                kind,
                event_id: event.clone(),
                occurred_at: at,
                reply_to_event_id: None,
                reply_ms: None,
                weight: (kind == SignalKind::Give).then_some(1),
            })
            .unwrap();
        }
    }
    join(&s, "join", &a, &b, &ev);
    let counts = || {
        (
            s.relationship_temperature_as_of(&v, &a, BASE)
                .unwrap()
                .samples,
            s.contact_heat_as_of(&v, &b, BASE).unwrap().contact_days,
            s.get_dossier_as_of(&b, BASE).unwrap().recent_signals.len(),
        )
    };
    assert_eq!(counts(), (1, 1, 2));
    let mut feed = s.subscribe();
    s.revoke_event(&commit("forget"), &ev).unwrap();
    assert_eq!(counts(), (0, 0, 0));
    let change = feed.try_recv().unwrap();
    assert_eq!(change.entity_ids.len(), 3);
    for id in [v, b, peer] {
        assert!(change.entity_ids.contains(&id));
    }
}

#[test]
fn saved_id_does_not_adopt_another_persons_address_or_an_incompatible_name() {
    let s = store();
    let ev = event(&s, "one", BASE).id;
    let edit = event(&s, "edit", BASE + 1).id;
    let jordan = person(&s, "lee", "Jordan Lee");
    let ford = attendee(&s, "ford", "Jordan Ford", "ford@example.test", "", &ev);
    assert_eq!(
        attendee(
            &s,
            "wrong-address",
            "Jordan",
            "ford@example.test",
            &jordan.id,
            &edit
        ),
        jordan
    );
    assert_eq!(
        attendee(
            &s,
            "wrong-name",
            "Taylor",
            "new@example.test",
            &jordan.id,
            &edit
        ),
        jordan
    );
    assert!(s.list_aliases(&jordan.id).unwrap().is_empty());
    let later = event(&s, "later", BASE + 2).id;
    assert_eq!(
        attendee(
            &s,
            "later-address",
            "Jordan",
            "ford@example.test",
            "",
            &later
        ),
        ford
    );
    assert_ne!(
        attendee(&s, "later-name", "Jordan", "new@example.test", "", &later),
        jordan
    );
}

#[test]
fn legacy_moves_cannot_be_undone_even_if_the_search_index_is_rebuilt() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("legacy.db");
    let s = BrainStore::open(&path).unwrap();
    let a = person(&s, "a", "Dana").id;
    let b = person(&s, "b", "Dana Shin").id;
    let ev = event(&s, "event", BASE).id;
    let old = rusqlite::Connection::open(&path).unwrap();
    // Main names only these columns when it writes into an upgraded file.
    old.execute(
        "INSERT INTO commits (recorded_at, device_id, command_id, request_hash)
        VALUES (10, 'old', 'move', 'hash')",
        [],
    )
    .unwrap();
    let seq = old.last_insert_rowid();
    old.execute(
        "INSERT INTO entity_redirects (from_id, to_id, recorded_from, recorded_to, source_event_id)
                 VALUES (?1, ?2, ?3, NULL, ?4)",
        rusqlite::params![a, b, seq, ev],
    )
    .unwrap();
    assert_eq!(s.latest_person_merge(&b).unwrap(), None);
    assert!(s.undo_person_merge(&commit("undo"), &b, seq).is_err());
    assert_eq!(s.canonical_id(&a).unwrap(), b);
}
