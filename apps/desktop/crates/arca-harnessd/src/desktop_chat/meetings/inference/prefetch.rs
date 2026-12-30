use super::*;
use std::sync::atomic::{AtomicU64, Ordering};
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
    total: AtomicU64,
    foreground: tokio::sync::Mutex<()>,
    foreground_total: AtomicU64,
    foreground_started: tokio::sync::Notify,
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

    #[cfg(test)]
    pub(in super::super) fn recording_requested(&self) -> bool {
        self.recording_request.load(Ordering::Relaxed)
    }

    async fn wait_for_foreground(&self) {
        while self.foreground_total.load(Ordering::Relaxed) == 0 {
            self.foreground_started.notified().await;
        }
    }

    pub(super) async fn download(
        s: &MeetingsApp,
        recording: bool,
        requested: Option<&'static str>,
        total: u64,
        fetch: impl Future<Output = Result<PathBuf>>,
    ) -> Result<PathBuf> {
        let _foreground = s.prefetch.foreground.lock().await;
        let required = recording && Engine::installed(s, requested).await.is_none();
        if Self::paused(s) && !required {
            return Err(Failure("speech model download is paused"));
        }
        struct Pending<'a>(&'a AtomicU64);
        impl Drop for Pending<'_> {
            fn drop(&mut self) {
                self.0.store(0, Ordering::Relaxed);
            }
        }
        s.prefetch.foreground_total.store(total, Ordering::Relaxed);
        s.prefetch.foreground_started.notify_one();
        let _pending = Pending(&s.prefetch.foreground_total);
        if required {
            return fetch.await;
        }
        tokio::select! {
            result = fetch => result,
            () = async {
                while !Self::paused(s) {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            } => Err(Failure("speech model download is paused")),
        }
    }

    pub(in super::super) fn warm(s: &MeetingsApp, recording: bool) {
        if recording {
            s.prefetch
                .recording_request
                .store(true, std::sync::atomic::Ordering::Relaxed);
        }
        if s.prefetch.foreground_total.load(Ordering::Relaxed) != 0 {
            return;
        }
        let Ok(mut retry) = s.nano_retry.clone().try_lock_owned() else {
            return;
        };
        if !recording && (Self::paused(s) || retry.is_some_and(|until| Instant::now() < until)) {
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
            if !required()
                && (Self::paused(&s) || retry.is_some_and(|until| Instant::now() < until))
            {
                return;
            }
            if !required() && !resources::permitted(&s, "network").await && !required() {
                return;
            }
            let foreground_waiting = || s.prefetch.foreground_total.load(Ordering::Relaxed) != 0;
            if foreground_waiting() {
                return;
            }
            let fetch = async {
                if nano {
                    nano::install_model(&s.model_dir, nano::PREFETCH_SPEED, || Ok(())).await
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
                () = s.prefetch.wait_for_foreground() => None,
                () = async {
                    loop {
                        tokio::time::sleep(Duration::from_secs(1)).await;
                        if !required() && (Self::paused(&s) || (!resources::permitted(&s, "network").await && !required())) {
                            break;
                        }
                    }
                } => None,
            };
            total.store(0, std::sync::atomic::Ordering::Relaxed);
            if let Some(result) = result {
                *retry = result.is_err().then(|| Instant::now() + RETRY);
            }
        });
    }
}

async fn state(s: &MeetingsApp) -> Status {
    let requested = nano::requested_language(s);
    let nano_ready = nano::Nano::installed(s, requested).await.is_some();
    let whisper_ready = installed_model(s).is_some();
    let wants_nano = nano::helper(s, requested).await.is_some();
    let progress = download_progress(s);
    let (downloaded, total) = if let Some(progress) = progress {
        progress
    } else if wants_nano {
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
        downloading: progress.is_some(),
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

fn download_progress(s: &Meetings) -> Option<(u64, u64)> {
    let background = s.prefetch.total.load(Ordering::Relaxed);
    let foreground = s.prefetch.foreground_total.load(Ordering::Relaxed);
    Some(
        match if foreground == 0 {
            background
        } else {
            foreground
        } {
            nano::BYTES => nano::downloading(&s.model_dir).unwrap_or((0, nano::BYTES)),
            MODEL_BYTES => whisper_progress(&s.model_dir),
            _ => return None,
        },
    )
}

pub(in super::super) fn progress(s: &Meetings) -> Option<Value> {
    let (downloaded, total) = download_progress(s)?;
    Some(json!({"downloaded": downloaded.min(total), "total": total}))
}
