//! A single retained refresh finishes even when its triggering viewport tile is cancelled.

use super::{
    observation_gate::COOLDOWN,
    seed_profile::Profile,
    seed_tile::{ActiveProfile, now_ms},
    world_query::{WorldQueryService, exchange},
};
use crate::features::minecraft::domain::seed_tile::SeedDimension;
use crate::features::minecraft::error::MapError;
use std::{sync::Arc, time::Duration};
use tokio::sync::{RwLock, watch};

#[derive(Clone, Copy)]
pub(super) enum Failure {
    Disabled,
    Busy,
    Unavailable,
}

impl From<Failure> for MapError {
    fn from(value: Failure) -> Self {
        match value {
            Failure::Disabled => Self::Disabled,
            Failure::Busy => Self::Busy,
            Failure::Unavailable => Self::Unavailable,
        }
    }
}

/// Paper answers a profile request within one tick or two; this only bounds a stall.
const REFRESH_DEADLINE: Duration = Duration::from_secs(16);
/// How long a refresh waits for a running observation and its cooldown. It stays below
/// the browser's ten-second tile abort, so a waiting tile still gets its answer.
pub(super) const GATE_WAIT: Duration = Duration::from_secs(8);

pub(super) type Receiver = watch::Receiver<Option<Result<Arc<ActiveProfile>, Failure>>>;

pub(super) async fn refresh(
    world: &WorldQueryService,
    cached: &RwLock<Option<Arc<ActiveProfile>>>,
    dimension: SeedDimension,
) -> Result<Arc<ActiveProfile>, Failure> {
    let Some(path) = world.path.as_ref() else {
        return Err(Failure::Disabled);
    };
    // Hover reads and surveys hold or cool the shared slot most of the time. Refreshes
    // are already coalesced to one task per dimension, so waiting here cannot queue, and
    // failing instead would turn every tile behind this refresh into a 429.
    let Ok(reservation) = world.gate.begin_within(GATE_WAIT, REFRESH_DEADLINE).await else {
        return Err(Failure::Busy);
    };
    let request = format!(
        "{{\"kind\":\"seed_profile\",\"world\":\"{}\"}}\n",
        dimension.world()
    );
    let result = tokio::time::timeout(REFRESH_DEADLINE, exchange(path, request.as_bytes())).await;
    reservation.finish(COOLDOWN);
    let bytes = match result {
        Ok(Ok(bytes)) => bytes,
        _ => return Err(Failure::Unavailable),
    };
    let profile = Profile::parse(
        &bytes,
        dimension.world(),
        now_ms().map_err(|_| Failure::Unavailable)?,
    )
    .map_err(|_| Failure::Unavailable)?;
    let mut cached = cached.write().await;
    let epoch = match cached.as_ref() {
        Some(previous) if previous.profile.same(&profile) => previous.epoch.clone(),
        _ => uuid::Uuid::new_v4().to_string(),
    };
    let active = Arc::new(ActiveProfile { profile, epoch });
    *cached = Some(Arc::clone(&active));
    Ok(active)
}
