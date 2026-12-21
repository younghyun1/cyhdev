//! Exercise actual rustls handshakes and the same admission wrapper as the live listener.

use super::{connection_acceptor::LimitedAcceptor, sillok_tls::Route};
use crate::util::connection_limit::ConnectionLimiter;
use axum_server::accept::{Accept, NoDelayAcceptor};
use rustls::{ClientConfig, ClientConnection, RootCertStore};
use std::{error::Error, io, sync::Arc, time::Duration};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt, duplex},
    net::{TcpListener, TcpStream, UnixListener},
    time::timeout,
};

type Test = Result<(), Box<dyn Error>>;

/// No certificate or server private key is needed to exercise the first flight.
fn hello(host: &'static str, sni: bool) -> Result<Vec<u8>, Box<dyn Error>> {
    let mut config = ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()?
    .with_root_certificates(RootCertStore::empty())
    .with_no_client_auth();
    config.enable_sni = sni;
    let mut client = ClientConnection::new(Arc::new(config), host.try_into()?)?;
    let mut bytes = Vec::new();
    client.write_tls(&mut bytes)?;
    Ok(bytes)
}

#[tokio::test]
async fn normal_sessions_replay_all_bytes_through_the_site_acceptor() -> Test {
    let dir = tempfile::tempdir()?;
    let route = Arc::new(Route::new(dir.path().join("absent"), 12)?);
    let limiter = ConnectionLimiter::new("test", 12, 2);
    let acceptor =
        LimitedAcceptor::new(NoDelayAcceptor::new(), limiter).with_tls_route(Some(route));
    let listener = TcpListener::bind("127.0.0.1:0").await?;
    for (name, sni) in [
        ("cyhdev.com", true),
        ("sillok.cyhdev.com.example", true),
        ("other-sillok.cyhdev.com", true),
        ("sillok.cyhdev.com", false),
    ] {
        let mut client = TcpStream::connect(listener.local_addr()?).await?;
        let (socket, _) = listener.accept().await?;
        let mut bytes = hello(name, sni)?;
        bytes.extend_from_slice(b"trailing bytes");
        client.write_all(&bytes).await?;
        let (mut normal, ()) = acceptor.accept(socket, ()).await?;
        let mut replayed = vec![0; bytes.len()];
        for chunk in replayed.chunks_mut(17) {
            normal.read_exact(chunk).await?;
        }
        assert_eq!(bytes, replayed);
        client.write_all(b"after").await?;
        let mut after = [0; 5];
        normal.read_exact(&mut after).await?;
        assert_eq!(&after, b"after");
    }
    Ok(())
}

#[tokio::test]
async fn fragmented_hello_and_long_lived_tunnel_hold_a_bounded_slot() -> Test {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("relay");
    let listener = UnixListener::bind(&path)?;
    let route = Route::new(path, 4)?;
    let mut bytes = hello("SILLOK.cyhdev.com", true)?;
    bytes.extend_from_slice(b"following record");
    let (mut input, mut proxy) = duplex(23);
    let pump = async { route.dispatch(&mut proxy).await };
    let exchange = async {
        let send = async { input.write_all(&bytes).await };
        let read = async {
            let (mut relay, _) = listener.accept().await?;
            let mut received = vec![0; bytes.len()];
            relay.read_exact(&mut received).await?;
            assert_eq!(bytes, received);
            let mut extra = &bytes[..];
            let mut second = tokio::io::join(&mut extra, tokio::io::sink());
            assert_eq!(
                route.dispatch(&mut second).await.err().map(|e| e.kind()),
                Some(io::ErrorKind::WouldBlock)
            );
            relay.write_all(b"reply").await?;
            relay.shutdown().await
        };
        tokio::try_join!(send, read)?;
        let mut result = [0; 5];
        input.read_exact(&mut result).await?;
        assert_eq!(&result, b"reply");
        input.shutdown().await
    };
    let (result, sent) = timeout(Duration::from_secs(4), async {
        tokio::join!(pump, exchange)
    })
    .await?;
    sent?;
    assert_eq!(
        result.err().map(|e| e.kind()),
        Some(io::ErrorKind::ConnectionAborted)
    );
    Ok(())
}

#[tokio::test]
async fn malformed_or_unavailable_routes_do_not_fall_back_to_the_site() -> Test {
    let dir = tempfile::tempdir()?;
    let route = Route::new(dir.path().join("missing"), 4)?;
    for bytes in [
        b"GET / HTTP/1.1".to_vec(),
        vec![22, 3, 1],
        hello("sillok.cyhdev.com", true)?,
    ] {
        let mut stream = tokio::io::join(&bytes[..], tokio::io::sink());
        assert!(route.dispatch(&mut stream).await.is_err());
    }
    assert!(Route::new("relay.sock".into(), 100).is_err());
    assert!(Route::new(dir.path().join("socket"), 1).is_err());
    Ok(())
}
