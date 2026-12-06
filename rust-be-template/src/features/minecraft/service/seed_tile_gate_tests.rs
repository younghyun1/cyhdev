//! Profile refreshes share the observation slot with public reads and wait for it briefly.

use super::super::{
    observation_gate::{COOLDOWN, Phase},
    seed_profile_refresh::GATE_WAIT,
    world_query::OPERATION_DEADLINE,
};
use super::tests::{query, service, wire};
use super::*;
use std::time::Duration;
use tokio::{
    io::{AsyncBufReadExt, AsyncWriteExt, BufReader},
    time::Instant,
};

/// Serve seed profiles until aborted and count the accepted connections.
async fn serve_profiles(
    listener: tokio::net::UnixListener,
    accepted: Arc<std::sync::atomic::AtomicUsize>,
) -> anyhow::Result<()> {
    loop {
        let (stream, _) = listener.accept().await?;
        accepted.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        let mut reader = BufReader::new(stream);
        let mut line = String::new();
        reader.read_line(&mut line).await?;
        reader
            .get_mut()
            .write_all(format!("{}\n", wire(now_ms()?)).as_bytes())
            .await?;
    }
}

#[tokio::test]
async fn refresh_waits_out_a_cooldown_instead_of_rejecting_the_tile() -> anyhow::Result<()> {
    let path = std::env::temp_dir().join(format!("seed-wait-{}.sock", uuid::Uuid::new_v4()));
    let listener = tokio::net::UnixListener::bind(&path)?;
    let backend = service(path.clone())?;
    let accepted = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let server = tokio::spawn(serve_profiles(listener, Arc::clone(&accepted)));
    // A public read has just finished: the slot is free but cooling down.
    let cooldown = Duration::from_millis(300);
    backend
        .world
        .gate
        .try_begin(OPERATION_DEADLINE)?
        .finish(cooldown);
    let started = Instant::now();
    let tile = backend.tile(query()).await?;
    assert_eq!(tile.indices.len(), 4096);
    assert!(started.elapsed() >= cooldown - Duration::from_millis(5));
    assert_eq!(accepted.load(std::sync::atomic::Ordering::SeqCst), 1);
    // The refresh itself ends with the ordinary cooldown for the next public read.
    assert!(matches!(
        backend.world.gate.phase(),
        Some(Phase::CoolingDown { .. })
    ));
    server.abort();
    tokio::fs::remove_file(&path).await?;
    Ok(())
}

#[tokio::test]
async fn refresh_gives_up_when_the_slot_stays_taken_past_its_bound() -> anyhow::Result<()> {
    let path = std::env::temp_dir().join(format!("seed-busy-{}.sock", uuid::Uuid::new_v4()));
    let listener = tokio::net::UnixListener::bind(&path)?;
    let backend = service(path.clone())?;
    let accepted = Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let server = tokio::spawn(serve_profiles(listener, Arc::clone(&accepted)));
    // An unreported reservation outlasts the wait, so the refresh is refused at once.
    drop(backend.world.gate.try_begin(OPERATION_DEADLINE)?);
    let refused = Instant::now();
    assert!(matches!(backend.tile(query()).await, Err(MapError::Busy)));
    assert!(refused.elapsed() < GATE_WAIT);
    // A running observation is waited for, but only up to the bound.
    backend.world.gate.set_phase(Phase::Idle).await;
    let running = backend.world.gate.try_begin(OPERATION_DEADLINE)?;
    let started = Instant::now();
    assert!(matches!(backend.tile(query()).await, Err(MapError::Busy)));
    assert!(started.elapsed() >= GATE_WAIT);
    assert!(started.elapsed() < GATE_WAIT + Duration::from_secs(2));
    assert_eq!(accepted.load(std::sync::atomic::Ordering::SeqCst), 0);
    // Once the observation ends, the next tile request refreshes normally.
    running.finish(COOLDOWN);
    assert_eq!(backend.tile(query()).await?.indices.len(), 4096);
    assert_eq!(accepted.load(std::sync::atomic::Ordering::SeqCst), 1);
    server.abort();
    tokio::fs::remove_file(&path).await?;
    Ok(())
}
