//! Paper-compatible End island arithmetic over Pumpkin's seeded simplex primitive.

use pumpkin_data::chunk::Biome;
use pumpkin_util::{
    noise::simplex::SimplexNoiseSampler,
    random::{RandomImpl, legacy_rand::LegacyRand},
};

/// Farthest island cell a chunk consults on each axis, counted from its own cell.
const SEARCH_RADIUS: i32 = 12;
/// Island cells per axis in one chunk's search window.
const WINDOW: usize = (SEARCH_RADIUS * 2 + 1) as usize;
const WINDOW_MASK: u64 = (1 << WINDOW) - 1;
/// Words in each bit plane of the island memo. A 64 by 64 tile at a 256-block step
/// spans 1,008 chunks plus the search radius on both sides, about 1,034 island cells
/// per axis; 1,100 rows of 18 words cover every tile up to that step. Coarser tiles
/// sample chunks whose windows no longer overlap, gain nothing, and bypass the memo.
const PLANE_WORDS: usize = 1_100 * 18;

pub(crate) struct EndSampler {
    simplex: SimplexNoiseSampler,
    chunks: Box<[Option<ChunkBiome>; 64]>,
    islands: IslandMemo,
}

#[derive(Clone, Copy)]
struct ChunkBiome {
    x: i32,
    z: i32,
    biome: &'static Biome,
}

/// Which island cells hold an outer island, remembered for one request.
///
/// Neighbouring chunks search windows that differ by a single row or column of island
/// cells, so a tile repeats the same simplex evaluation hundreds of times. Whether a
/// cell holds an island depends on the cell alone, which makes remembering it exact.
/// One bit plane records the cells already evaluated and one the islands found; each
/// row is an island X coordinate and each bit an island Z coordinate, so a chunk reads
/// its window one word at a time. Both planes are allocated once and never grow.
struct IslandMemo {
    known: Box<[u64]>,
    island: Box<[u64]>,
    min_x: i64,
    min_z: i64,
    /// Island cells along X; zero while the current request bypasses the memo.
    rows: i64,
    /// Island cells along Z.
    columns: i64,
    /// Words per row.
    stride: usize,
}

impl IslandMemo {
    fn new() -> Self {
        Self {
            known: vec![0; PLANE_WORDS].into_boxed_slice(),
            island: vec![0; PLANE_WORDS].into_boxed_slice(),
            min_x: 0,
            min_z: 0,
            rows: 0,
            columns: 0,
            stride: 0,
        }
    }

    /// Forget the previous request and cover this inclusive rectangle of island cells,
    /// or switch the memo off when the rectangle does not fit the fixed planes.
    fn cover(&mut self, min_x: i64, max_x: i64, min_z: i64, max_z: i64) {
        let rows = max_x - min_x + 1;
        let columns = max_z - min_z + 1;
        let stride = (columns.max(0) as usize).div_ceil(64);
        let fits = rows > 0 && columns > 0 && rows as usize * stride <= PLANE_WORDS;
        (self.min_x, self.min_z) = (min_x, min_z);
        (self.rows, self.columns, self.stride) = if fits {
            (rows, columns, stride)
        } else {
            (0, 0, 0)
        };
        let used = self.rows as usize * self.stride;
        self.known[..used].fill(0);
        self.island[..used].fill(0);
    }

    /// Row and bit of a search window's first cell, when the whole window is covered.
    /// Windows that are not covered are evaluated directly, so coverage affects speed
    /// and never the result.
    fn window(&self, first_x: i64, first_z: i64) -> Option<(usize, usize)> {
        let row = first_x - self.min_x;
        let bit = first_z - self.min_z;
        let side = WINDOW as i64;
        if row >= 0 && bit >= 0 && row + side <= self.rows && bit + side <= self.columns {
            Some((row as usize, bit as usize))
        } else {
            None
        }
    }

    /// One window row of a plane, lowest island Z in bit zero.
    fn row(plane: &[u64], stride: usize, row: usize, bit: usize) -> u64 {
        let word = row * stride + bit / 64;
        let shift = bit % 64;
        let low = plane[word] >> shift;
        // The window is inside the row, so a spill always has a following word.
        let high = if shift + WINDOW > 64 {
            plane[word + 1] << (64 - shift)
        } else {
            0
        };
        (low | high) & WINDOW_MASK
    }

    fn record(&mut self, row: usize, bit: usize, island: bool) {
        let word = row * self.stride + bit / 64;
        let mask = 1 << (bit % 64);
        self.known[word] |= mask;
        if island {
            self.island[word] |= mask;
        }
    }
}

/// The island cell at the centre of a chunk's search window. Erosion is sampled at the
/// chunk's middle quart and the halving truncates toward zero as in Java, so this is
/// the chunk coordinate itself from zero upwards and one more below zero.
fn island_cell(section: i32) -> i32 {
    (section * 2 + 1) / 2
}

/// Vanilla skips a cell inside the central disc or whose sample is at least -0.9; a NaN
/// sample is not skipped, which the negated comparison preserves.
fn holds_island(simplex: &SimplexNoiseSampler, x: i64, z: i64) -> bool {
    if x * x + z * z <= 4096 {
        return false;
    }
    let skipped = (simplex.sample_2d(x as f64, z as f64) as f32) >= -0.9;
    !skipped
}

