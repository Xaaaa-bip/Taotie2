//! Local TCP port forwarding (`TcpListener::accept` <-> `TunnelConnector::connect`).

use std::sync::{Arc, Mutex};

use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpListener;
use tokio::sync::watch;
use ws_core::Result;

use super::{
    is_transient_accept_error, relay_bidirectional, TunnelConnector, TunnelRunState, TunnelStats,
    TunnelStatus,
};

/// Handle a single accepted local TCP stream by opening an upstream stream via `connector`
/// and relaying bytes bidirectionally.
pub async fn handle_forward_stream<S>(
    client: S,
    connector: Arc<dyn TunnelConnector>,
    stats: Arc<TunnelStats>,
    shutdown: watch::Receiver<bool>,
) -> Result<()>
where
    S: AsyncRead + AsyncWrite + Unpin,
{
    let upstream = connector.connect().await?;
    relay_bidirectional(client, upstream, stats, shutdown).await
}

pub(crate) async fn run_forward_listener(
    listener: TcpListener,
    connector: Arc<dyn TunnelConnector>,
    stats: Arc<TunnelStats>,
    mut shutdown: watch::Receiver<bool>,
    run_state: Arc<Mutex<TunnelRunState>>,
) {
    loop {
        let accepted = tokio::select! {
            _ = shutdown.wait_for(|&stopped| stopped) => break,
            res = listener.accept() => res,
        };
        match accepted {
            Ok((stream, _peer)) => {
                let _ = stream.set_nodelay(true);
                let conn = connector.clone();
                let st = stats.clone();
                let sd = shutdown.clone();
                tokio::spawn(async move {
                    let _ = handle_forward_stream(stream, conn, st, sd).await;
                });
            }
            Err(e) => {
                if is_transient_accept_error(&e) {
                    continue;
                }
                if let Ok(mut s) = run_state.lock() {
                    s.status = TunnelStatus::Error;
                    s.error = Some(e.to_string());
                }
                break;
            }
        }
    }
}
