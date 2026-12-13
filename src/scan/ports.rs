use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

/// Probes all ports in parallel, returning the open ones in ascending order.
pub async fn scan(
    ip: Ipv4Addr,
    ports: &[u16],
    connect_timeout: Duration,
    cancel: &CancellationToken,
) -> Vec<u16> {
    let mut tasks = JoinSet::new();
    for &port in ports {
        let cancel = cancel.clone();
        tasks.spawn(async move {
            let address = SocketAddr::from((ip, port));
            let open = tokio::select! {
                _ = cancel.cancelled() => false,
                result = tokio::time::timeout(connect_timeout, tokio::net::TcpStream::connect(address)) => {
                    matches!(result, Ok(Ok(_stream)))
                }
            };
            (port, open)
        });
    }

    let mut open = Vec::new();
    while let Some(result) = tasks.join_next().await {
        if let Ok((port, true)) = result {
            open.push(port);
        }
    }
    open.sort_unstable();
    open
}
