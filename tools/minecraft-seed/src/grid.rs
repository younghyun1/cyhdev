//! In-process prediction result: one palette and row-major indices.

use crate::{Cell, Error, PredictionRequest, PredictionResponse};

/// Biomes of one request grid without a string per sample.
///
/// The pipe protocol repeats coordinates and a name on every cell. A caller in the same
/// process already knows the grid geometry from its own request, so it receives each
/// distinct name once and a small index per sample.
#[derive(Debug)]
pub struct PredictionGrid {
    /// Pinned engine version, checked by the supervising backend.
    pub generator_revision: &'static str,
    /// Preset used for the returned grid.
    pub large_biomes: bool,
    /// Distinct namespaced biome identifiers, in order of first use.
    pub palette: Vec<String>,
    /// Palette position of every sample, ordered by Z row, then X column.
    pub indices: Vec<u16>,
}

impl PredictionGrid {
    /// Expand into the per-cell pipe shape for the request that produced this grid.
    pub(crate) fn into_response(
        self,
        request: &PredictionRequest,
    ) -> Result<PredictionResponse, Error> {
        let mut cells = Vec::with_capacity(self.indices.len());
        let mut indices = self.indices.iter();
        for row in 0..request.height {
            for column in 0..request.width {
                // A grid always has one valid entry per requested sample; anything else
                // means it came from another request and cannot be encoded for this one.
                let Some(biome) = indices
                    .next()
                    .and_then(|index| self.palette.get(usize::from(*index)))
                else {
                    return Err(Error::Encoding);
                };
                let x = i64::from(request.min_x) + i64::from(column) * i64::from(request.step);
                let z = i64::from(request.min_z) + i64::from(row) * i64::from(request.step);
                let (Ok(x), Ok(z)) = (i32::try_from(x), i32::try_from(z)) else {
                    return Err(Error::Bounds);
                };
                cells.push(Cell {
                    x,
                    z,
                    biome: biome.clone(),
                });
            }
        }
        Ok(PredictionResponse {
            generator_revision: self.generator_revision.to_owned(),
            large_biomes: self.large_biomes,
            cells,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Dimension;

    fn request(width: u32, height: u32) -> PredictionRequest {
        PredictionRequest {
            seed: 1,
            dimension: Dimension::Overworld,
            large_biomes: false,
            y: Some(64),
            min_x: -8,
            min_z: 12,
            width,
            height,
            step: 4,
        }
    }

    fn grid(indices: Vec<u16>) -> PredictionGrid {
        PredictionGrid {
            generator_revision: crate::GENERATOR_REVISION,
            large_biomes: false,
            palette: vec!["minecraft:plains".into(), "minecraft:river".into()],
            indices,
        }
    }

    #[test]
    fn expansion_restores_row_major_coordinates_and_names() -> Result<(), Error> {
        let response = grid(vec![0, 1, 1, 0, 0, 1]).into_response(&request(3, 2))?;
        let cells: Vec<_> = response
            .cells
            .iter()
            .map(|cell| (cell.x, cell.z, cell.biome.as_str()))
            .collect();
        assert_eq!(
            cells,
            [
                (-8, 12, "minecraft:plains"),
                (-4, 12, "minecraft:river"),
                (0, 12, "minecraft:river"),
                (-8, 16, "minecraft:plains"),
                (-4, 16, "minecraft:plains"),
                (0, 16, "minecraft:river"),
            ]
        );
        assert_eq!(response.generator_revision, crate::GENERATOR_REVISION);
        Ok(())
    }

    #[test]
    fn expansion_rejects_grids_that_do_not_belong_to_the_request() {
        // Too few samples, and an index outside the palette.
        for indices in [vec![0, 1, 1], vec![0, 1, 2, 0]] {
            assert!(matches!(
                grid(indices).into_response(&request(2, 2)),
                Err(Error::Encoding)
            ));
        }
    }
}
