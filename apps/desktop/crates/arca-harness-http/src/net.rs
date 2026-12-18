use std::io;
use std::net::SocketAddr;

/// The address was refused because it is not a loopback address.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("refusing to serve on non-loopback address {addr}")]
pub struct BindError {
    pub addr: SocketAddr,
}

/// Refuses any address whose IP is not loopback. The Harness v3 API only ever serves the
/// local user (docs/rust-rewrite/porting-plan.md section 2.1).
pub fn ensure_loopback(addr: SocketAddr) -> Result<(), BindError> {
    if addr.ip().is_loopback() {
        Ok(())
    } else {
        Err(BindError { addr })
    }
}

/// Serves the router on an already bound listener after checking its local address is
/// loopback. A non-loopback listener is reported as an `io::Error` instead of serving.
pub async fn serve(listener: tokio::net::TcpListener, router: axum::Router) -> io::Result<()> {
    let addr = listener.local_addr()?;
    ensure_loopback(addr).map_err(|err| io::Error::new(io::ErrorKind::PermissionDenied, err))?;
    axum::serve(listener, router).await
}
