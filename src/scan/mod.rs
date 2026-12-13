pub mod arp;
pub mod dns;
pub mod oui;
pub mod ping;
pub mod ports;

use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

use tokio::sync::mpsc::UnboundedSender;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;

use crate::range::Range;

pub const CONCURRENCY: usize = 128;
pub const PING_ATTEMPTS: u8 = 2;
pub const PING_TIMEOUT: Duration = Duration::from_millis(1000);
pub const DNS_TIMEOUT: Duration = Duration::from_secs(2);
pub const PROGRESS_INTERVAL: Duration = Duration::from_millis(100);

#[derive(Clone, Debug)]
pub struct ScanConfig {
    pub ports: Vec<u16>,
    pub connect_timeout: Duration,
}

#[derive(Clone, Debug)]
pub enum ScanEvent {
    Started {
        generation: u64,
        total: u64,
    },
    HostAlive {
        ip: Ipv4Addr,
        ping_ms: Option<f64>,
    },
    HostPorts {
        ip: Ipv4Addr,
        ports: Vec<u16>,
    },
    HostName {
        ip: Ipv4Addr,
        name: Option<String>,
    },
    HostMac {
        ip: Ipv4Addr,
        mac: Option<String>,
        vendor: Option<String>,
    },
    Progress {
        done: u64,
        alive: u64,
        open: u64,
    },
    Warning(String),
    Finished {
        completed: bool,
        done: u64,
        total: u64,
        alive: u64,
        open: u64,
    },
}

struct HostOutcome {
    alive: bool,
    open: bool,
}

/// Probes the whole range with bounded concurrency and emits row updates.
pub async fn run_scan(
    range: Range,
    config: ScanConfig,
    generation: u64,
    tx: UnboundedSender<ScanEvent>,
    cancel: CancellationToken,
) {
    let total = range.len();
    let _ = tx.send(ScanEvent::Started { generation, total });

    let ping_enabled = ping::Pinger::new().is_some();
    if !ping_enabled {
        let _ = tx.send(ScanEvent::Warning(
            "Ping unavailable (kernel refuses unprivileged ICMP); hosts are detected by open ports only".into(),
        ));
    }
    let dns = dns::Dns::new();

    let mut hosts = range.iter();
    let mut tasks: JoinSet<Option<HostOutcome>> = JoinSet::new();
    let mut done: u64 = 0;
    let mut alive: u64 = 0;
    let mut open: u64 = 0;
    let mut last_progress = Instant::now();
    let mut cancelled = false;

    loop {
        while tasks.len() < CONCURRENCY {
            let Some(ip) = hosts.next() else {
                break;
            };
            let config = config.clone();
            let dns = dns.clone();
            let tx = tx.clone();
            let cancel = cancel.clone();
            tasks.spawn(async move { probe_host(ip, config, ping_enabled, dns, tx, cancel).await });
        }
        if tasks.is_empty() {
            break;
        }

        let joined = tokio::select! {
            _ = cancel.cancelled() => {
                cancelled = true;
                break;
            }
            joined = tasks.join_next() => joined,
        };
        let Some(result) = joined else {
            break;
        };
        done += 1;
        match result {
            Ok(Some(outcome)) => {
                if outcome.alive {
                    alive += 1;
                    if outcome.open {
                        open += 1;
                    }
                }
            }
            Ok(None) => {}
            Err(error) => {
                if !error.is_cancelled() {
                    eprintln!("probe task failed: {error}");
                }
            }
        }

        if last_progress.elapsed() >= PROGRESS_INTERVAL {
            last_progress = Instant::now();
            let _ = tx.send(ScanEvent::Progress { done, alive, open });
        }
    }

    if cancelled {
        tasks.shutdown().await;
    }
    let _ = tx.send(ScanEvent::Progress { done, alive, open });
    let _ = tx.send(ScanEvent::Finished {
        completed: !cancelled,
        done,
        total,
        alive,
        open,
    });
}

async fn probe_host(
    ip: Ipv4Addr,
    config: ScanConfig,
    ping_enabled: bool,
    dns: Option<dns::Dns>,
    tx: UnboundedSender<ScanEvent>,
    cancel: CancellationToken,
) -> Option<HostOutcome> {
    let ping_future = async {
        if !ping_enabled {
            return None;
        }
        ping::echo(ip, PING_ATTEMPTS, PING_TIMEOUT, &cancel).await
    };
    let ports_future = ports::scan(ip, &config.ports, config.connect_timeout, &cancel);
    tokio::pin!(ping_future);
    tokio::pin!(ports_future);

    let mut ping_pending = true;
    let mut ports_pending = true;
    let mut open_ports: Vec<u16> = Vec::new();
    let mut announced = false;

    loop {
        if !ping_pending && !ports_pending {
            break;
        }
        tokio::select! {
            biased;
            _ = cancel.cancelled() => return None,
            reply = &mut ping_future, if ping_pending => {
                ping_pending = false;
                if reply.is_some() {
                    announced = true;
                    if tx.send(ScanEvent::HostAlive { ip, ping_ms: reply }).is_err() {
                        return None;
                    }
                }
            }
            found = &mut ports_future, if ports_pending => {
                ports_pending = false;
                open_ports = found;
                if !open_ports.is_empty() && !announced {
                    announced = true;
                    if tx.send(ScanEvent::HostAlive { ip, ping_ms: None }).is_err() {
                        return None;
                    }
                }
                if announced
                    && tx.send(ScanEvent::HostPorts { ip, ports: open_ports.clone() }).is_err()
                {
                    return None;
                }
            }
        }
    }

    if !announced {
        return Some(HostOutcome {
            alive: false,
            open: false,
        });
    }

    if let Some(mac) = arp::lookup(ip) {
        let vendor = oui::vendor(&mac).map(str::to_string);
        let _ = tx.send(ScanEvent::HostMac {
            ip,
            mac: Some(arp::format_mac(&mac)),
            vendor,
        });
    } else {
        let _ = tx.send(ScanEvent::HostMac {
            ip,
            mac: None,
            vendor: None,
        });
    }

    if let Some(dns) = dns {
        // Keep the probe slot free while the resolver works; late answers are
        // dropped with the scan channel.
        tokio::spawn(async move {
            let name = dns.lookup(ip).await;
            let _ = tx.send(ScanEvent::HostName { ip, name });
        });
    }

    Some(HostOutcome {
        alive: true,
        open: !open_ports.is_empty(),
    })
}
