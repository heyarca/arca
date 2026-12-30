//! The calendar event a running recording belongs to, shown while it records:
//! its title and who was invited. An invitation is not attendance, so nothing
//! here marks anyone as present.
//!
//! Calendars often carry only an address or an account handle for a guest. The
//! name the person gives an address is kept on this Mac and used for every
//! later meeting with that address.

use super::super::idle::FromPhone;
use super::*;
use arca_audio::OwnerSessions;
use axum::Extension;
use serde::Deserialize;
use std::collections::BTreeMap;

const NAMES: &str = "people-names.json";
/// How far from the recording's start an event may begin and still be the one it was made for.
pub(super) const NEAR: i64 = 10 * 60_000;
/// Twelve hours or more is an all-day block, not a meeting.
const ALL_DAY: i64 = 12 * 3_600_000;
static NAMES_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The one event a recording started at `start` was made for. An event that begins about then
/// wins over one still running, so back-to-back meetings resolve to the next one. Two equally
/// good events give nothing: a wrong title and wrong names are worse than none.
pub(super) fn pick(items: &[arca_connectors::Item], start: i64) -> Option<&arca_connectors::Item> {
    let open: Vec<_> = items
        .iter()
        .filter(|item| {
            item.reference["endAt"]
                .as_i64()
                .is_some_and(|end| end > start && end - item.at < ALL_DAY)
                && item.at <= start + NEAR
        })
        .collect();
    let near: Vec<_> = open
        .iter()
        .copied()
        .filter(|item| item.at >= start - NEAR)
        .collect();
    match (near.as_slice(), open.as_slice()) {
        ([only], _) | ([], [only]) => Some(only),
        _ => None,
    }
}

fn key(email: &str) -> String {
    email.trim().to_lowercase()
}

fn names(s: &Meetings) -> Result<BTreeMap<String, String>> {
    let path = s.dir.join(NAMES);
    if path.try_exists()? {
        super::read(&path)
    } else {
        Ok(BTreeMap::new())
    }
}

/// Guests with the names the person gave their addresses, in the calendar's own shape.
pub(super) fn with_known_names(s: &Meetings, guests: &[Value]) -> Vec<Value> {
    let known = names(s).unwrap_or_default();
    guests
        .iter()
        .cloned()
        .map(|mut guest| {
            if let Some(name) = guest["email"].as_str().and_then(|e| known.get(&key(e))) {
                guest["name"] = json!(name);
            }
            guest
        })
        .collect()
}

/// When the microphone started. Its folder can be much older, because macOS may ask for access in
/// between. The folder's time stands in only if the start could not be saved.
fn started_at(s: &Meetings, id: Uuid) -> Result<Option<i64>> {
    let session = id.to_string();
    let sessions = OwnerSessions::open_existing(&s.chat.state, "desktop")?;
    let Some(candidate) = sessions
        .candidates()?
        .into_iter()
        .find(|candidate| candidate.session_id == session)
    else {
        return Ok(None);
    };
    let started = sessions
        .open_prepared(&session)
        .and_then(|dir| dir.capture_started())
        .ok()
        .flatten();
    Ok(started.or_else(|| {
        let made = candidate.created_at.duration_since(UNIX_EPOCH).ok()?;
        Some(made.as_millis() as i64)
    }))
}

fn view(s: &Meetings, event: &arca_connectors::Item) -> Value {
    let text = |value: &Value| {
        value
            .as_str()
            .map(str::trim)
            .filter(|v| !v.is_empty())
            .map(str::to_owned)
    };
    let people: Vec<Value> = with_known_names(s, &event.participants)
        .iter()
        .filter_map(|guest| {
            let email = text(&guest["email"]).filter(|e| share::valid_email(e));
            // An address in the name field is not a name.
            let name = text(&guest["name"]).filter(|n| !share::valid_email(n));
            (name.is_some() || email.is_some()).then(|| json!({"name": name, "email": email}))
        })
        .collect();
    json!({
        "title": event.body.trim().chars().take(200).collect::<String>(),
        "people": people,
    })
}