/// Height contributed by the island `(dx, dz)` cells away from the sampled position.
/// Java 26.3 evaluates these operations separately in f32. Pumpkin's End adapter uses
/// fused multiply-add, changing island radii at far coordinates.
fn island_height(x: i32, z: i32, dx: i32, dz: i32) -> f32 {
    let island_x = i64::from(x / 2 + dx);
    let island_z = i64::from(z / 2 + dz);
    let radius = ((island_x as f32).abs() * 3439.0 + (island_z as f32).abs() * 147.0) % 13.0 + 9.0;
    let offset_x = (x % 2 - dx * 2) as f32;
    let offset_z = (z % 2 - dz * 2) as f32;
    let candidate = 100.0 - (offset_x * offset_x + offset_z * offset_z).sqrt() * radius;
    candidate.clamp(-100.0, 80.0)
}

impl EndSampler {
    /// End noise uses the legacy generator after the vanilla fixed draw offset.
    pub(crate) fn new(seed: i64) -> Self {
        let mut random = LegacyRand::from_seed(seed as u64);
        random.skip(17292);
        Self {
            simplex: SimplexNoiseSampler::new(&mut random),
            chunks: Box::new([None; 64]),
            islands: IslandMemo::new(),
        }
    }

    /// Size the island memo for one request, given its first and last sample in blocks.
    pub(crate) fn prepare(&mut self, min_x: i32, max_x: i32, min_z: i32, max_z: i32) {
        self.islands.cover(
            i64::from(island_cell(min_x >> 4) - SEARCH_RADIUS),
            i64::from(island_cell(max_x >> 4) + SEARCH_RADIUS),
            i64::from(island_cell(min_z >> 4) - SEARCH_RADIUS),
            i64::from(island_cell(max_z >> 4) + SEARCH_RADIUS),
        );
    }

    /// Highest island influence at a position, scaled as vanilla's End erosion.
    pub(crate) fn erosion(&mut self, block_x: i32, block_z: i32) -> f32 {
        let x = block_x / 8;
        let z = block_z / 8;
        let first_x = i64::from(x / 2 - SEARCH_RADIUS);
        let first_z = i64::from(z / 2 - SEARCH_RADIUS);
        let mut height = -100.0f32;
        let Some((row, bit)) = self.islands.window(first_x, first_z) else {
            for dx in -SEARCH_RADIUS..=SEARCH_RADIUS {
                for dz in -SEARCH_RADIUS..=SEARCH_RADIUS {
                    let island_x = i64::from(x / 2 + dx);
                    let island_z = i64::from(z / 2 + dz);
                    if holds_island(&self.simplex, island_x, island_z) {
                        height = height.max(island_height(x, z, dx, dz));
                    }
                }
            }
            return (height - 8.0) / 128.0;
        };
        // Same visiting order as the direct loops above: X outside, Z ascending inside.
        for (row, dx) in (row..).zip(-SEARCH_RADIUS..=SEARCH_RADIUS) {
            let stride = self.islands.stride;
            let mut unknown = !IslandMemo::row(&self.islands.known, stride, row, bit) & WINDOW_MASK;
            while unknown != 0 {
                let offset = unknown.trailing_zeros() as usize;
                unknown &= unknown - 1;
                let island_x = first_x + i64::from(dx + SEARCH_RADIUS);
                let island = holds_island(&self.simplex, island_x, first_z + offset as i64);
                self.islands.record(row, bit + offset, island);
            }
            let mut found = IslandMemo::row(&self.islands.island, stride, row, bit);
            while found != 0 {
                let dz = found.trailing_zeros() as i32 - SEARCH_RADIUS;
                found &= found - 1;
                height = height.max(island_height(x, z, dx, dz));
            }
        }
        (height - 8.0) / 128.0
    }

    /// Biomes are constant within each End chunk and independent of Y.
    pub(crate) fn biome(&mut self, x: i32, z: i32) -> &'static Biome {
        let section_x = x >> 4;
        let section_z = z >> 4;
        // A native tile asks for each chunk 16 times. This fixed direct-mapped
        // row cache avoids repeating its island search without growth.
        let slot = section_x.rem_euclid(64) as usize;
        if let Some(cached) = self.chunks[slot]
            && (cached.x, cached.z) == (section_x, section_z)
        {
            return cached.biome;
        }
        let biome = self.chunk_biome(section_x, section_z);
        self.chunks[slot] = Some(ChunkBiome {
            x: section_x,
            z: section_z,
            biome,
        });
        biome
    }

    fn chunk_biome(&mut self, section_x: i32, section_z: i32) -> &'static Biome {
        // Java widens before squaring; the upstream supplier overflows i32 here.
        if i64::from(section_x).pow(2) + i64::from(section_z).pow(2) <= 4096 {
            return &Biome::THE_END;
        }
        let erosion = self.erosion((section_x * 2 + 1) * 8, (section_z * 2 + 1) * 8);
        if erosion > 0.25 {
            &Biome::END_HIGHLANDS
        } else if erosion >= -0.0625 {
            &Biome::END_MIDLANDS
        } else if erosion < -0.21875 {
            &Biome::SMALL_END_ISLANDS
        } else {
            &Biome::END_BARRENS
        }
    }
}

#[cfg(test)]
#[path = "end_sampler_tests.rs"]
mod tests;
