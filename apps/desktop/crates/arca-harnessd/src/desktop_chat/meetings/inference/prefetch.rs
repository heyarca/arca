use super::*;
use std::time::Instant;

const PAUSE_FILE: &str = "prefetch-paused";
const RETRY: Duration = Duration::from_secs(60 * 60);

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
struct Status {
    paused: bool,
    downloading: bool,
    downloaded: u64,
    total: u64,
    ready: bool,
}

#[derive(Default)]
pub(in super::super) struct Prefetch {
    total: std::sync::atomic::AtomicU64,
    recording_request: std::sync::atomic::AtomicBool,
}

impl Prefetch {
    fn paused(s: &Meetings) -> bool {
        s.model_dir.join(PAUSE_FILE).exists()
    }

    pub(in super::super) fn recording_ended(&self) {
        self.recording_request
            .store(false, std::sync::atomic::Ordering::Relaxed);
    }

    fn receiving(&self) -> bool {
        self.total.load(std::sync::atomic::Ordering::Relaxed) != 0
    }

    pub(in super::super) fn warm(s: &MeetingsApp, recording: bool) {
        if Self::paused(s) {
            return;
        }
        if recording {
            s.prefetch
                .recording_request
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
        let Ok(mut retry) = s.nano_retry.clone().try_lock_owned() else {
            return;
        };
        if !recording && retry.is_some_and(|until| Instant::now() < until) {
            return;
        }
        let s = s.clone();
        tokio::spawn(async move {
            let requested = nano::requested_language(&s);
            let installed = Engine::installed(&s, requested).await;
            let nano = nano::helper(&s, requested).await.is_some();
            if matches!(installed, Some(Engine::Nano(_)))
                || (!nano && (installed.is_some() || decoder(&s).is_none()))
            {
                return;
            }
            let required = || {
                installed.is_none()
                    && s.prefetch
                        .recording_request
                        .load(std::sync::atomic::Ordering::Relaxed)
            };
            if !required() && !resources::permitted(&s, "network").await && !required() {
                return;
            }
            let fetch = async {
                if nano {
                    nano::install_model(&s.model_dir, || Ok(())).await
                } else {
                    model(&s.model_dir, || Ok(())).await
                }
            };
            let total = &s.prefetch.total;
            total.store(
                if nano { nano::BYTES } else { MODEL_BYTES },
                std::sync::atomic::Ordering::Relaxed,
            );
            let result = tokio::select! {
                result = fetch => Some(result),
                () = async {
                    loop {
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        if Self::paused(&s) || (!required() && !resources::permitted(&s, "network").await && !required()) {
                            break;
                        }
                    }
                } => None,
            };
            total.store(0, std::sync::atomic::Ordering::Relaxed);
            *retry = result
                .is_some_and(|r| r.is_err())
                .then(|| Instant::now() + RETRY);
        });
    }
}

async fn state(s: &MeetingsApp) -> Status {
    let requested = nano::requested_language(s);
    let nano_ready = nano::Nano::installed(s, requested).await.is_some();
    let whisper_ready = installed_model(s).is_some();
    let wants_nano = nano::helper(s, requested).await.is_some();
    let (downloaded, total) = if wants_nano {
        if nano_ready {
            (nano::BYTES, nano::BYTES)
        } else {
            nano::downloading(&s.model_dir).unwrap_or((0, nano::BYTES))
        }
    } else if whisper_ready {
        (MODEL_BYTES, MODEL_BYTES)
    } else if decoder(s).is_some() {
        whisper_progress(&s.model_dir)
    } else {
        (0, 0)
    };
    Status {
        paused: Prefetch::paused(s),
        downloading: s.prefetch.receiving(),
        downloaded: downloaded.min(total),
        total,
        ready: nano_ready || (!wants_nano && whisper_ready),
    }
}

pub(in super::super) async fn get(
    State(s): State<MeetingsApp>,
    phone: Option<Extension<super::super::super::idle::FromPhone>>,
) -> Result<Json<Value>> {
    require_local(phone)?;
    Prefetch::warm(&s, false);
    Ok(Json(json!(state(&s).await)))
}

#[derive(Deserialize)]
pub(in super::super) struct Pause {
    paused: bool,
}

pub(in super::super) async fn set(
    State(s): State<MeetingsApp>,
    phone: Option<Extension<super::super::super::idle::FromPhone>>,
    Json(choice): Json<Pause>,
) -> Result<Json<Value>> {
    require_local(phone)?;
    let path = s.model_dir.join(PAUSE_FILE);
    if choice.paused {
        fs::create_dir_all(&s.model_dir)?;
        fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(false)
            .open(&path)?;
    } else {
        match fs::remove_file(&path) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(e.into()),
        }
        Prefetch::warm(&s, false);
    }
    Ok(Json(json!(state(&s).await)))
}

pub(in super::super) fn progress(s: &Meetings) -> Option<Value> {
    let (downloaded, total) = match s.prefetch.total.load(std::sync::atomic::Ordering::Relaxed) {
        nano::BYTES => nano::downloading(&s.model_dir).unwrap_or((0, nano::BYTES)),
        MODEL_BYTES => whisper_progress(&s.model_dir),
        _ => return None,
    };
    Some(json!({"downloaded": downloaded.min(total), "total": total}))
}
