//! Chunkbase-inspired high-contrast biome color palette for all 62 vanilla Minecraft 26.4.1 biomes.

use crate::biome_table::BIOME_NAMES;

/// Returns `[R, G, B]` for a vanilla biome index (`0..BIOME_NAMES.len()`).
#[inline]
pub fn biome_rgb(biome_id: u16) -> [u8; 3] {
    let Some(&name) = BIOME_NAMES.get(usize::from(biome_id)) else {
        return [160, 40, 160];
    };
    match name {
        // Oceans & Rivers
        "deep_frozen_ocean" => [32, 56, 128],
        "frozen_ocean" => [112, 148, 214],
        "deep_cold_ocean" => [24, 48, 120],
        "cold_ocean" => [38, 76, 164],
        "deep_ocean" => [20, 44, 114],
        "ocean" => [34, 86, 178],
        "deep_lukewarm_ocean" => [24, 78, 134],
        "lukewarm_ocean" => [40, 128, 172],
        "warm_ocean" => [54, 172, 198],
        "frozen_river" => [146, 184, 232],
        "river" => [46, 116, 206],

        // Shores & Swamps
        "beach" => [242, 224, 152],
        "snowy_beach" => [234, 236, 214],
        "stony_shore" => [144, 146, 148],
        "swamp" => [82, 118, 76],
        "mangrove_swamp" => [58, 108, 74],

        // Plains, Meadows & Savannas
        "plains" => [138, 190, 92],
        "sunflower_plains" => [172, 208, 86],
        "meadow" => [132, 182, 114],
        "snowy_plains" => [236, 244, 248],
        "ice_spikes" => [174, 218, 244],
        "savanna" => [186, 180, 94],
        "savanna_plateau" => [168, 158, 92],
        "windswept_savanna" => [176, 156, 104],

        // Forests & Jungles
        "forest" => [72, 142, 62],
        "flower_forest" => [102, 164, 96],
        "birch_forest" => [118, 168, 92],
        "old_growth_birch_forest" => [106, 156, 82],
        "dark_forest" => [52, 92, 42],
        "dappled_forest" => [86, 150, 74],
        "pale_garden" => [116, 124, 114],
        "cherry_grove" => [242, 168, 202],
        "taiga" => [56, 112, 82],
        "snowy_taiga" => [156, 192, 184],
        "old_growth_pine_taiga" => [88, 118, 76],
        "old_growth_spruce_taiga" => [68, 104, 74],
        "jungle" => [64, 158, 42],
        "sparse_jungle" => [94, 174, 54],
        "bamboo_jungle" => [114, 178, 46],

        // Mountains, Hills & Peaks
        "windswept_hills" => [118, 134, 118],
        "windswept_gravelly_hills" => [136, 140, 138],
        "windswept_forest" => [88, 118, 92],
        "grove" => [184, 212, 208],
        "snowy_slopes" => [216, 232, 240],
        "jagged_peaks" => [226, 234, 242],
        "frozen_peaks" => [198, 224, 246],
        "stony_peaks" => [164, 166, 170],

        // Deserts, Badlands & Mushroom
        "desert" => [238, 206, 124],
        "badlands" => [212, 112, 62],
        "wooded_badlands" => [180, 126, 74],
        "eroded_badlands" => [234, 132, 74],
        "mushroom_fields" => [164, 96, 164],

        // Nether
        "nether_wastes" => [146, 56, 48],
        "soul_sand_valley" => [88, 138, 148],
        "crimson_forest" => [184, 38, 56],
        "warped_forest" => [42, 154, 138],
        "basalt_deltas" => [92, 92, 106],

        // The End
        "the_end" => [224, 218, 156],
        "end_highlands" => [206, 198, 136],
        "end_midlands" => [174, 166, 116],
        "end_barrens" => [124, 116, 94],
        "small_end_islands" => [48, 38, 66],

        _ => [160, 40, 160],
    }
}

/// Returns whether the biome is a water body (oceans / rivers) for subtle shading adjustments.
#[inline]
pub fn is_water_biome(biome_id: u16) -> bool {
    matches!(
        BIOME_NAMES.get(usize::from(biome_id)).copied(),
        Some(
            "deep_frozen_ocean"
                | "frozen_ocean"
                | "deep_cold_ocean"
                | "cold_ocean"
                | "deep_ocean"
                | "ocean"
                | "deep_lukewarm_ocean"
                | "lukewarm_ocean"
                | "warm_ocean"
                | "frozen_river"
                | "river"
        )
    )
}

/// Returns the canonical biome path (e.g. `"plains"`, `"cherry_grove"`), or `"unknown"`.
#[inline]
pub fn biome_name(biome_id: u16) -> &'static str {
    BIOME_NAMES
        .get(usize::from(biome_id))
        .copied()
        .unwrap_or("unknown")
}
