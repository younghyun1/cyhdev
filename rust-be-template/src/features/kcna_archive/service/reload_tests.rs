//! Reload behavior while a snapshot is serving.

use std::{
    path::Path,
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    time::Duration,
};

use kcna_archive_core::service::{archive::Archive, params::QueryParams};

use super::{
    archive_service::{KcnaArchiveService, SnapshotLoader},
    state::ServiceState,
    test_snapshot::{corrupt_manifest, write_snapshot},
    tests::{Gate, plain_loader, wait_for},
};
use crate::features::kcna_archive::error::ArchiveError;

fn query(text: &str) -> QueryParams {
    QueryParams {
        q: text.to_owned(),
        ..QueryParams::default()
    }
}

/// A loader that reads at once the first time and blocks on `gate` afterwards,
/// so the startup load completes and the first reload can be held open.
fn blocks_after_first_load(gate: &Arc<Gate>) -> SnapshotLoader {
    blocks_after(gate, 1)
}

/// A loader that reads at once for its first `immediate` calls and blocks on
/// `gate` from then on.
fn blocks_after(gate: &Arc<Gate>, immediate: usize) -> SnapshotLoader {
    let gate = Arc::clone(gate);
    let calls = Arc::new(AtomicUsize::new(0));
    Arc::new(move |directory: &Path| {
        if calls.fetch_add(1, Ordering::SeqCst) >= immediate {
            gate.wait();
        }
        Archive::load_into_memory(directory)
    })
}

/// Polls until a reload is reported as running; a bounded wait keeps a bug from hanging.
async fn wait_for_reload(service: &KcnaArchiveService) -> anyhow::Result<()> {
    for _ in 0..1000 {
        if service.status().await?.reloading {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    anyhow::bail!("no reload was reported as running")
}

#[tokio::test]
async fn a_second_reload_conflicts_and_the_old_snapshot_keeps_serving() -> anyhow::Result<()> {
    let directory = tempfile::tempdir()?;
    write_snapshot(directory.path())?;
    let gate = Arc::new(Gate::default());
    let service =
        KcnaArchiveService::start(directory.path().to_owned(), blocks_after_first_load(&gate))
            .await;
    wait_for(&service, ServiceState::Ready).await?;

    let reload = tokio::spawn({
        let service = service.clone();
        async move { service.reload().await }
    });
    // Wait until the reload holds the gate inside the blocked loader.
    for _ in 0..1000 {
        if service.status().await?.reloading {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(service.status().await?.reloading);
    assert!(matches!(service.reload().await, Err(ArchiveError::Busy)));
    // The old snapshot keeps answering while the reload is blocked.
    assert_eq!(service.search(query("peace")).await?.total, 2);

    gate.release();
    reload.await??;
    let status = service.status().await?;
    assert_eq!(status.state, ServiceState::Ready);
    assert!(!status.reloading && !status.last_reload_failed);
    Ok(())
}

#[tokio::test]
async fn a_failed_reload_keeps_the_old_snapshot_and_reports_it() -> anyhow::Result<()> {
    let directory = tempfile::tempdir()?;
    write_snapshot(directory.path())?;
    let service = KcnaArchiveService::start(directory.path().to_owned(), plain_loader()).await;
    wait_for(&service, ServiceState::Ready).await?;

    corrupt_manifest(directory.path())?;
    assert!(matches!(
        service.reload().await,
        Err(ArchiveError::ReloadFailed)
    ));
    let status = service.status().await?;
    assert_eq!(status.state, ServiceState::Ready);
    assert!(status.last_reload_failed);
    assert_eq!(service.search(query("peace")).await?.total, 2);

    write_snapshot(directory.path())?;
    service.reload().await?;
    assert!(!service.status().await?.last_reload_failed);
    Ok(())
}

#[tokio::test]
async fn a_new_reload_is_reported_instead_of_the_failed_one_before_it() -> anyhow::Result<()> {
    let directory = tempfile::tempdir()?;
    write_snapshot(directory.path())?;
    let gate = Arc::new(Gate::default());
    // The startup load and the failing reload read at once; the next is held.
    let service =
        KcnaArchiveService::start(directory.path().to_owned(), blocks_after(&gate, 2)).await;
    wait_for(&service, ServiceState::Ready).await?;

    corrupt_manifest(directory.path())?;
    assert!(matches!(
        service.reload().await,
        Err(ArchiveError::ReloadFailed)
    ));
    assert!(service.status().await?.last_reload_failed);

    write_snapshot(directory.path())?;
    let reload = tokio::spawn({
        let service = service.clone();
        async move { service.reload().await }
    });
    wait_for_reload(&service).await?;
    let running = service.status().await?;
    assert_eq!(running.state, ServiceState::Ready);
    assert!(running.reloading && !running.last_reload_failed);

    gate.release();
    reload.await??;
    let status = service.status().await?;
    assert!(!status.reloading && !status.last_reload_failed);
    Ok(())
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn reading_the_status_never_makes_a_reload_conflict() -> anyhow::Result<()> {
    let directory = tempfile::tempdir()?;
    write_snapshot(directory.path())?;
    let service = KcnaArchiveService::start(directory.path().to_owned(), plain_loader()).await;
    wait_for(&service, ServiceState::Ready).await?;

    let stop = Arc::new(AtomicBool::new(false));
    let pollers = (0..3)
        .map(|_| {
            let service = service.clone();
            let stop = Arc::clone(&stop);
            tokio::spawn(async move {
                let mut polls = 0_u64;
                while !stop.load(Ordering::Relaxed) {
                    service.status().await?;
                    polls += 1;
                }
                Ok::<u64, ArchiveError>(polls)
            })
        })
        .collect::<Vec<_>>();
    // The reloads run one after another, so only a status read on another
    // thread could make one of them look like a second request.
    let mut outcome = Ok(());
    for _ in 0..40 {
        outcome = service.reload().await;
        if outcome.is_err() {
            break;
        }
    }
    stop.store(true, Ordering::Relaxed);
    let mut polls = 0_u64;
    for poller in pollers {
        polls += poller.await??;
    }
    assert!(outcome.is_ok(), "{outcome:?}");
    assert!(polls > 0);
    Ok(())
}
