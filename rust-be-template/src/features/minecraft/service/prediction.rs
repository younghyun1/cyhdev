//! Coverage-checked biome preview orchestration over the existing world-query reservation.

use super::{
    prediction_cache::{Key, PredictionCache},
    prediction_process,
    prediction_wire::{self, State},
    world_query::{OPERATION_DEADLINE, WorldQueryService, exchange, run_reserved},
};
use crate::features::minecraft::{
    domain::prediction::{PREDICTION_TTL_MS, PredictedBiome, Prediction, PredictionQuery},
    error::MapError,
};
use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::Arc,
    time::{SystemTime, UNIX_EPOCH},
};

impl WorldQueryService {
    /// Serialize prediction and observation work behind the shared slot.
    ///
    /// The preview runs on a task that owns the reservation, like every observation: a
    /// cancelled request ends only the wait, and the slot frees one cooldown after Paper
    /// and the seed worker are done instead of staying reserved for the whole deadline.
    pub async fn predict(&self, query: PredictionQuery) -> Result<Prediction, MapError> {
        if !query.valid() {
            return Err(MapError::Invalid);
        }
        let path = self.path.clone().ok_or(MapError::Disabled)?;
        let executable = self.predictor.clone().ok_or(MapError::Disabled)?;
        let Ok(reservation) = self.gate.try_begin(OPERATION_DEADLINE) else {
            return Err(MapError::Busy);
        };
        let cache = Arc::clone(&self.prediction_cache);
        match run_reserved(reservation, preview(path, executable, cache, query)).await {
            Some(data) => Ok(data),
            None => {
                // Private wire errors may contain seed-bearing JSON fragments; never log their payloads.
                tracing::warn!("Minecraft prediction unavailable or unsupported");
                Err(MapError::Unavailable)
            }
        }
    }
}

/// Reads coverage, predicts the ungenerated chunks, and reads coverage again.
async fn preview(
    path: PathBuf,
    executable: PathBuf,
    cache: Arc<PredictionCache>,
    query: PredictionQuery,
) -> anyhow::Result<Prediction> {
    let request = prediction_wire::request(&query)?;
    let before = prediction_wire::parse(&exchange(&path, &request).await?, &query, now_ms()?)?;
    let cells = if before
        .coverage
        .iter()
        .any(|cell| cell.state == State::Ungenerated)
    {
        let key = Key::new(&before, &query);
        match cache.get(&key).await {
            Some(cells) => {
                tracing::debug!(cache_hit = true, "Minecraft prediction cache lookup");
                cells
            }
            None => {
                let cells = prediction_process::run(&executable, &before, &query).await?;
                let admitted = cache.insert(key, &cells).await;
                tracing::debug!(
                    cache_hit = false,
                    admitted,
                    "Minecraft prediction cache lookup"
                );
                cells
            }
        }
    } else {
        Vec::new()
    };
    // Recheck cached results too; geographic coverage is never a property of a cached biome.
    let after = prediction_wire::parse(&exchange(&path, &request).await?, &query, now_ms()?)?;
    anyhow::ensure!(
        before.same_profile(&after) && after.sampled_at_ms >= before.sampled_at_ms,
        "Prediction profile changed"
    );
    let cells = filter_cells(cells, &before, &after);
    let region = query.region();
    Ok(Prediction {
        world: query.world,
        sampled_at_ms: after.sampled_at_ms,
        expires_at_ms: after.sampled_at_ms + PREDICTION_TTL_MS,
        preset: after.public_preset(),
        y: query.y,
        min_x: region.chunk_x * 16,
        min_z: region.chunk_z * 16,
        cells,
        coverage: after.public_coverage(),
    })
}

fn now_ms() -> anyhow::Result<i64> {
    Ok(i64::try_from(
        SystemTime::now().duration_since(UNIX_EPOCH)?.as_millis(),
    )?)
}

fn filter_cells(
    cells: Vec<PredictedBiome>,
    before: &prediction_wire::Context,
    after: &prediction_wire::Context,
) -> Vec<PredictedBiome> {
    let permitted = |context: &prediction_wire::Context| {
        context
            .coverage
            .iter()
            .filter(|cell| cell.state == State::Ungenerated)
            .map(|cell| (cell.chunk_x, cell.chunk_z))
            .collect::<BTreeSet<_>>()
    };
    let earlier = permitted(before);
    let latest = permitted(after);
    cells
        .into_iter()
        .filter(|cell| {
            let chunk = (cell.x.div_euclid(16), cell.z.div_euclid(16));
            earlier.contains(&chunk) && latest.contains(&chunk)
        })
        .collect()
}

#[cfg(test)]
#[path = "prediction_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "prediction_integration_tests.rs"]
mod integration_tests;
