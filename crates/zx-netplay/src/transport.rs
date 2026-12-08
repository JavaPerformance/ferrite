//! Datagram transports: real UDP, plus the trait the session talks to (so
//! tests and the network simulator in [`crate::sim`] can stand in).

use std::io;
use std::net::{SocketAddr, UdpSocket};

/// An unreliable datagram socket, non-blocking. Datagrams may be lost,
/// duplicated or reordered; the protocol copes with all three.
pub trait Transport: Send {
    /// Send one datagram. Failing to send (buffer full, network down) is
    /// not fatal for the session: it counts as a lost packet.
    fn send_to(&mut self, data: &[u8], to: SocketAddr) -> io::Result<()>;
    /// The next waiting datagram, or `Ok(None)` if there is none.
    fn recv_from(&mut self, buf: &mut [u8]) -> io::Result<Option<(usize, SocketAddr)>>;
    fn local_addr(&self) -> io::Result<SocketAddr>;
}

/// A non-blocking `std::net::UdpSocket`.
pub struct UdpTransport {
    socket: UdpSocket,
}

impl UdpTransport {
    pub fn bind(addr: SocketAddr) -> io::Result<UdpTransport> {
        let socket = UdpSocket::bind(addr)?;
        socket.set_nonblocking(true)?;
        Ok(UdpTransport { socket })
    }

    pub fn from_socket(socket: UdpSocket) -> io::Result<UdpTransport> {
        socket.set_nonblocking(true)?;
        Ok(UdpTransport { socket })
    }
}

impl Transport for UdpTransport {
    fn send_to(&mut self, data: &[u8], to: SocketAddr) -> io::Result<()> {
        self.socket.send_to(data, to).map(|_| ())
    }

    fn recv_from(&mut self, buf: &mut [u8]) -> io::Result<Option<(usize, SocketAddr)>> {
        loop {
            match self.socket.recv_from(buf) {
                Ok((n, from)) => return Ok(Some((n, from))),
                Err(e) if e.kind() == io::ErrorKind::WouldBlock => return Ok(None),
                // Windows reports an ICMP "port unreachable" for an earlier
                // send as a reset on the next receive; Linux may report
                // refused. Neither says anything about this datagram.
                Err(e)
                    if matches!(
                        e.kind(),
                        io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionRefused | io::ErrorKind::Interrupted
                    ) =>
                {
                    continue
                }
                Err(e) => return Err(e),
            }
        }
    }

    fn local_addr(&self) -> io::Result<SocketAddr> {
        self.socket.local_addr()
    }
}
