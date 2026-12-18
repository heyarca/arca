use arca_harness_api::{EventCommitted, EventsPage, HarnessService, RunEvent, RunId, UserId};
use axum::response::sse::{Event, KeepAlive, Sse};
use futures_util::Stream;
use std::sync::Arc;
use tokio::sync::broadcast;
use tokio::sync::mpsc;
use tokio_stream::wrappers::ReceiverStream;

const STREAM_BUFFER: usize = 64;

type EventItem = Result<Event, std::convert::Infallible>;
type EventSender = mpsc::Sender<EventItem>;

/// Builds the SSE stream of one run. The caller has already subscribed to the service before
/// reading the initial page, so no committed event falls into a gap.
pub(crate) fn build_run_stream(
    service: Arc<dyn HarnessService>,
    user: UserId,
    run_id: RunId,
    rx: broadcast::Receiver<EventCommitted>,
    initial: EventsPage,
    cursor: Option<u64>,
) -> Sse<impl Stream<Item = EventItem>> {
    let (tx, rx_out) = mpsc::channel::<EventItem>(STREAM_BUFFER);
    tokio::spawn(stream_task(service, user, run_id, rx, initial, cursor, tx));
    Sse::new(ReceiverStream::new(rx_out)).keep_alive(KeepAlive::default())
}

async fn stream_task(
    service: Arc<dyn HarnessService>,
    user: UserId,
    run_id: RunId,
    mut rx: broadcast::Receiver<EventCommitted>,
    initial: EventsPage,
    cursor: Option<u64>,
    tx: EventSender,
) {
    let mut last_sent = match initial {
        EventsPage::Events { events } => {
            if send_run_events(&tx, &events).await.is_err() {
                return;
            }
            events.last().map(|event| event.sequence).or(cursor)
        }
        EventsPage::Snapshot { run, events } => {
            let last_sequence = run.last_event_sequence;
            if send_snapshot(&tx, run, events).await.is_err() {
                return;
            }
            Some(last_sequence)
        }
    };
    if reached_terminal(&service, &user, &run_id, &mut last_sent, &tx).await {
        return;
    }
    loop {
        let next = tokio::select! {
            item = rx.recv() => item,
            _ = tx.closed() => return,
        };
        match next {
            Ok(committed) => {
                if !is_pending(&committed, &run_id, last_sent) {
                    continue;
                }
                if flush(&service, &user, &run_id, &mut last_sent, &tx)
                    .await
                    .is_err()
                {
                    return;
                }
            }
            Err(broadcast::error::RecvError::Lagged(_)) => {
                if flush(&service, &user, &run_id, &mut last_sent, &tx)
                    .await
                    .is_err()
                {
                    return;
                }
            }
            Err(broadcast::error::RecvError::Closed) => {
                reached_terminal(&service, &user, &run_id, &mut last_sent, &tx).await;
                return;
            }
        }
        if reached_terminal(&service, &user, &run_id, &mut last_sent, &tx).await {
            return;
        }
    }
}

fn is_pending(committed: &EventCommitted, run_id: &RunId, last_sent: Option<u64>) -> bool {
    committed.run_id == *run_id && committed.sequence > last_sent.unwrap_or(0)
}

/// Reads everything committed after `last_sent` and sends it. A snapshot response is sent as
/// one `snapshot` event and moves the cursor to the run's last sequence.
async fn flush(
    service: &Arc<dyn HarnessService>,
    user: &UserId,
    run_id: &RunId,
    last_sent: &mut Option<u64>,
    tx: &EventSender,
) -> Result<(), ()> {
    let page = service
        .events_after(user, run_id, *last_sent)
        .await
        .map_err(|_| ())?;
    match page {
        EventsPage::Events { events } => {
            send_run_events(tx, &events).await?;
            if let Some(event) = events.last() {
                *last_sent = Some(event.sequence);
            }
        }
        EventsPage::Snapshot { run, events } => {
            let last_sequence = run.last_event_sequence;
            send_snapshot(tx, run, events).await?;
            *last_sent = Some(last_sequence);
        }
    }
    Ok(())
}

/// Once the run is terminal, flushes every event up to the terminal summary's
/// `lastEventSequence` straight from the service (notification hints are irrelevant here:
/// commits can precede their broadcast and a receiver can be lagged or closed), then sends the
/// final `end` event with that cursor and reports that the stream may close. The `end` event
/// goes out only once the delivered cursor equals that sequence: a flush that stalls short of
/// it, or a read error, closes the stream without `end` so the client reconnects from its
/// cursor instead of treating a claimed cursor it never received as delivered.
async fn reached_terminal(
    service: &Arc<dyn HarnessService>,
    user: &UserId,
    run_id: &RunId,
    last_sent: &mut Option<u64>,
    tx: &EventSender,
) -> bool {
    let summary = match service.get_run(user, run_id).await {
        Ok(summary) => summary,
        Err(_) => return true,
    };
    if !summary.state.is_terminal() {
        return false;
    }
    let target = summary.last_event_sequence;
    while last_sent.unwrap_or(0) < target {
        let before = *last_sent;
        if flush(service, user, run_id, last_sent, tx).await.is_err() {
            return true;
        }
        if *last_sent == before {
            return true;
        }
    }
    if *last_sent != Some(target) {
        return true;
    }
    let end = Event::default()
        .event("end")
        .data(serde_json::json!({ "lastEventSequence": target }).to_string());
    let _ = tx.send(Ok(end)).await;
    true
}

async fn send_run_events(tx: &EventSender, events: &[RunEvent]) -> Result<(), ()> {
    for event in events {
        let data = serde_json::to_string(event).map_err(|_| ())?;
        let item = Event::default()
            .id(event.sequence.to_string())
            .event("run-event")
            .data(data);
        tx.send(Ok(item)).await.map_err(|_| ())?;
    }
    Ok(())
}

async fn send_snapshot(
    tx: &EventSender,
    run: arca_harness_api::RunSummary,
    events: Vec<RunEvent>,
) -> Result<(), ()> {
    let last_sequence = run.last_event_sequence;
    let page = EventsPage::Snapshot { run, events };
    let data = serde_json::to_string(&page).map_err(|_| ())?;
    let item = Event::default()
        .id(last_sequence.to_string())
        .event("snapshot")
        .data(data);
    tx.send(Ok(item)).await.map_err(|_| ())
}
