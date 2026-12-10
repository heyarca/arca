use super::*;
use arca_audio::{
    MonotonicClock, OwnerSessions, Recording,
    macos::{CoreAudioSystemAudio, CpalMicrophone},
};

pub(super) struct Active {
    id: Uuid,
    recording: Recording,
}
impl Active {
    /// The meeting this recording becomes, and how far into it the recording is now.
    pub(super) fn position(&self) -> (Uuid, u64) {
        (
            self.id,
            self.recording.snapshot().elapsed.as_millis() as u64,
        )
    }

    /// An idle slot that occupies the capture lock like a live recording.
    /// The sources are never started, so no device is opened.
    #[cfg(test)]
    pub(super) fn occupying(id: Uuid) -> Active {
        Active {
            id,
            recording: recorder(false),
        }
    }
}
fn recorder(system: bool) -> Recording {
    Recording::new(
        Box::<CpalMicrophone>::default(),
        system.then(|| {
            Box::<CoreAudioSystemAudio>::default() as Box<dyn arca_audio::SystemAudioSource>
        }),
        Box::<MonotonicClock>::default(),
    )
}
pub(super) async fn command(
    State(s): State<MeetingsApp>,
    Path(action): Path<String>,
    Json(choice): Json<Choice>,
) -> Result<Json<Value>> {
    let mut slot = s.capture.lock().await;
    let sessions = OwnerSessions::open(&s.chat.state, "desktop")?;
    if action == "start" {
        if slot.is_some() {
            return Err(Failure("a recording is already active"));
        }
        let id = Uuid::new_v4();
        let dir = sessions.create(&id.to_string())?;
        let mut recording = recorder(true);
        if recording.start(&dir).is_err() {
            recording = recorder(false);
            if recording.start(&dir).is_err() {
                drop(recording);
                sessions.remove_empty_session(&id.to_string())?;
                return Err(Failure("microphone could not start"));
            }
        }
        *slot = Some(Active { id, recording });
        let app = s.clone();
        tokio::spawn(async move {
            loop {
                tokio::time::sleep(Duration::from_millis(25)).await;
                let mut guard = app.capture.lock().await;
                let Some(a) = guard.as_mut().filter(|a| a.id == id) else {
                    break;
                };
                if a.recording.poll().is_err() {
                    *guard = None;
                    break;
                }
            }
        });
    } else if action == "stop" || action == "recover" {
        let id = if action == "recover" {
            if slot.is_some() {
                return Err(Failure("a recording is already active"));
            }
            let c = recoverable_sessions(&s, &sessions)?
                .into_iter()
                .next()
                .ok_or(Failure("no recoverable recording"))?;
            if !c.finished {
                let mut r = recorder(false);
                r.recover(&sessions.open_prepared(&c.session_id)?)?;
                r.stop()?;
            }
            Uuid::parse_str(&c.session_id).map_err(|_| Failure("invalid capture id"))?
        } else {
            let mut active = slot.take().ok_or(Failure("no active recording"))?;
            active.recording.stop()?;
            active.id
        };
        fs::create_dir_all(s.folder(id))?;
        s.enqueue(id, choice)?;
        return Ok(Json(json!(id)));
    } else if action == "pause" || action == "resume" {
        let a = slot.as_mut().ok_or(Failure("no active recording"))?;
        if action == "pause" {
            a.recording.pause()?
        } else {
            a.recording.resume()?
        }
    } else if action != "status" {
        return Err(Failure("unknown recording command"));
    }
    let state = if let Some(a) = slot.as_ref() {
        let snap = a.recording.snapshot();
        json!({"phase":format!("{:?}",snap.phase).to_lowercase(),"elapsedMs":snap.elapsed.as_millis(),"sessionId":a.id,"recoverable":false})
    } else {
        let recoverable = !recoverable_sessions(&s, &sessions)?.is_empty();
        json!({"phase":"idle","elapsedMs":0,"sessionId":null,"recoverable":recoverable})
    };
    Ok(Json(state))
}

fn recoverable_sessions(
    s: &Meetings,
    sessions: &OwnerSessions,
) -> Result<Vec<arca_audio::SessionCandidate>> {
    let mut recoverable = Vec::new();
    for candidate in sessions.candidates()? {
        let id =
            Uuid::parse_str(&candidate.session_id).map_err(|_| Failure("invalid capture id"))?;
        if !recording_tools::is_deleted(s, id)?
            && !sessions.remove_empty_session(&candidate.session_id)?
            && (!candidate.finished || !s.folder(id).join("meeting.json").try_exists()?)
        {
            recoverable.push(candidate);
        }
    }
    Ok(recoverable)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_failed_captures_do_not_offer_recovery() {
        let temp = tempfile::tempdir().unwrap();
        let sessions = OwnerSessions::open(temp.path(), "desktop").unwrap();
        let id = Uuid::new_v4().to_string();
        sessions.create(&id).unwrap();
        let s = super::super::tests::service_with(
            temp.path(),
            share::Share::new(Arc::new(share::Offline)),
        );
        assert!(recoverable_sessions(&s, &sessions).unwrap().is_empty());
        assert!(sessions.candidates().unwrap().is_empty());
    }
}
