//! Generate a complete bounded palette tile independently of permission masking.

use super::{
    seed_profile::{Preset, Profile},
    seed_tile_cache::Tile,
};
use crate::features::minecraft::{
    domain::seed_tile::{CELLS, SIDE, SeedTileQuery, WORLD_EDGE},
    error::MapError,
};

pub(super) async fn generate(
    predictor: &minecraft_seed::Predictor,
    profile: &Profile,
    query: &SeedTileQuery,
    min_x: i32,
    min_z: i32,
    step: u32,
) -> Result<Tile, MapError> {
    let crop = |origin: i32| {
        let first = ((-WORLD_EDGE - i64::from(origin) + i64::from(step) - 1) / i64::from(step))
            .clamp(0, SIDE as i64);
        let end = ((WORLD_EDGE - i64::from(origin)) / i64::from(step) + 1).clamp(0, SIDE as i64);
        (first as u32, end as u32)
    };
    let (first_x, end_x) = crop(min_x);
    let (first_z, end_z) = crop(min_z);
    let mut tile = Tile {
        palette: Vec::new(),
        indices: vec![None; CELLS],
    };
    if first_x >= end_x || first_z >= end_z {
        return Ok(tile);
    }
    let any_permitted = (first_z..end_z).any(|row| {
        (first_x..end_x).any(|column| {
            profile.permits(
                i64::from(min_x) + i64::from(column) * i64::from(step),
                i64::from(min_z) + i64::from(row) * i64::from(step),
                step,
            )
        })
    });
    if !any_permitted {
        return Ok(tile);
    }
    let request = minecraft_seed::PredictionRequest {
        seed: profile.seed,
        dimension: match profile.preset {
            Preset::Default | Preset::LargeBiomes => minecraft_seed::Dimension::Overworld,
            Preset::Nether => minecraft_seed::Dimension::Nether,
            Preset::End => minecraft_seed::Dimension::End,
        },
        large_biomes: profile.preset == Preset::LargeBiomes,
        y: query.y,
        min_x: min_x + (first_x * step) as i32,
        min_z: min_z + (first_z * step) as i32,
        width: end_x - first_x,
        height: end_z - first_z,
        step,
    };
    let output = tokio::time::timeout(
        std::time::Duration::from_secs(5),
        predictor.predict(request),
    )
    .await
    .map_err(|_| MapError::Unavailable)?
    .map_err(|error| match error {
        minecraft_seed::Error::Busy => MapError::Busy,
        _ => MapError::Unavailable,
    })?;
    place(&mut tile, output, profile, first_x..end_x, first_z..end_z)?;
    Ok(tile)
}

/// Copy the generator's row-major grid into its cropped rectangle of the tile.
///
/// The generator is a linked library, but its output is still checked as a boundary:
/// the grid must have the requested shape and preset, every palette entry must be a
/// distinct valid identifier, and every index must name a palette entry.
fn place(
    tile: &mut Tile,
    output: minecraft_seed::PredictionGrid,
    profile: &Profile,
    columns: std::ops::Range<u32>,
    rows: std::ops::Range<u32>,
) -> Result<(), MapError> {
    let width = (columns.end - columns.start) as usize;
    let height = (rows.end - rows.start) as usize;
    let distinct = output
        .palette
        .iter()
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    if columns.end as usize > SIDE
        || rows.end as usize > SIDE
        || output.indices.len() != width * height
        || output.large_biomes != (profile.preset == Preset::LargeBiomes)
        || output.generator_revision != minecraft_seed::GENERATOR_REVISION
        || output.palette.len() > 256
        || distinct != output.palette.len()
        || !output
            .palette
            .iter()
            .all(|biome| crate::features::minecraft::domain::map_query::identifier(biome))
        || output
            .indices
            .iter()
            .any(|index| usize::from(*index) >= output.palette.len())
    {
        return Err(MapError::Unavailable);
    }
    for (row, samples) in output.indices.chunks_exact(width).enumerate() {
        let start = (rows.start as usize + row) * SIDE + columns.start as usize;
        let Some(cells) = tile.indices.get_mut(start..start + width) else {
            return Err(MapError::Unavailable);
        };
        for (cell, sample) in cells.iter_mut().zip(samples) {
            *cell = Some(*sample);
        }
    }
    tile.palette = output.palette;
    Ok(())
}

#[cfg(test)]
#[path = "seed_tile_generate_tests.rs"]
mod tests;
