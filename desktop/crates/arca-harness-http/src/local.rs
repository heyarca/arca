//! Per-user Unix socket serving: connections are accepted only from peers running as this
//! process's effective user id, and every request is attributed to the provisioned service
//! identity without any Authorization header.

use std::io;
use std::time::Duration;

use tokio::net::UnixListener;
use tokio::net::UnixStream;

/// Serves the router on a Unix socket. Only peers whose peer credential uid equals this
/// process's effective uid are accepted; every other peer is closed before any HTTP byte is
/// read from it.
pub async fn serve_unix(listener: UnixListener, router: axum::Router) -> io::Result<()> {
    axum::serve(PeerFilteredUnixListener { inner: listener }, router).await
}

struct PeerFilteredUnixListener {
    inner: UnixListener,
}

impl axum::serve::Listener for PeerFilteredUnixListener {
    type Io = UnixStream;
    type Addr = tokio::net::unix::SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            match self.inner.accept().await {
                Ok((stream, addr)) => {
                    if peer_uid_allowed(peer_cred_uid(&stream), effective_uid()) {
                        return (stream, addr);
                    }
                }
                Err(err) => handle_accept_error(err).await,
            }
        }
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        self.inner.local_addr()
    }
}

/// The uid of the connected peer, or None when the platform does not expose a peer
/// credential for the stream.
pub(crate) fn peer_cred_uid(stream: &UnixStream) -> Option<u32> {
    stream.peer_cred().ok().map(|credential| credential.uid())
}

pub(crate) fn effective_uid() -> u32 {
    // geteuid has no failure mode and does not touch memory.
    unsafe { libc::geteuid() }
}

/// A peer may talk to the Harness only when it runs as the same user; an unverifiable peer is
/// treated as a different user.
pub(crate) fn peer_uid_allowed(peer_uid: Option<u32>, effective_uid: u32) -> bool {
    peer_uid.is_some_and(|uid| uid == effective_uid)
}

async fn handle_accept_error(err: io::Error) {
    if !is_connection_error(&err) {
        // Retry after a pause, as axum's own listeners do for transient resource limits.
        tokio::time::sleep(Duration::from_secs(1)).await;
    }
}

fn is_connection_error(err: &io::Error) -> bool {
    matches!(
        err.kind(),
        io::ErrorKind::ConnectionRefused
            | io::ErrorKind::ConnectionAborted
            | io::ErrorKind::ConnectionReset
    )
}

#[cfg(test)]
mod tests {
    use super::peer_uid_allowed;

    #[test]
    fn peer_uid_must_match_the_effective_uid() {
        assert!(peer_uid_allowed(Some(501), 501));
        assert!(!peer_uid_allowed(Some(502), 501));
        assert!(!peer_uid_allowed(None, 501));
    }
}
