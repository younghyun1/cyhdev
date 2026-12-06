//! The island memo must be invisible: every tile equals direct, unmemoised sampling.

use super::*;

/// Sample one 64 by 64 tile with and without the memo and require identical output.
fn assert_tile_matches_direct_sampling(seed: i64, min_x: i32, min_z: i32, step: i32) {
    let mut direct = EndSampler::new(seed);
    let mut memoised = EndSampler::new(seed);
    memoised.prepare(min_x, min_x + 63 * step, min_z, min_z + 63 * step);
    for row in 0..64 {
        for column in 0..64 {
            let x = min_x + column * step;
            let z = min_z + row * step;
            assert_eq!(
                memoised.biome(x, z).registry_id,
                direct.biome(x, z).registry_id,
                "biome at {x},{z} step {step} seed {seed}"
            );
            // Erosion goes around the per-chunk cache; a sparse lattice keeps it quick.
            if row % 9 == 0 && column % 9 == 0 {
                let block_x = ((x >> 4) * 2 + 1) * 8;
                let block_z = ((z >> 4) * 2 + 1) * 8;
                assert_eq!(
                    memoised.erosion(block_x, block_z).to_bits(),
                    direct.erosion(block_x, block_z).to_bits(),
                    "erosion at {x},{z} step {step} seed {seed}"
                );
            }
        }
    }
}

#[test]
fn memoised_tiles_match_direct_sampling_across_steps_signs_and_the_centre() {
    for step in [4, 16, 64, 256] {
        let half = 32 * step;
        for (seed, min_x, min_z) in [
            // Straddles the origin, where the halving of negative chunks truncates.
            (1, -half, -half),
            // Crosses the edge of the central island disc on both axes.
            (1, 1024 - half, -1024 - half),
            // Entirely negative and unaligned to chunks.
            (-1, -90_003 - half, -40_007 - half),
            // Far from the origin, where island radii depend on float rounding.
            (i64::MIN, 20_000_000, -25_000_000),
        ] {
            assert_tile_matches_direct_sampling(seed, min_x, min_z, step);
        }
    }
}

#[test]
fn memo_covers_tile_steps_up_to_256_and_is_bypassed_beyond() {
    let mut sampler = EndSampler::new(1);
    for step in [4, 16, 64, 128, 256] {
        sampler.prepare(-32 * step, 31 * step, -32 * step, 31 * step);
        assert!(sampler.islands.rows > 0, "step {step} must use the memo");
        assert!(sampler.islands.rows as usize * sampler.islands.stride <= PLANE_WORDS);
    }
    // A step of 512 spans more island cells than the fixed buffer holds.
    sampler.prepare(-32 * 512, 31 * 512, -32 * 512, 31 * 512);
    assert_eq!((sampler.islands.rows, sampler.islands.columns), (0, 0));
    assert_eq!(sampler.islands.window(0, 0), None);
    assert_tile_matches_direct_sampling(1, -32 * 512, -32 * 512, 512);
}

#[test]
fn a_new_request_forgets_the_previous_one() {
    let mut reused = EndSampler::new(1);
    // Fill the memo with one seed's islands, then reuse the buffer for another origin.
    reused.prepare(4096, 4096 + 63 * 16, 4096, 4096 + 63 * 16);
    for column in 0..64 {
        reused.biome(4096 + column * 16, 4096);
    }
    let mut fresh = EndSampler::new(1);
    reused.prepare(-9000, -9000 + 63 * 16, 300, 300 + 63 * 16);
    for row in 0..64 {
        for column in 0..64 {
            let (x, z) = (-9000 + column * 16, 300 + row * 16);
            assert_eq!(
                reused.biome(x, z).registry_id,
                fresh.biome(x, z).registry_id
            );
        }
    }
}
