use super::*;
use axum::{extract::Request, middleware::Next};
use std::sync::Mutex as SyncMutex;
use tokio::{sync::OwnedRwLockReadGuard, time::Instant};

const IDLE_TIMEOUT: Duration = Duration::from_secs(2 * 60);
const CHECK_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Default)]
pub(super) struct Activity {
    state: Arc<SyncMutex<Usage>>,
    catalog: SyncMutex<Option<Value>>,
}

struct Usage {
    last: Instant,
    in_flight: usize,
    observed_busy: bool,
}

impl Default for Usage {
    fn default() -> Self {
        Self {
            last: Instant::now(),
            in_flight: 0,
            observed_busy: false,
        }
    }
}

impl Activity {
    pub(super) fn touch(&self) {
        self.state.lock().unwrap().last = Instant::now();
    }

    pub(super) fn track(&self) -> InFlight {
        self.state.lock().unwrap().in_flight += 1;
        InFlight(self.state.clone())
    }

    pub(super) fn turn(&self, guard: OwnedRwLockReadGuard<()>) -> Turn {
        Turn {
            _activity: self.track(),
            _update: guard,
        }
    }

    pub(super) fn catalog(&self) -> Option<Value> {
        self.catalog.lock().unwrap().clone()
    }

    pub(super) fn save_catalog(&self, value: &Value) {
        *self.catalog.lock().unwrap() = Some(value.clone());
    }
}

impl Usage {
    fn should_check(&self, timeout: Duration) -> bool {
        self.in_flight == 0 && (self.observed_busy || self.last.elapsed() >= timeout)
    }
}

pub(super) struct InFlight(Arc<SyncMutex<Usage>>);

impl Drop for InFlight {
    fn drop(&mut self) {
        let mut state = self.0.lock().unwrap();
        state.in_flight -= 1;
        state.last = Instant::now();
    }
}

pub(super) struct Turn {
    _activity: InFlight,
    _update: OwnedRwLockReadGuard<()>,
}

pub(super) async fn request(State(s): State<App>, request: Request, next: Next) -> Response {
    let path = request.uri().path();
    let background = request.method() == axum::http::Method::GET
        && (path == "/v3/chat/threads"
            || path == "/v3/chat/providers"
                && axum::extract::Query::<CatalogQuery>::try_from_uri(request.uri())
                    .is_ok_and(|query| query.background));
    if background {
        return next.run(request).await;
    }
    let _activity = s.idle.track();
    next.run(request).await
}

/// Marks a request as come from the phone relay. An extension, not a header: only this layer,
/// which wraps the in-process relay router, can set it.
#[derive(Clone, Copy)]
pub(super) struct FromPhone;

pub(super) async fn relay_request(
    State(s): State<App>,
    mut request: Request,
    next: Next,
) -> Response {
    let _activity = s.idle.track();
    request.extensions_mut().insert(FromPhone);
    next.run(request).await
}

pub(super) async fn reap(s: App) {
    let mut interval = tokio::time::interval(CHECK_INTERVAL);
    interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        interval.tick().await;
        match stop_if_idle(&s, IDLE_TIMEOUT).await {
            Ok(()) => {}
            Err(e) => {
                s.idle.touch();
                eprintln!("Arca engine idle check: {}", e.0);
            }
        }
    }
}

async fn stop_if_idle(s: &Service, timeout: Duration) -> Result<()> {
    if !s.idle.state.lock().unwrap().should_check(timeout) {
        return Ok(());
    }
    let Ok(mut slot) = s.engine.try_lock() else {
        return Ok(());
    };
    let Some(engine) = slot.as_mut() else {
        return Ok(());
    };
    if !engine.alive() {
        *slot = None;
        return Ok(());
    }
    if talk::live_sessions(&mut *s.voice_sessions.lock().await)
        || pending_chat(s).await?
        || terminal_open(engine).await?
    {
        s.idle.state.lock().unwrap().observed_busy = true;
        return Ok(());
    }
    {
        let mut usage = s.idle.state.lock().unwrap();
        if usage.observed_busy {
            // Start the quiet period when an independently running session or PTY ends.
            usage.observed_busy = false;
            usage.last = Instant::now();
            return Ok(());
        }
    }

    // Preserve sidebar history for phone and desktop list requests while T3 is down.
    cache_threads(s, engine).await?;
    if s.idle.catalog().is_none() {
        s.idle.save_catalog(&catalog(&engine.rpc).await?);
    }
    let stopped = {
        // Requests can arrive during the checks above. Commit the stop under the
        // same lock used to admit them, then keep the engine slot locked until exit.
        let usage = s.idle.state.lock().unwrap();
        if !usage.should_check(timeout) {
            return Ok(());
        }
        slot.take().unwrap()
    };
    stopped.stop().await?;
    eprintln!("Arca engine stopped after chat idle timeout");
    Ok(())
}

async fn pending_chat(s: &Service) -> Result<bool> {
    let path = s.state.join("engine/userdata/statev2.sqlite");
    tokio::task::spawn_blocking(move || {
        if brain::active_chat(&path, None)? {
            return Ok(true);
        }
        if !path.try_exists()? {
            return Ok(false);
        }
        let db =
            rusqlite::Connection::open_with_flags(path, rusqlite::OpenFlags::SQLITE_OPEN_READ_ONLY)
                .map_err(|_| Failure("could not open chat state"))?;
        db.query_row(
            "SELECT EXISTS(SELECT 1 FROM orchestration_v2_projection_runtime_requests r
            JOIN orchestration_v2_projection_threads t ON t.thread_id=r.thread_id
            WHERE t.deleted_at IS NULL AND r.status='pending'
              AND json_extract(r.payload_json, '$.responseCapability.type') IS 'live')",
            [],
            |row| row.get(0),
        )
        .map_err(|_| Failure("could not check pending chat questions"))
    })
    .await
    .map_err(|_| Failure("could not check chat activity"))?
}

async fn terminal_open(engine: &Engine) -> Result<bool> {
    // Metadata includes detached tabs and provider PTYs without copying terminal output.
    tokio::time::timeout(Duration::from_secs(3), async {
        let mut stream = engine
            .rpc
            .stream("subscribeTerminalMetadata", &json!({}))
            .await?;
        let value = stream
            .next()
            .await
            .ok_or(Failure("terminal metadata unavailable"))??;
        if value["type"] != "snapshot" {
            return Err(Failure("invalid terminal metadata snapshot"));
        }
        let terminals = value["terminals"]
            .as_array()
            .ok_or(Failure("invalid terminal metadata"))?;
        Ok(terminals
            .iter()
            .any(|t| matches!(t["status"].as_str(), Some("starting" | "running"))))
    })
    .await
    .map_err(|_| Failure("terminal metadata timed out"))?
}

#[cfg(test)]
mod tests;
