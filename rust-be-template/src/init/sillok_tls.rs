//! Route one TLS name before the website handshake. The relay terminates its own TLS.

use std::{io, path::PathBuf, sync::Arc, time::Duration};

use rustls::server::Acceptor;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, copy_bidirectional},
    net::UnixStream,
    sync::Semaphore,
    time::timeout,
};

const HOST: &str = "sillok.cyhdev.com";
const MAX_PREFIX: u64 = 64 * 1024;
const HELLO_TIMEOUT: Duration = Duration::from_secs(5);
const SOCKET_TIMEOUT: Duration = Duration::from_secs(2);

/// The destination is fixed at startup and never derived from client input.
pub(super) struct Route {
    socket: PathBuf,
    slots: Semaphore,
}

impl Route {
    /// Disabling routing avoids all additional reads and buffering.
    pub(super) fn from_env(total: usize) -> io::Result<Option<Arc<Self>>> {
        let Some(value) = std::env::var_os("CYHDEV_SILLOK_SOCKET") else {
            return Ok(None);
        };
        match Self::new(value.into(), total) {
            Ok(route) => Ok(Some(Arc::new(route))),
            Err(error) => Err(error),
        }
    }

    /// Leave capacity for website requests even if every relay connection is long lived.
    pub(super) fn new(socket: PathBuf, total: usize) -> io::Result<Self> {
        if !socket.is_absolute() || socket.file_name().is_none() || total < 2 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Set an absolute CYHDEV_SILLOK_SOCKET and allow at least two connections",
            ));
        }
        Ok(Self {
            socket,
            slots: Semaphore::new((total / 4).clamp(1, 128)),
        })
    }

    /// Return the exact website prefix. A forwarded connection never enters the HTTP stack.
    /// Keeping the pump in the accept future binds it to shutdown and both admission permits.
    pub(super) async fn dispatch<S>(&self, stream: &mut S) -> io::Result<Vec<u8>>
    where
        S: AsyncRead + AsyncWrite + Unpin,
    {
        let (relay, bytes) = match timeout(HELLO_TIMEOUT, classify(stream)).await {
            Ok(Ok(result)) => result,
            Ok(Err(error)) => return Err(error),
            Err(_) => return Err(io::ErrorKind::TimedOut.into()),
        };
        if !relay {
            return Ok(bytes);
        }
        let _slot = match self.slots.try_acquire() {
            Ok(slot) => slot,
            Err(_) => return Err(io::ErrorKind::WouldBlock.into()),
        };
        let mut upstream = match timeout(SOCKET_TIMEOUT, self.connect(&bytes)).await {
            Ok(Ok(socket)) => socket,
            Ok(Err(error)) => return Err(error),
            Err(_) => return Err(io::ErrorKind::TimedOut.into()),
        };
        drop(bytes);
        match copy_bidirectional(stream, &mut upstream).await {
            // The acceptor must return no HTTP service for a completed TLS tunnel.
            Ok(_) => Err(io::ErrorKind::ConnectionAborted.into()),
            Err(error) => Err(error),
        }
    }

    /// Bind the first write to the same short deadline as the local connect.
    async fn connect(&self, bytes: &[u8]) -> io::Result<UnixStream> {
        let mut socket = match UnixStream::connect(&self.socket).await {
            Ok(socket) => socket,
            Err(error) => return Err(error),
        };
        match socket.write_all(bytes).await {
            Ok(()) => Ok(socket),
            Err(error) => Err(error),
        }
    }
}

/// Feed complete or fragmented records to rustls while retaining every byte for the chosen peer.
/// A read can include records beyond ClientHello. Replaying only the parsed portion loses data.
async fn classify<S: AsyncRead + Unpin>(stream: &mut S) -> io::Result<(bool, Vec<u8>)> {
    let mut source = stream.take(MAX_PREFIX);
    let mut acceptor = Acceptor::default();
    let mut bytes = Vec::with_capacity(4096);
    loop {
        let start = bytes.len();
        match source.read_buf(&mut bytes).await {
            Ok(0) => return Err(io::ErrorKind::UnexpectedEof.into()),
            Ok(_) => {}
            Err(error) => return Err(error),
        }
        let mut chunk = &bytes[start..];
        while !chunk.is_empty() {
            match acceptor.read_tls(&mut chunk) {
                Ok(0) => return Err(io::ErrorKind::InvalidData.into()),
                Ok(_) => {}
                Err(error) => return Err(error),
            }
            match acceptor.accept() {
                Ok(Some(accepted)) => {
                    let relay = accepted
                        .client_hello()
                        .server_name()
                        .is_some_and(|name| name.eq_ignore_ascii_case(HOST));
                    return Ok((relay, bytes));
                }
                Ok(None) => {}
                Err(_) => return Err(io::ErrorKind::InvalidData.into()),
            }
        }
    }
}
