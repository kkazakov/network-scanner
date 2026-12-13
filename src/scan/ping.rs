use std::io;
use std::net::{Ipv4Addr, SocketAddr, UdpSocket};
use std::os::fd::{FromRawFd, IntoRawFd};
use std::time::{Duration, Instant};

use socket2::{Domain, Protocol, SockAddr, Socket, Type};
use tokio::io::unix::AsyncFd;
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

const PAYLOAD: &[u8; 8] = b"nscanner";
const HEADER_LEN: usize = 8;

pub struct Pinger;

impl Pinger {
    /// Checks that unprivileged ICMP sockets can be used.
    pub fn new() -> Option<Self> {
        let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::ICMPV4)).ok()?;
        socket.set_nonblocking(true).ok()?;
        let packet = echo_request(0);
        let destination = SockAddr::from(SocketAddr::from((Ipv4Addr::LOCALHOST, 0)));
        match socket.send_to(&packet, &destination) {
            Ok(_) => Some(Self),
            Err(err) if err.kind() == io::ErrorKind::WouldBlock => Some(Self),
            Err(_) => None,
        }
    }
}

/// Sends up to `attempts` echo requests and returns the first round trip in ms.
pub async fn echo(
    ip: Ipv4Addr,
    attempts: u8,
    per_attempt: Duration,
    cancel: &CancellationToken,
) -> Option<f64> {
    for sequence in 0..u16::from(attempts) {
        if cancel.is_cancelled() {
            return None;
        }
        if let Some(rtt) = echo_once(ip, sequence, per_attempt).await {
            return Some(rtt);
        }
    }
    None
}

async fn echo_once(ip: Ipv4Addr, sequence: u16, duration: Duration) -> Option<f64> {
    let socket = Socket::new(Domain::IPV4, Type::DGRAM, Some(Protocol::ICMPV4)).ok()?;
    socket.set_nonblocking(true).ok()?;
    // An ICMP datagram socket is just a file descriptor; std's UdpSocket gives
    // blocking-style send/recv wrappers around it.
    let socket = unsafe { UdpSocket::from_raw_fd(socket.into_raw_fd()) };
    // SAFETY: the socket owns the descriptor and is not replaced or closed while
    // it is registered with the reactor; it is unregistered on drop.
    let async_socket = unsafe { AsyncFd::register(socket) }.ok()?;

    let destination = SocketAddr::from((ip, 0));
    let packet = echo_request(sequence);
    let started = Instant::now();

    match async_socket.get_ref().send_to(&packet, destination) {
        Ok(_) => {}
        Err(err) if err.kind() == io::ErrorKind::WouldBlock => {
            let mut guard = timeout(duration, async_socket.writable())
                .await
                .ok()?
                .ok()?;
            guard
                .try_io(|inner| inner.get_ref().send_to(&packet, destination))
                .ok()?
                .ok()?;
        }
        Err(_) => return None,
    }

    let mut buffer = [0u8; 1500];
    loop {
        let remaining = duration.checked_sub(started.elapsed())?;
        if remaining.is_zero() {
            return None;
        }
        let mut guard = timeout(remaining, async_socket.readable())
            .await
            .ok()?
            .ok()?;
        match guard.try_io(|inner| inner.get_ref().recv(&mut buffer)) {
            Ok(Ok(len)) => {
                if let Some((0, reply_sequence)) = parse_reply(&buffer[..len])
                    && reply_sequence == sequence
                {
                    return Some(started.elapsed().as_secs_f64() * 1000.0);
                }
            }
            Ok(Err(_)) => return None,
            Err(_would_block) => continue,
        }
    }
}

fn echo_request(sequence: u16) -> [u8; HEADER_LEN + PAYLOAD.len()] {
    let mut packet = [0u8; HEADER_LEN + PAYLOAD.len()];
    packet[0] = 8; // echo request
    packet[6..8].copy_from_slice(&sequence.to_be_bytes());
    packet[HEADER_LEN..].copy_from_slice(PAYLOAD);
    let checksum = checksum(&packet);
    packet[2..4].copy_from_slice(&checksum.to_be_bytes());
    packet
}

/// Returns the ICMP type and echo sequence, skipping an IPv4 header if present.
fn parse_reply(buffer: &[u8]) -> Option<(u8, u16)> {
    let offset = if buffer.first().is_some_and(|byte| byte >> 4 == 4) {
        usize::from(buffer[0] & 0x0f) * 4
    } else {
        0
    };
    let icmp = buffer.get(offset..)?;
    if icmp.len() < HEADER_LEN {
        return None;
    }
    Some((icmp[0], u16::from_be_bytes([icmp[6], icmp[7]])))
}

fn checksum(data: &[u8]) -> u16 {
    let mut sum = 0u32;
    let mut chunks = data.chunks_exact(2);
    for chunk in &mut chunks {
        sum += u32::from(u16::from_be_bytes([chunk[0], chunk[1]]));
    }
    if let Some(&last) = chunks.remainder().first() {
        sum += u32::from(last) << 8;
    }
    while sum >> 16 != 0 {
        sum = (sum & 0xffff) + (sum >> 16);
    }
    !(sum as u16)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checksum_matches_known_value() {
        // RFC 1071 example: IPv4 header with a zeroed checksum field.
        let header = [
            0x45, 0x00, 0x00, 0x73, 0x00, 0x00, 0x40, 0x00, 0x40, 0x11, 0x00, 0x00, 0xc0, 0xa8,
            0x00, 0x01, 0xc0, 0xa8, 0x00, 0xc7,
        ];
        assert_eq!(checksum(&header), 0xb861);

        let packet = echo_request(0);
        assert_eq!(packet[..2], [8, 0]);
        assert_eq!(&packet[2..4], &0x524a_u16.to_be_bytes());
    }

    #[test]
    fn parses_icmp_without_ip_header() {
        let mut packet = echo_request(7);
        packet[0] = 0; // echo reply
        assert_eq!(parse_reply(&packet), Some((0, 7)));
    }

    #[test]
    fn parses_icmp_behind_ip_header() {
        let mut raw = vec![
            0x45, 0, 0, 28, 0, 0, 0, 0, 64, 1, 0, 0, 127, 0, 0, 1, 127, 0, 0, 1,
        ];
        let mut icmp = echo_request(9);
        icmp[0] = 0;
        raw.extend_from_slice(&icmp);
        assert_eq!(parse_reply(&raw), Some((0, 9)));
    }

    #[test]
    fn rejects_short_packets() {
        assert_eq!(parse_reply(&[]), None);
        assert_eq!(parse_reply(&[0, 1, 2]), None);
    }
}
