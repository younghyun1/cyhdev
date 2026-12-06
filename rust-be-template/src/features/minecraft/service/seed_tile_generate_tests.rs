use super::*;

/// A large-biomes Overworld profile; only its preset matters to placement.
fn profile() -> anyhow::Result<Profile> {
    let now = 10_000;
    let value = serde_json::json!({"kind":"seed_profile","world":"minecraft:overworld",
        "world_id":"00000000-0000-0000-0000-000000000001","seed":1,"preset":"large_biomes",
        "profile_revision":"a".repeat(64),"sampled_at_ms":now,
        "world_border":{"min_x":-30_000_000,"min_z":-30_000_000,"max_x":30_000_000,"max_z":30_000_000},
        "visibility":[]});
    Profile::parse(format!("{value}\n").as_bytes(), "minecraft:overworld", now)
}

fn grid(palette: &[&str], indices: Vec<u16>) -> minecraft_seed::PredictionGrid {
    minecraft_seed::PredictionGrid {
        generator_revision: minecraft_seed::GENERATOR_REVISION,
        large_biomes: true,
        palette: palette.iter().map(|name| (*name).to_owned()).collect(),
        indices,
    }
}

fn empty() -> Tile {
    Tile {
        palette: Vec::new(),
        indices: vec![None; CELLS],
    }
}

#[test]
fn cropped_grids_land_in_their_rectangle_and_keep_the_generator_palette() -> anyhow::Result<()> {
    let active = profile()?;
    let mut tile = empty();
    let output = grid(
        &["minecraft:plains", "minecraft:river"],
        vec![0, 1, 1, 0, 0, 1],
    );
    place(&mut tile, output, &active, 61..64, 2..4)?;
    assert_eq!(tile.palette, ["minecraft:plains", "minecraft:river"]);
    assert_eq!(
        tile.indices[2 * SIDE + 61..2 * SIDE + 64],
        [Some(0), Some(1), Some(1)]
    );
    assert_eq!(
        tile.indices[3 * SIDE + 61..3 * SIDE + 64],
        [Some(0), Some(0), Some(1)]
    );
    assert_eq!(tile.indices.iter().flatten().count(), 6);
    Ok(())
}

#[test]
fn malformed_generator_output_is_rejected_before_anything_is_placed() -> anyhow::Result<()> {
    let active = profile()?;
    let mut wrong_preset = grid(&["minecraft:plains"], vec![0; 4]);
    wrong_preset.large_biomes = false;
    let mut wrong_revision = grid(&["minecraft:plains"], vec![0; 4]);
    wrong_revision.generator_revision = "other-generator";
    let oversized: Vec<String> = (0..257).map(|n| format!("minecraft:b{n}")).collect();
    let oversized: Vec<&str> = oversized.iter().map(String::as_str).collect();
    for output in [
        // One sample short of the two by two rectangle.
        grid(&["minecraft:plains"], vec![0; 3]),
        // An index with no palette entry.
        grid(&["minecraft:plains"], vec![0, 0, 1, 0]),
        grid(&["Minecraft:Plains"], vec![0; 4]),
        grid(&["minecraft:plains", "minecraft:plains"], vec![0, 1, 0, 1]),
        grid(&oversized, vec![0; 4]),
        wrong_preset,
        wrong_revision,
    ] {
        let mut tile = empty();
        assert!(matches!(
            place(&mut tile, output, &active, 0..2, 0..2),
            Err(MapError::Unavailable)
        ));
        assert!(tile.palette.is_empty());
        assert!(tile.indices.iter().all(Option::is_none));
    }
    // A rectangle that leaves the tile is refused instead of wrapping into the next row.
    for (columns, rows) in [(63..65, 0..2), (0..2, 63..65)] {
        let mut tile = empty();
        let output = grid(&["minecraft:plains"], vec![0; 4]);
        assert!(matches!(
            place(&mut tile, output, &active, columns, rows),
            Err(MapError::Unavailable)
        ));
        assert!(tile.indices.iter().all(Option::is_none));
    }
    Ok(())
}
