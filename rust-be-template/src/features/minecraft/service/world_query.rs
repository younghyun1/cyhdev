//! Single-flight world observations over a same-user Unix socket.
//!
//! Terrain reads are never cached. The catalog is the one exception: it lists enabled
//! worlds and the block registry, which only change with a squaremap reload or a server
//! restart, so one short-lived copy answers page loads without spending the slot.

use super::{
    observation_gate::{COOLDOWN, ObservationGate, Reservation},
    world_wire,
};
use crate::features::minecraft::{
    domain::{map_data::MapData, map_query::MapQuery},
    error::MapError,
};
use std::{
    future::Future,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
    sync::{RwLock, oneshot},
    time::Instant,
};

const MAX_REPLY: usize = 2 * 1024 * 1024;
/// Longer than the plugin's own fifteen-second deadline, so Paper always gives up first.
pub(super) const OPERATION_DEADLINE: Duration = Duration::from_secs(20);
/// Long enough to absorb a burst of page loads, short enough that a world enabled or
/// disabled by a squaremap reload shows up within half a minute.
pub(super) const CATALOG_TTL: Duration = Duration::from_secs(30);

pub struct WorldQueryService {
    pub(super) path: Option<PathBuf>,
    pub(super) predictor: Option<PathBuf>,
    pub(super) prediction_cache: Arc<super::prediction_cache::PredictionCache>,
    pub(super) gate: ObservationGate,
    /// One slot, replaced in place; response validation bounds it to sixteen worlds and
    /// 4096 block identifiers.
    pub(super) catalog: RwLock<Option<(Instant, MapData)>>,
}

impl WorldQueryService {
    pub fn from_environment() -> anyhow::Result<Self> {
        let mut service =
            Self::from_path(std::env::var_os("MINECRAFT_WORLD_SOCKET").map(PathBuf::from))?;
        service.predictor = std::env::var_os("MINECRAFT_SEED_WORKER").map(PathBuf::from);
        if let Some(path) = &service.predictor {
            anyhow::ensure!(
                path.is_absolute() && path.is_file(),
                "MINECRAFT_SEED_WORKER must name an existing absolute executable path"
            );
        }
        Ok(service)
    }

    pub(super) fn from_path(path: Option<PathBuf>) -> anyhow::Result<Self> {
        if let Some(path) = &path {
            // macOS sockaddr_un is smaller than Linux's; retain one portable bound.
            anyhow::ensure!(
                path.is_absolute()
                    && path.file_name().is_some()
                    && path.as_os_str().as_encoded_bytes().len() < 104
                    && !path.as_os_str().as_encoded_bytes().contains(&0),
                "MINECRAFT_WORLD_SOCKET must be an absolute Unix socket path shorter than 104 bytes"
            );
        }
        Ok(Self {
            path,
            predictor: None,
            prediction_cache: Arc::new(super::prediction_cache::PredictionCache::new()),
            gate: ObservationGate::new(),
            catalog: RwLock::new(None),
        })
    }

    /// Holding the only slot across I/O prevents browsers from building a server work queue.
    pub async fn query(&self, query: MapQuery) -> Result<MapData, MapError> {
        if !query.valid() {
            return Err(MapError::Invalid);
        }
        let Some(path) = self.path.as_ref() else {
            return Err(MapError::Disabled);
        };
        let catalog = matches!(query, MapQuery::Catalog);
        // A cached catalog neither needs the slot nor starts its cooldown.
        if catalog && let Some(data) = self.cached_catalog().await {
            return Ok(data);
        }
        let Ok(request) = world_wire::request(&query) else {
            return Err(MapError::Unavailable);
        };
        let Ok(reservation) = self.gate.try_begin(OPERATION_DEADLINE) else {
            return Err(MapError::Busy);
        };
        let reply = exchange_detached(reservation, path.clone(), request).await;
        let data = match reply.map(|bytes| world_wire::parse(&bytes, &query)) {
            Some(Ok(data)) => data,
            Some(Err(_)) | None => {
                tracing::warn!("Minecraft world query unavailable");
                return Err(MapError::Unavailable);
            }
        };
        if catalog {
            *self.catalog.write().await = Some((Instant::now(), data.clone()));
        }
        Ok(data)
    }

    async fn cached_catalog(&self) -> Option<MapData> {
        match self.catalog.read().await.as_ref() {
            Some((stored, data)) if stored.elapsed() < CATALOG_TTL => Some(data.clone()),
            _ => None,
        }
    }
}

/// Finish the exchange even when the HTTP caller goes away.
async fn exchange_detached(
    reservation: Reservation,
    path: PathBuf,
    request: Vec<u8>,
) -> Option<Vec<u8>> {
    run_reserved(reservation, async move { exchange(&path, &request).await }).await
}

/// Runs `work` to its end on a task that owns the reservation, then starts the cooldown.
///
/// Paper cannot see a browser disconnect and keeps working, so the slot must stay taken
/// until it answers. A cancelled request therefore frees the slot one cooldown after the
/// work is done, instead of leaving a reservation for the whole deadline. A discarded
/// result is bounded by the reply limit, the deadline and the single slot. `None` means
/// the work failed, missed the deadline, or ended without answering.
pub(super) async fn run_reserved<T, F>(reservation: Reservation, work: F) -> Option<T>
where
    T: Send + 'static,
    F: Future<Output = anyhow::Result<T>> + Send + 'static,
{
    let (reply, response) = oneshot::channel();
    tokio::spawn(async move {
        let result = tokio::time::timeout(OPERATION_DEADLINE, work).await;
        reservation.finish(COOLDOWN);
        let _ = reply.send(match result {
            Ok(Ok(value)) => Some(value),
            Ok(Err(_)) | Err(_) => None,
        });
    });
    // A closed channel means the task ended without answering, as at runtime shutdown.
    response.await.ok().flatten()
}

/// Share framing bounds between observed terrain and private prediction context reads.
pub(super) async fn exchange(path: &Path, request: &[u8]) -> anyhow::Result<Vec<u8>> {
    anyhow::ensure!(request.len() <= 4096, "World request too large");
    let mut stream = UnixStream::connect(path).await?;
    stream.write_all(request).await?;
    let mut bytes = Vec::new();
    stream
        .take((MAX_REPLY + 1) as u64)
        .read_to_end(&mut bytes)
        .await?;
    anyhow::ensure!(bytes.len() <= MAX_REPLY, "World response too large");
    Ok(bytes)
}

#[cfg(test)]
#[path = "world_query_tests.rs"]
mod tests;