/// Whether the person was never asked for Calendar access and has no other calendar connected.
/// Someone who refused is not asked again here.
async fn unasked(s: &Meetings) -> bool {
    use super::super::calendar::Authorization::{NotDetermined, WriteOnly};
    let eligible = || {
        calendars::choices(&s.chat).is_some_and(|c| {
            calendars::enabled(&c, calendars::MAC)
                && calendars::account(&c, calendars::GOOGLE).is_none()
                && (!calendars::enabled(&c, calendars::GOOGLE) || !s.share.has_google_calendar(s))
        })
    };
    eligible()
        && matches!(
            s.chat.calendar.access().await,
            Ok((NotDetermined | WriteOnly, _))
        )
        && eligible()
}

/// Null when no single event fits, or this is not one of the owner's recordings.
pub(super) async fn read(
    State(s): State<MeetingsApp>,
    phone: Option<Extension<FromPhone>>,
    Path(id): Path<Uuid>,
) -> Result<Json<Value>> {
    require_local(phone)?;
    let Some(start) = started_at(&s, id)? else {
        return Ok(Json(Value::Null));
    };
    let items = s.share.events_at(&s, start).await;
    let Some(event) = pick(&items, start) else {
        return Ok(Json(if items.is_empty() && unasked(&s).await {
            json!({"title": "", "people": [], "needsAccess": true})
        } else {
            Value::Null
        }));
    };
    let mut view = view(&s, event);
    // Names Memory already has, offered while naming an address.
    view["known"] = json!(
        s.brain()
            .list_people()
            .unwrap_or_default()
            .into_iter()
            .filter(|p| p.id != s.chat.memory.owner && !p.display_name.contains('@'))
            .map(|p| p.display_name)
            .collect::<Vec<_>>()
    );
    Ok(Json(view))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Name {
    email: String,
    name: String,
}

/// Remembers what to call an address. An empty name forgets it.
pub(super) async fn name(
    State(s): State<MeetingsApp>,
    phone: Option<Extension<FromPhone>>,
    Json(body): Json<Name>,
) -> Result<Json<Value>> {
    require_local(phone)?;
    let name = body.name.trim();
    if !share::valid_email(body.email.trim()) {
        return Err(Failure("invalid participant email"));
    }
    if name.chars().any(char::is_control) || name.chars().count() > 254 {
        return Err(Failure("invalid participant name"));
    }
    let _writing = NAMES_LOCK
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    let mut all = names(&s)?;
    if name.is_empty() {
        all.remove(&key(&body.email));
    } else {
        all.insert(key(&body.email), name.to_owned());
    }
    write(&s.dir.join(NAMES), &all)?;
    Ok(Json(json!({})))
}

#[cfg(test)]
mod tests {
    use super::super::tests::service_with;
    use super::*;
    use tempfile::tempdir;

    const START: i64 = 1_800_000_000_000;
    const MINUTE: i64 = 60_000;

    fn event(title: &str, from: i64, to: i64, guests: Value) -> arca_connectors::Item {
        arca_connectors::Item {
            account: "a".into(),
            id: title.into(),
            at: START + from * MINUTE,
            body: title.into(),
            participants: guests.as_array().cloned().unwrap_or_default(),
            candidates: vec![],
            reference: json!({"endAt": START + to * MINUTE}),
        }
    }
    fn picked(events: &[(&str, i64, i64)]) -> Option<String> {
        let items: Vec<_> = events
            .iter()
            .map(|(title, from, to)| event(title, *from, *to, json!([])))
            .collect();
        pick(&items, START).map(|item| item.body.clone())
    }

    #[test]
    fn one_event_is_chosen_only_when_it_is_clear_which_meeting_this_is() {
        assert_eq!(picked(&[("now", -2, 58)]).as_deref(), Some("now"));
        assert_eq!(picked(&[("soon", 9, 60)]).as_deref(), Some("soon"));
        assert_eq!(
            picked(&[("late join", -40, 20)]).as_deref(),
            Some("late join")
        );
        // Started five minutes before the hour, while the previous meeting still runs.
        assert_eq!(
            picked(&[("previous", -55, 5), ("next", 5, 65)]).as_deref(),
            Some("next")
        );
        assert_eq!(
            picked(&[("holiday", -600, 840), ("now", 0, 30)]).as_deref(),
            Some("now")
        );
        assert_eq!(picked(&[("a", 0, 30), ("b", 0, 60)]), None);
        assert_eq!(picked(&[("a", -30, 30), ("b", -40, 60)]), None);
        assert_eq!(picked(&[("over", -60, 0), ("later", 11, 60)]), None);
        assert_eq!(picked(&[]), None);
    }

    #[tokio::test]
    async fn a_choice_changed_during_access_suppresses_the_prompt() {
        use crate::desktop_chat::calendar::*;
        struct Changing(PathBuf, Value);
        impl CalendarProvider for Changing {
            fn calendars(&self) -> ProviderResult<(Authorization, Vec<CalendarSummary>)> {
                fs::write(&self.0, self.1.to_string()).unwrap();
                Ok((Authorization::NotDetermined, vec![]))
            }
            fn request_access(&self) -> ProviderResult<Authorization> {
                unreachable!()
            }
            fn write(&self, _: &WriteDraft) -> ProviderResult<Written> {
                unreachable!()
            }
            fn find(&self, _: &WriteDraft) -> ProviderResult<Option<String>> {
                unreachable!()
            }
        }
        for (choice, prompt) in [
            (json!({}), true),
            (
                json!({"MACCALENDAR":{"id":null,"generation":Uuid::new_v4()}}),
                false,
            ),
            (
                json!({"GOOGLECALENDAR":{"id":"first","generation":Uuid::new_v4()}}),
                false,
            ),
        ] {
            let dir = tempdir().unwrap();
            let mut app = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
            let s = Arc::get_mut(&mut Arc::get_mut(&mut app).unwrap().chat).unwrap();
            let path = s.state.join("calendar-choices.json");
            s.calendar = Calendar::with_provider(
                Arc::new(Changing(path.clone(), choice)),
                dir.path().join("writes"),
            );
            assert_eq!(unasked(&app).await, prompt);
            assert!(path.exists());
        }
    }

    #[tokio::test]
    async fn a_name_given_once_replaces_the_address_until_it_is_cleared() {
        let dir = tempdir().unwrap();
        let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
        let item = event(
            "Weekly",
            0,
            60,
            json!([
                {"name": "rowan77@example.com", "email": "rowan77@example.com"},
                {"name": "I", "email": "i@example.com"},
                {"name": "Room 4", "email": ""},
                {"name": "", "email": ""},
            ]),
        );
        let people = |s: &Meetings| view(s, &item)["people"].clone();
        assert_eq!(
            people(&s),
            json!([
                {"name": null, "email": "rowan77@example.com"},
                {"name": "I", "email": "i@example.com"},
                {"name": "Room 4", "email": null},
            ])
        );
        let set = |email: &str, to: &str| {
            name(
                State(s.clone()),
                None,
                Json(Name {
                    email: email.into(),
                    name: to.into(),
                }),
            )
        };
        let _ = set("Rowan77@Example.com", " Rowan Kim ").await.unwrap();
        let _ = set("i@example.com", "Juniper").await.unwrap();
        assert_eq!(people(&s)[0]["name"], "Rowan Kim");
        assert_eq!(people(&s)[1]["name"], "Juniper");
        let _ = set("i@example.com", "").await.unwrap();
        assert_eq!(people(&s)[1]["name"], "I");
        assert_eq!(people(&s)[0]["name"], "Rowan Kim");
        assert!(set("not an address", "X").await.is_err());
        assert!(set("i@example.com", "a\nb").await.is_err());
    }

    #[tokio::test]
    async fn a_recording_begins_when_its_microphone_does() {
        let dir = tempdir().unwrap();
        let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
        let id = Uuid::new_v4();
        let sessions = OwnerSessions::open(&s.chat.state, "desktop").unwrap();
        let session = sessions.create(&id.to_string()).unwrap();
        let made = started_at(&s, id).unwrap().unwrap();
        session.mark_capture_started(made + 90_000).unwrap();
        assert_eq!(started_at(&s, id).unwrap(), Some(made + 90_000));
        assert_eq!(started_at(&s, Uuid::new_v4()).unwrap(), None);
    }

    #[tokio::test]
    async fn the_phone_and_unknown_recordings_get_nothing() {
        let dir = tempdir().unwrap();
        let s = service_with(dir.path(), share::Share::new(Arc::new(share::Offline)));
        let id = Uuid::new_v4();
        let phone = Some(Extension(FromPhone));
        assert!(read(State(s.clone()), phone, Path(id)).await.is_err());
        drop(OwnerSessions::open(&s.chat.state, "desktop").unwrap());
        let Json(found) = read(State(s), None, Path(id)).await.unwrap();
        assert_eq!(found, Value::Null);
    }
}
