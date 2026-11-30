use tokio::sync::mpsc;

use crate::client::ConnectionCommand;
use crate::client::ServerEvent;
use crate::error::T3Error;
use crate::event::ThreadItem;
use crate::ids::ThreadId;

/// A live `orchestration.subscribeThread` stream. It tracks the last delivered
/// sequence so `T3Client::reconnect` resumes with that exclusive cursor.
#[derive(Debug)]
pub struct ThreadStream {
    commands: mpsc::Sender<ConnectionCommand>,
    request_id: String,
    thread_id: ThreadId,
    initial_after_sequence: Option<u64>,
    request_completion_marker: bool,
    events: mpsc::Receiver<ServerEvent>,
    last_sequence: Option<u64>,
    finished: bool,
}

impl ThreadStream {
    pub(crate) fn new(
        commands: mpsc::Sender<ConnectionCommand>,
        request_id: String,
        thread_id: ThreadId,
        initial_after_sequence: Option<u64>,
        request_completion_marker: bool,
        events: mpsc::Receiver<ServerEvent>,
    ) -> Self {
        Self {
            commands,
            request_id,
            thread_id,
            initial_after_sequence,
            request_completion_marker,
            events,
            last_sequence: None,
            finished: false,
        }
    }

    /// The exclusive resume cursor: the last delivered event sequence, or the
    /// snapshot sequence that replaced the view.
    pub fn last_sequence(&self) -> Option<u64> {
        self.last_sequence
    }

    pub fn thread_id(&self) -> &ThreadId {
        &self.thread_id
    }

    pub fn requested_completion_marker(&self) -> bool {
        self.request_completion_marker
    }

    /// The cursor this subscription started with.
    pub fn initial_after_sequence(&self) -> Option<u64> {
        self.initial_after_sequence
    }

    /// Yields the next stream item, or `None` after the subscription ended
    /// cleanly. A failed frame surfaces once as `Err`, then the stream ends.
    pub async fn next(&mut self) -> Option<Result<ThreadItem, T3Error>> {
        if self.finished {
            return None;
        }
        let event = self.events.recv().await?;
        match event {
            ServerEvent::Value(value) => match serde_json::from_value::<ThreadItem>(value) {
                Ok(item) => {
                    self.last_sequence = item.cursor().or(self.last_sequence);
                    Some(Ok(item))
                }
                Err(error) => {
                    self.finished = true;
                    Some(Err(T3Error::protocol(
                        crate::client::SUBSCRIBE_THREAD_RPC_TAG,
                        format!("undecodable stream item: {error}"),
                    )))
                }
            },
            ServerEvent::Exit(exit) => {
                self.finished = true;
                exit.failure()
                    .map(|failure| Err(T3Error::rejected(failure)))
            }
            ServerEvent::Failed(error) => {
                self.finished = true;
                Some(Err(error))
            }
        }
    }
}

impl Drop for ThreadStream {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.commands.try_send(ConnectionCommand::Send(
                serde_json::to_string(&crate::frame::ClientFrame::Interrupt {
                    request_id: self.request_id.clone(),
                })
                .unwrap_or_default(),
            ));
        }
    }
}

/// Any streaming RPC (for example `terminal.attach`): raw chunk values until the server exits.
/// Dropping it interrupts the request.
#[derive(Debug)]
pub struct RpcStream {
    commands: mpsc::Sender<ConnectionCommand>,
    request_id: String,
    events: mpsc::Receiver<ServerEvent>,
    finished: bool,
}

impl RpcStream {
    pub(crate) fn new(
        commands: mpsc::Sender<ConnectionCommand>,
        request_id: String,
        events: mpsc::Receiver<ServerEvent>,
    ) -> Self {
        Self {
            commands,
            request_id,
            events,
            finished: false,
        }
    }

    pub async fn next(&mut self) -> Option<Result<serde_json::Value, T3Error>> {
        if self.finished {
            return None;
        }
        match self.events.recv().await? {
            ServerEvent::Value(value) => Some(Ok(value)),
            ServerEvent::Exit(exit) => {
                self.finished = true;
                exit.failure()
                    .map(|failure| Err(T3Error::rejected(failure)))
            }
            ServerEvent::Failed(error) => {
                self.finished = true;
                Some(Err(error))
            }
        }
    }
}

impl Drop for RpcStream {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.commands.try_send(ConnectionCommand::Send(
                serde_json::to_string(&crate::frame::ClientFrame::Interrupt {
                    request_id: self.request_id.clone(),
                })
                .unwrap_or_default(),
            ));
        }
    }
}
