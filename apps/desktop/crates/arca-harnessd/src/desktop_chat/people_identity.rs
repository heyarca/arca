use super::*;
use arca_brain::{BrainError, person_name_key};

pub(super) fn owner_names(s: &App) -> Vec<String> {
    let settings = s
        .briefing
        .settings()
        .map(|(_, settings)| settings)
        .unwrap_or_default();
    super::briefing::records::owner_names(&s.state, &s.memory, &settings)
}

pub(super) fn full_owner_match(key: &str, owner: &str) -> bool {
    let owner = person_name_key(owner);
    let full = owner.contains(' ')
        || (owner.chars().count() >= 3 && owner.chars().all(|c| ('가'..='힣').contains(&c)));
    full && (key == owner || {
        let mut input: Vec<_> = key.split_whitespace().collect();
        let mut owner: Vec<_> = owner.split_whitespace().collect();
        input.sort_unstable();
        owner.sort_unstable();
        input == owner
    })
}

#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "camelCase")]
enum Review {
    Join { other: String, request: String },
    Dismiss { other: String, request: String },
    Undo { seq: i64, request: String },
}

pub(super) fn router(app: App) -> Router {
    Router::new()
        .route("/v3/memory/people/{id}/identity", get(status).post(review))
        .with_state(app)
}

fn reply(result: std::result::Result<Value, BrainError>) -> Response {
    match result {
        Ok(value) => Json(value).into_response(),
        Err(BrainError::Conflict(message)) => {
            let code = match message.as_str() {
                "These people have a promise between them." => "personPromiseConflict",
                "These people have overlapping relationship records." => "personSignalConflict",
                _ => "idempotencyConflict",
            };
            (
                StatusCode::CONFLICT,
                Json(json!({"code":code,"message":message})),
            )
                .into_response()
        }
        Err(BrainError::Invalid(message)) => {
            (StatusCode::BAD_REQUEST, Json(json!({"message":message}))).into_response()
        }
        Err(BrainError::NotFound(_)) => StatusCode::NOT_FOUND.into_response(),
        Err(e) => super::brain::brain_err(e).into_response(),
    }
}

async fn status(State(s): State<App>, Path(id): Path<String>) -> Response {
    let result = tokio::task::spawn_blocking(move || {
        let store = &s.memory.store;
        let owners = owner_names(&s);
        let proposed = store.same_person_candidate(&id, &s.memory.owner, &owners)?;
        let aliases = store.other_person_names(&id)?;
        let undo = store.latest_person_merge(&id)?;
        let owner = owners.first().map(String::as_str).unwrap_or("Me");
        Ok(json!({"suggestion": proposed.map(|p| {
            let name = if p.id == s.memory.owner { owner } else { &p.display_name };
            json!({"id": p.id, "name": name})
        }), "aliases":aliases, "undo":undo}))
    })
    .await;
    reply(result.unwrap_or_else(|_| Err(BrainError::Internal("person review task failed".into()))))
}

async fn review(
    State(s): State<App>,
    Path(id): Path<String>,
    Json(input): Json<Review>,
) -> Response {
    let result = tokio::task::spawn_blocking(move || {
        let store = &s.memory.store;
        let target = match input {
            Review::Join { other, request } => {
                let other = store.canonical_id(&other)?;
                let id = store.canonical_id(&id)?;
                let (old, keep) = if other == s.memory.owner {
                    (id, other)
                } else {
                    (other, id)
                };
                let event = store
                    .record_event(
                        &brain::commit("person-review-event", &request),
                        arca_brain::NewEvent {
                            channel: arca_brain::EventChannel::User,
                            source_account: "local".into(),
                            source_object: request.clone(),
                            source_revision: "1".into(),
                            segment_key: "person-review".into(),
                            thread_key: None,
                            occurred_at: brain::now_ms(),
                            trust: arca_brain::EventTrust::Direct,
                            source_ref: json!({}),
                            content_hash: brain::hash(&request),
                        },
                    )?
                    .value;
                let key = format!("{request}\u{1f}{old}\u{1f}{keep}");
                store
                    .merge_entities(&brain::commit("person-join", &key), &old, &keep, &event.id)?
                    .value
                    .id
            }
            Review::Dismiss { other, request } => {
                let key = format!("{request}\u{1f}{id}\u{1f}{other}");
                store.dismiss_same_person(&brain::commit("person-dismiss", &key), &id, &other)?;
                id
            }
            Review::Undo { seq, request } => {
                if store.latest_person_merge(&id)? != Some(seq) {
                    return Err(BrainError::Conflict("This join has changed.".into()));
                }
                store.undo_person_merge(
                    &brain::commit("person-undo", &format!("{request}/{seq}")),
                    seq,
                )?;
                id
            }
        };
        Ok(json!({"id": target}))
    })
    .await;
    reply(result.unwrap_or_else(|_| Err(BrainError::Internal("person review task failed".into()))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_full_owner_names_resolve_but_given_names_need_review() {
        let dir = tempfile::tempdir().unwrap();
        let memory = brain::Memory::open(
            &dir.path().join("brain.sqlite3"),
            dir.path().join("threads"),
        )
        .unwrap();
        let names = vec!["Mara Vale".into(), "배유나".into()];
        for name in ["mara vale", "Vale Mara", "배유나"] {
            assert_eq!(
                memory.person(&names, name, None, None).unwrap().id,
                memory.owner
            );
        }
        for name in ["Mara", "유나"] {
            let person = memory.person(&names, name, None, None).unwrap();
            assert_ne!(person.id, memory.owner);
            assert_eq!(
                memory
                    .store
                    .same_person_candidate(&person.id, &memory.owner, &names)
                    .unwrap()
                    .unwrap()
                    .id,
                memory.owner
            );
        }
    }
}
